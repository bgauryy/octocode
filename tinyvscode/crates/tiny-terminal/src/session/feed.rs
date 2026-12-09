//! PTY output into the grid: the escape pre-scanner takes out inline images, prompt marks and
//! folder changes, the rest goes to the parser, and image and prompt rows follow the scroll.

use alacritty_terminal::grid::{Dimensions, Grid};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Cell;
use alacritty_terminal::term::{Term, TermMode};
use alacritty_terminal::vte::ansi::Processor;

use super::{InternalEvent, Listener, Shared, col_u16, grid_i32};
use crate::image::{CellSizing, EscapeScanner, ScannerCommand, TerminalImageStore};

pub(super) fn process_pty_chunk(
    chunk: &[u8],
    scanner: &mut EscapeScanner,
    parser: &mut Processor,
    shared: &Shared,
    send_reply: &mut impl FnMut(Vec<u8>),
) {
    if chunk.is_empty() {
        return;
    }
    if scanner.is_ground() && !chunk.contains(&0x1B) {
        let mut term_guard = shared.term.lock();
        let mut img_store = shared
            .images
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        advance_bytes(parser, &mut term_guard, &mut img_store, chunk);
        drop(img_store);
        drop(term_guard);
        notify_chunk_output(shared, false);
        return;
    }

    let mut passthrough = Vec::with_capacity(chunk.len());
    let mut cmds = Vec::new();
    scanner.feed(chunk, &mut passthrough, &mut cmds);

    let cell_px = *shared
        .cell_pixels
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut term_guard = shared.term.lock();
    let mut img_store = shared
        .images
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    let mut wake_after_sync = false;
    for cmd in cmds {
        match cmd {
            ScannerCommand::FlushPassthrough(bytes) => {
                advance_bytes(parser, &mut term_guard, &mut img_store, &bytes);
            }
            ScannerCommand::PtyReply(reply) => send_reply(reply),
            ScannerCommand::CwdChanged(cwd) => {
                let _ = shared.events.send(InternalEvent::Cwd(cwd));
            }
            ScannerCommand::PromptStart => {
                let cur = term_guard.grid().cursor.point;
                img_store.record_prompt(i64::from(cur.line.0));
                img_store.program_status.on_prompt_start();
            }
            ScannerCommand::CommandInput => {
                img_store.program_status.on_command_input();
            }
            ScannerCommand::CommandStart => {
                img_store.program_status.on_command_start();
            }
            ScannerCommand::CommandFinished(code) => {
                img_store.record_command_finished(code);
                img_store.program_status.on_command_finished(code);
            }
            ScannerCommand::ProgramStatus(action) => {
                img_store.program_status.apply_osc7501(action);
            }
            ScannerCommand::FullReset => {
                img_store.program_status.reset_all();
            }
            ScannerCommand::BeginSyncUpdate => {
                shared.sync_gate.begin(&shared.wake);
            }
            ScannerCommand::EndSyncUpdate => {
                if shared.sync_gate.end() {
                    wake_after_sync = true;
                }
            }
            ScannerCommand::DeleteImages(target) => {
                img_store.delete(target);
            }
            ScannerCommand::StoreImage { id, image, place } => {
                if let Some(assigned) = img_store.insert_image(id, image)
                    && let Some(sizing) = place
                    && let Some(rows) =
                        place_at_cursor(&term_guard, &mut img_store, assigned, sizing, cell_px)
                    && !sizing.do_not_move_cursor
                {
                    advance_rows(parser, &mut term_guard, &mut img_store, rows);
                }
            }
            ScannerCommand::PlaceImage { id, sizing } => {
                if let Some(rows) =
                    place_at_cursor(&term_guard, &mut img_store, id, sizing, cell_px)
                    && !sizing.do_not_move_cursor
                {
                    advance_rows(parser, &mut term_guard, &mut img_store, rows);
                }
            }
        }
    }
    advance_bytes(parser, &mut term_guard, &mut img_store, &passthrough);
    drop(img_store);
    drop(term_guard);
    notify_chunk_output(shared, wake_after_sync);
}

fn notify_chunk_output(shared: &Shared, wake_after_sync: bool) {
    shared
        .output_seq
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if (wake_after_sync || !shared.sync_gate.should_defer_wakeup())
        && (shared.visible.load(std::sync::atomic::Ordering::Relaxed)
            || !shared
                .unread_woke
                .swap(true, std::sync::atomic::Ordering::Relaxed))
    {
        (shared.wake)();
    }
}

