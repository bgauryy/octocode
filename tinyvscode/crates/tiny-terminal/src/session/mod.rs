//! A shell in a pseudo terminal, with its screen kept by `alacritty_terminal`.
//!
//! This module has no UI: it owns the PTY (either direct or backed by `--pty-daemon`), the
//! reader thread, the inline-image pre-scanner and the grid, and hands out snapshots of the
//! screen. A UI view draws them and turns key presses and IME events into bytes.
//!
//! Modules:
//! - `palette`, `screen`: colors, and what a snapshot of the screen holds;
//! - `spawn`: starting or reattaching a shell; `daemon_io` and `local_pty`: its I/O threads;
//! - `feed`: PTY output through the image pre-scanner into the grid;
//! - `control`: input, resize, scrolling, selection and events; `search`: scrollback text;
//! - `snapshot`: the visible screen as styled runs.

#![forbid(unsafe_code)]

mod control;
#[cfg(unix)]
mod daemon_io;
#[cfg(test)]
#[cfg(unix)]
mod defect_tests;
mod feed;
mod local_pty;
mod palette;
mod screen;
mod search;
mod shell_shim;
mod snapshot;
mod spawn;
mod sync_gate;
#[cfg(test)]
#[cfg(unix)]
mod tests;
mod viewport;

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::Term;

pub use palette::{AnsiPalette, Rgb};
pub use screen::{CursorKind, GridSize, Run, SearchMatch, Snapshot, VisibleImage, VisiblePrompt};
pub use snapshot::is_procedural_glyph;

use crate::image::TerminalImageStore;

/// Called from the reader thread whenever the screen or metadata may have changed.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

enum InternalEvent {
    Vte(Event),
    Cwd(PathBuf),
    ForegroundProc(Option<String>),
    Disconnected,
    SpawnFailed(String),
    Exited,
}

#[derive(Clone)]
struct Listener {
    events: Sender<InternalEvent>,
    wake: Waker,
    /// Whether the terminal is on screen. New output of a hidden terminal wakes once to mark
    /// unread activity in the terminal list, then stays quiet.
    visible: Arc<AtomicBool>,
    output_seq: Arc<AtomicU64>,
    unread_woke: Arc<AtomicBool>,
    replaying: Arc<AtomicBool>,
    sync_gate: Arc<sync_gate::SyncGate>,
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        match event {
            Event::Wakeup => {
                self.output_seq.fetch_add(1, Ordering::Relaxed);
                if self.sync_gate.should_defer_wakeup() {
                    return;
                }
                if self.visible.load(Ordering::Relaxed)
                    || !self.unread_woke.swap(true, Ordering::Relaxed)
                {
                    (self.wake)();
                }
            }
            Event::PtyWrite(_)
            | Event::ClipboardStore(..)
            | Event::ColorRequest(..)
            | Event::TextAreaSizeRequest(_)
            | Event::Bell => {
                // Historical replay bytes must not re-answer old queries or ring stale bells.
                if self.replaying.load(Ordering::Acquire) {
                    return;
                }
                let _ = self.events.send(InternalEvent::Vte(event));
                (self.wake)();
            }
            Event::Title(_) | Event::ResetTitle | Event::Exit | Event::ChildExit(_) => {
                let _ = self.events.send(InternalEvent::Vte(event));
                (self.wake)();
            }
            _ => {}
        }
    }
}

enum BackendMsg {
    Input(Cow<'static, [u8]>),
    Resize(WindowSize),
    CheckForeground,
    Detach,
    ShutdownAndKill,
}

/// What the I/O threads of one terminal share with it: the grid, the image store, the cell
/// size in pixels, the event channel and the repaint request.
#[derive(Clone)]
struct Shared {
    term: Arc<FairMutex<Term<Listener>>>,
    images: Arc<Mutex<TerminalImageStore>>,
    cell_pixels: Arc<Mutex<(u16, u16)>>,
    events: Sender<InternalEvent>,
    visible: Arc<AtomicBool>,
    unread_woke: Arc<AtomicBool>,
    replaying: Arc<AtomicBool>,
    output_seq: Arc<AtomicU64>,
    sync_gate: Arc<sync_gate::SyncGate>,
    wake: Waker,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SessionState {
    Running,
    Disconnected,
    Exited,
}

/// A running shell and its screen.
pub struct Terminal {
    term: Arc<FairMutex<Term<Listener>>>,
    images: Arc<Mutex<TerminalImageStore>>,
    backend_tx: Sender<BackendMsg>,
    events: Receiver<InternalEvent>,
    size: GridSize,
    cell_pixels: Arc<Mutex<(u16, u16)>>,
    state: SessionState,
    spawn_error: Option<String>,
    visible: Arc<AtomicBool>,
    output_seq: Arc<AtomicU64>,
    layout_epoch: AtomicU64,
    selection_epoch: AtomicU64,
    sync_gate: Arc<sync_gate::SyncGate>,
    unread_woke: Arc<AtomicBool>,
    seen_output_seq: u64,
    bell: bool,
    clipboard_out: Option<String>,
    osc_title: Option<String>,
    foreground_process: Option<String>,
    cwd: PathBuf,
    daemon_id: Arc<AtomicU64>,
    shell_pid: Arc<AtomicU32>,
    kill_requested: Arc<AtomicBool>,
    kill_on_drop: bool,
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.sync_gate.shutdown();
        if self.kill_on_drop {
            // Single-owner non-blocking close: the background writer (or pending `boot_daemon`)
            // sends `TAG_KILL` off the UI thread so dropping a tab never stalls a frame.
            self.kill_requested.store(true, Ordering::Release);
            let _ = self.backend_tx.send(BackendMsg::ShutdownAndKill);
        } else {
            let _ = self.backend_tx.send(BackendMsg::Detach);
        }
    }
}

/// A grid line count or offset as `alacritty_terminal`'s `i32` line index. The grid indexes
/// every line it keeps with an `i32`, so its counts fit.
fn grid_i32(lines: usize) -> i32 {
    i32::try_from(lines).expect("invariant: grid line counts fit the i32 line index")
}

/// A grid column as the `u16` the views use. Columns come from a `u16` [`GridSize`].
fn col_u16(column: usize) -> u16 {
    u16::try_from(column).expect("invariant: terminal columns come from a u16 GridSize")
}

/// An absolute line kept as `i64` (image placements, prompt marks) as a grid line, saturated
/// at the ends of the `i32` range.
fn line_i32(line: i64) -> i32 {
    i32::try_from(line).unwrap_or(if line < 0 { i32::MIN } else { i32::MAX })
}

fn visible_point(term: &Term<Listener>, line: u16, column: u16) -> Point {
    let offset = grid_i32(term.grid().display_offset());
    let line = Line(i32::from(line) - offset);
    let column = Column(usize::from(column).min(term.columns().saturating_sub(1)));
    Point::new(line, column)
}

fn window_size(size: GridSize, cell_px: (u16, u16)) -> WindowSize {
    WindowSize {
        num_lines: size.lines,
        num_cols: size.columns,
        cell_width: cell_px.0.max(1),
        cell_height: cell_px.1.max(1),
    }
}
