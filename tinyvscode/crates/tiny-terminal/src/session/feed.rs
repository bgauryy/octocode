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
/// screen scrolled.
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
    let (old_hist, line0_addr) = if track_scroll {
        let grid = term_guard.grid();
        (grid.history_size(), line_addr(grid, 0))
    } else {
        (0, 0)
    };
    parser.advance(term_guard, bytes);
    if !track_scroll || term_guard.mode().contains(TermMode::ALT_SCREEN) {
        return;
    }
    let scrolled = scrolled_lines(term_guard.grid(), old_hist, line0_addr);
    if scrolled > 0 {
        img_store.on_grid_scrolled(scrolled, i64::from(term_guard.topmost_line().0));
    }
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