/// Places image `id` at the cursor; returns the rows it covers.
fn place_at_cursor(
    term: &Term<Listener>,
    img_store: &mut TerminalImageStore,
    id: u32,
    sizing: CellSizing,
    cell_px: (u16, u16),
) -> Option<u16> {
    let cur = term.grid().cursor.point;
    let max_cols = col_u16(term.columns());
    img_store
        .place_image(
            id,
            i64::from(cur.line.0),
            col_u16(cur.column.0),
            sizing,
            cell_px,
            max_cols,
        )
        .map(|(_, r)| r)
}

/// Moves the cursor below an image that covers `rows` rows.
fn advance_rows(
    parser: &mut Processor,
    term_guard: &mut Term<Listener>,
    img_store: &mut TerminalImageStore,
    rows: u16,
) {
    let newlines = "\r\n".repeat(usize::from(rows));
    advance_bytes(parser, term_guard, img_store, newlines.as_bytes());
}

/// The address of the first cell of grid line `line`, which moves with the line when the grid
/// scrolls: comparing it before and after shows how far the screen moved.
fn line_addr(grid: &Grid<Cell>, line: i32) -> usize {
    std::ptr::from_ref(&grid[Line(line)][Column(0)]).addr()
}

/// Feeds `bytes` to the parser and shifts image placements and prompt marks by the lines the
/// screen scrolled. When overlays are tracked, sub-slices large bursts so `Grid`'s ring buffer
/// can never wrap a full 360° back onto `line0_addr` in a single `parser.advance` call.
fn advance_bytes(
    parser: &mut Processor,
    term_guard: &mut Term<Listener>,
    img_store: &mut TerminalImageStore,
    bytes: &[u8],
) {
    if bytes.is_empty() {
        return;
    }
    let track_scroll = !term_guard.mode().contains(TermMode::ALT_SCREEN)
        && (!img_store.placements().is_empty() || !img_store.prompts().is_empty());
    if !track_scroll {
        parser.advance(term_guard, bytes);
        return;
    }
    let cols = term_guard.columns().max(1);
    let mut rest = bytes;
    while !rest.is_empty() {
        if term_guard.mode().contains(TermMode::ALT_SCREEN)
            || (img_store.placements().is_empty() && img_store.prompts().is_empty())
        {
            parser.advance(term_guard, rest);
            return;
        }
        let ring = term_guard.grid().history_size() + term_guard.screen_lines();
        let half_ring = (ring / 2).max(1);
        let take = next_tracked_slice(rest, cols, half_ring);
        let (head, tail) = rest.split_at(take);
        rest = tail;
        let grid = term_guard.grid();
        let (old_hist, line0_addr) = (grid.history_size(), line_addr(grid, 0));
        parser.advance(term_guard, head);
        if term_guard.mode().contains(TermMode::ALT_SCREEN) {
            continue;
        }
        let scrolled = scrolled_lines(term_guard.grid(), old_hist, line0_addr);
        if scrolled > 0 {
            img_store.on_grid_scrolled(scrolled, i64::from(term_guard.topmost_line().0));
        }
    }
}

/// Picks a non-empty prefix of `bytes` whose vertical motion (linefeeds, soft wraps, or one CSI
/// scroll sequence) stays strictly below `half_ring` rows so `line0_addr` cannot wrap onto itself.
fn next_tracked_slice(bytes: &[u8], cols: usize, half_ring: usize) -> usize {
    let mut lf = 0usize;
    for (idx, &b) in bytes.iter().enumerate() {
        if b == 0x1B && idx > 0 && (lf > 0 || idx >= cols) {
            return idx;
        }
        if matches!(b, b'\n' | 0x0B | 0x0C) {
            lf += 1;
        }
        let soft_wraps = (idx + 1) / cols;
        if lf + soft_wraps >= half_ring {
            return idx + 1;
        }
    }
    bytes.len()
}

