//! Chunked UTF-8 [`PieceBuffer`] and word-coalescing undo/redo [`History`].

pub mod history;
pub mod indent;
pub mod piece;

pub use history::{History, MAX_BYTES as MAX_HISTORY_BYTES};
pub use piece::{PieceBuffer, WindowSlice};
