//! What the terminal hands its view: the grid size, and a snapshot of the visible screen.

use std::sync::Arc;

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::vte::ansi::Rgb;

/// Grid size in cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridSize {
    pub columns: u16,
    pub lines: u16,
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        usize::from(self.lines)
    }

    fn screen_lines(&self) -> usize {
        usize::from(self.lines)
    }

    fn columns(&self) -> usize {
        usize::from(self.columns)
    }
}

/// One run of cells of a row that share a style.
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one flag per SGR attribute, each read on its own by the view"
)]
pub struct Run {
    pub column: u16,
    pub text: String,
    /// Cells covered; larger than the character count for wide characters.
    pub width: u16,
    pub fg: Rgb,
    pub bg: Option<Rgb>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// Optional `OSC 8` hyperlink target (`\x1b]8;;url\x1b\\`).
    pub hyperlink: Option<Arc<str>>,
}

/// Visible inline image placement in viewport-relative cell coordinates (`row` may be
/// negative when the top of the image is scrolled just off the top edge).
#[derive(Debug, Clone)]
pub struct VisibleImage {
    pub image_id: u32,
    pub row: i32,
    pub col: u16,
    pub cols: u16,
    pub rows: u16,
}

/// Visible `OSC 133` prompt marker in viewport-relative row coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisiblePrompt {
    pub row: u16,
    pub exit_code: Option<i32>,
}

/// Match location inside the terminal scrollback or visible grid (`abs_line` is
/// `alacritty_terminal` grid `Line::0`, `col_end` is exclusive).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchMatch {
    pub abs_line: i32,
    pub col_start: u16,
    pub col_end: u16,
}

/// What the screen shows right now.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    /// Runs per visible line, top to bottom.
    pub rows: Vec<Vec<Run>>,
    /// One extra scrollback row immediately above visible row `0` when
    /// `display_offset < history_size`, used for sub-line pixel scroll painting.
    pub top_overhang_row: Option<Vec<Run>>,
    /// Visible inline images overlapping the current viewport.
    pub images: Vec<VisibleImage>,
    /// Visible `OSC 133` prompt markers on screen.
    pub prompts: Vec<VisiblePrompt>,
    /// Lines currently scrolled up into history (`0` = at live bottom).
    pub display_offset: usize,
    /// Total scrollback lines stored above the visible viewport.
    pub history_size: usize,
    /// Cursor cell as (line, column), or `None` when hidden or scrolled out of view.
    pub cursor: Option<(u16, u16)>,
    pub cursor_shape: CursorKind,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CursorKind {
    #[default]
    Block,
    Underline,
    Beam,
}