/// How many lines the screen scrolled since line 0 started at `line0_addr` with `old_hist`
/// lines of history: found by where that line is now, or the whole grid when it is gone.
fn scrolled_lines(grid: &Grid<Cell>, old_hist: usize, line0_addr: usize) -> i64 {
    let new_hist = grid.history_size();
    if line_addr(grid, 0) == line0_addr {
        0
    } else if new_hist > old_hist && line_addr(grid, -grid_i32(new_hist - old_hist)) == line0_addr {
        i64::from(grid_i32(new_hist - old_hist))
    } else {
        (1..=new_hist)
            .find(|&d| line_addr(grid, -grid_i32(d)) == line0_addr)
            .map_or(i64::from(grid_i32(new_hist + grid.screen_lines())), |d| {
                i64::from(grid_i32(d))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{GridSize, Waker, sync_gate};
    use alacritty_terminal::sync::FairMutex;
    use alacritty_terminal::term::Config;
    use std::sync::atomic::{AtomicBool, AtomicU64};
    use std::sync::mpsc::channel;
    use std::sync::{Arc, Mutex};

    #[test]
    fn exact_ring_wrap_chunk_shifts_and_prunes_prompts_instead_of_aliasing_line0() {
        let (events, _rx) = channel();
        let wake: Waker = Arc::new(|| {});
        let size = GridSize {
            columns: 20,
            lines: 6,
        };
        let listener = Listener {
            events: events.clone(),
            wake: Arc::clone(&wake),
            visible: Arc::new(AtomicBool::new(true)),
            output_seq: Arc::new(AtomicU64::new(0)),
            unread_woke: Arc::new(AtomicBool::new(false)),
            replaying: Arc::new(AtomicBool::new(false)),
            sync_gate: sync_gate::SyncGate::new(),
        };
        let config = Config {
            scrolling_history: 8,
            ..Config::default()
        };
        let shared = Shared {
            term: Arc::new(FairMutex::new(Term::new(config, &size, listener.clone()))),
            images: Arc::new(Mutex::new(TerminalImageStore::new())),
            cell_pixels: Arc::new(Mutex::new((8, 16))),
            events,
            visible: listener.visible,
            unread_woke: listener.unread_woke,
            replaying: listener.replaying,
            output_seq: listener.output_seq,
            sync_gate: listener.sync_gate,
            wake,
        };
        let mut scanner = EscapeScanner::new();
        let mut parser = Processor::new();

        // Fill history completely (`8` scrollback + `6` screen = `14` ring slots), then place a prompt.
        process_pty_chunk(
            &"fill\r\n".repeat(20).into_bytes(),
            &mut scanner,
            &mut parser,
            &shared,
            &mut |_| {},
        );
        process_pty_chunk(
            b"\x1b]133;A\x07anchored-prompt",
            &mut scanner,
            &mut parser,
            &shared,
            &mut |_| {},
        );
        assert_eq!(shared.images.lock().unwrap().prompts().len(), 1);

        // Feed an exact multiple of the `14`-row ring (`14` newlines) in a single chunk.
        process_pty_chunk(
            &"\r\n".repeat(14).into_bytes(),
            &mut scanner,
            &mut parser,
            &shared,
            &mut |_| {},
        );
        assert!(
            shared.images.lock().unwrap().prompts().is_empty(),
            "prompt survived an exact 360-degree 14-row ring wrap"
        );

        // Verify exact soft-wrap tracking: `20 * 14` chars from `(line=5, col=0)` triggers `13`
        // wraps (shifting `abs_line` `5 -> -8 == topmost_line`) with `WRAPNEXT` armed, and one
        // more char triggers wrap #14 (`14`-slot ring wrap) pruning it cleanly off scrollback.
        process_pty_chunk(
            b"\x1b]133;A\x07",
            &mut scanner,
            &mut parser,
            &shared,
            &mut |_| {},
        );
        assert_eq!(shared.images.lock().unwrap().prompts()[0].abs_line, 5);
        process_pty_chunk(
            &vec![b'x'; 20 * 14],
            &mut scanner,
            &mut parser,
            &shared,
            &mut |_| {},
        );
        assert_eq!(shared.images.lock().unwrap().prompts()[0].abs_line, -8);
        process_pty_chunk(b"x", &mut scanner, &mut parser, &shared, &mut |_| {});
        assert!(
            shared.images.lock().unwrap().prompts().is_empty(),
            "prompt survived an exact 360-degree soft-wrap burst"
        );
    }
}
