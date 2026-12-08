//! Inline terminal graphics (`Kitty Graphics Protocol` + `iTerm2 OSC 1337`) and `OSC 7`
//! working-directory tracking, implemented as a streaming byte pre-scanner before `vte`.
//!
//! Security invariants:
//! - Only inline base64 payloads (`t=d`) are accepted; `t=f` (file), `t=t` (temp file) and
//!   `t=s` (shared memory) are rejected so untrusted terminal output can never exfiltrate
//!   files from disk.
//! - Buffered escape sequences are capped at `16 MiB`, decompressed payloads at `64 MiB`
//!   (`<= 4096x4096` RGBA), and resident image pixels across a terminal at `24 MiB` with LRU
//!   eviction.
//!
//! The parts: [`scanner`] splits the byte stream; [`kitty`], [`iterm`] and [`osc`] read the
//! sequences it intercepts; [`decode`] and [`png`] turn payloads into pixels; [`store`] keeps
//! the images, their placements and the prompt marks of one terminal.

#![forbid(unsafe_code)]

mod decode;
mod iterm;
mod kitty;
mod osc;
mod png;
pub mod program_status;
mod scanner;
mod store;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::Arc;

pub use self::decode::{decode_base64, decode_png_or_pnm};
pub use self::program_status::{Osc7501Action, PaneProgramStatus, ProgramRecord, ProgramState};
pub use self::scanner::EscapeScanner;
pub use self::store::TerminalImageStore;

/// Maximum raw escape buffer retained while waiting for `ST`/`BEL` (`16 MiB`).
const MAX_ESCAPE_BUFFER_BYTES: usize = 16 << 20;
/// Maximum single image dimension in pixels (`4096 x 4096`).
const MAX_IMAGE_DIMENSION: u32 = 4096;
/// Maximum decompressed RGBA byte count per image (`64 MiB`).
const MAX_DECOMPRESSED_BYTES: usize =
    (MAX_IMAGE_DIMENSION as usize) * (MAX_IMAGE_DIMENSION as usize) * 4;
/// Maximum resident decoded image bytes per terminal (`24 MiB`).
pub const MAX_IMAGE_STORE_BYTES: usize = 24 << 20;

/// Decoded RGBA8 image ready for upload to an `egui` texture on the UI thread.
#[derive(Clone, Debug)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
}

impl DecodedImage {
    pub fn byte_len(&self) -> usize {
        self.rgba.len()
    }
}

/// Cell-sizing request attached to an inline image placement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CellSizing {
    pub cols: Option<u16>,
    pub rows: Option<u16>,
    /// When `true` (`Kitty C=1`), cursor does not advance below the placed image.
    pub do_not_move_cursor: bool,
}

/// High-level side effects emitted by [`EscapeScanner::feed`] alongside passthrough bytes.
#[derive(Clone, Debug)]
pub enum ScannerCommand {
    /// Flush passthrough terminal bytes collected prior to an inline image command so cursor
    /// coordinates match exact stream order.
    FlushPassthrough(Vec<u8>),
    /// Reply bytes to write back to the PTY (e.g. Kitty `OK` / error responses).
    PtyReply(Vec<u8>),
    /// Store decoded image under `id` (0 = ephemeral auto-assigned ID) and optionally place it.
    StoreImage {
        id: Option<u32>,
        image: DecodedImage,
        place: Option<CellSizing>,
    },
    /// Place a previously transmitted Kitty image `id` at the current cursor.
    PlaceImage { id: u32, sizing: CellSizing },
    /// Delete placements (`None` = clear all images/placements; `Some(id)` = by image ID).
    DeleteImages(Option<u32>),
    /// Shell reported its working directory via `OSC 7` (`file://...`).
    CwdChanged(PathBuf),
    /// Shell integration `OSC 133;A` prompt start on the current cursor line.
    PromptStart,
    /// Shell integration `OSC 133;B` user command input start.
    CommandInput,
    /// Shell integration `OSC 133;C` command execution start.
    CommandStart,
    /// Shell integration `OSC 133;D[;exit_code]` command completion.
    CommandFinished(Option<i32>),
    /// `OSC 7501` (`Program Status Protocol`) status update or clear.
    ProgramStatus(Osc7501Action),
    /// Full terminal reset (`RIS`, `ESC c`).
    FullReset,
    /// DEC Private Mode `2026` (`CSI ? 2026 h`) synchronized output frame start.
    BeginSyncUpdate,
    /// DEC Private Mode `2026` (`CSI ? 2026 l` or `ESC c`) synchronized output frame end.
    EndSyncUpdate,
}

/// One placed inline image anchored to an absolute scrollback+viewport row (`abs_line`).
#[derive(Clone, Debug)]
pub struct ImagePlacement {
    pub image_id: u32,
    pub abs_line: i64,
    pub col: u16,
    pub cols: u16,
    pub rows: u16,
}

/// Recorded `OSC 133` shell prompt anchor in `alacritty_terminal` grid line coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PromptMark {
    pub abs_line: i64,
    pub exit_code: Option<i32>,
}
