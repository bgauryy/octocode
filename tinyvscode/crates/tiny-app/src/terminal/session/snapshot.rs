//! The visible screen as styled runs, with the inline images, prompt marks and cursor on it.

use std::sync::Arc;

use alacritty_terminal::grid::{Dimensions, Indexed};
use alacritty_terminal::selection::SelectionRange;
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Rgb};

use super::palette::dim;
use super::{
    CursorKind, Palette, Run, Snapshot, Terminal, VisibleImage, VisiblePrompt, col_u16, grid_i32,
    line_i32,
};

/// How cells get their colors: the program's color table, the palette, the selection.
struct Paint<'a> {
    colors: &'a Colors,
    selection: Option<SelectionRange>,
    palette: &'a Palette,
}

impl Paint<'_> {
    fn resolve(&self, color: Color) -> Rgb {
        match color {
            Color::Spec(rgb) => rgb,
            Color::Indexed(index) => {
                self.colors[usize::from(index)].unwrap_or_else(|| self.palette.indexed(index))
            }
            Color::Named(name) => self.colors[name].unwrap_or_else(|| self.palette.named(name)),
        }
    }

    /// Foreground and background of a cell, swapped when it is inverse or selected (not both).
    fn cell_colors(&self, cell: &Indexed<&Cell>) -> (Rgb, Option<Rgb>) {
        let selected = self
            .selection
            .is_some_and(|range| range.contains(cell.point));
        let mut fg = self.resolve(cell.fg);
        let mut bg =
            (cell.bg != Color::Named(NamedColor::Background)).then(|| self.resolve(cell.bg));
        if cell.flags.contains(Flags::INVERSE) != selected {
            let old_bg = bg.unwrap_or(self.palette.background);
            bg = Some(fg);
            fg = old_bg;
        }
        (fg, bg)
    }
}

impl Terminal {
    /// The visible screen as styled runs and visible inline images.
    pub fn snapshot(&self, palette: &Palette) -> Snapshot {
        let term = self.term.lock();
        let content = term.renderable_content();
        let offset = grid_i32(content.display_offset);
        let lines = usize::from(self.size.lines);
        let mut rows: Vec<Vec<Run>> = vec![Vec::new(); lines];
        let paint = Paint {
            colors: content.colors,
            selection: content.selection,
            palette,
        };

        for cell in content.display_iter {
            let row = cell.point.line.0 + offset;
            if let Some(runs) = usize::try_from(row).ok().and_then(|row| rows.get_mut(row)) {
                add_cell(runs, &cell, &paint);
            }
        }

        let display_offset = content.display_offset;
        let history_size = term.grid().history_size();
        let (images, prompts) = if content.mode.contains(TermMode::ALT_SCREEN) {
            (Vec::new(), Vec::new())
        } else {
            self.overlays(offset)
        };

        let screen_lines = i32::from(self.size.lines);
        let cursor_row = content.cursor.point.line.0 + offset;
        let cursor_visible =
            content.cursor.shape != CursorShape::Hidden && (0..screen_lines).contains(&cursor_row);
        Snapshot {
            rows,
            images,
            prompts,
            display_offset,
            history_size,
            cursor: cursor_visible.then(|| {
                (
                    u16::try_from(cursor_row).expect("invariant: the cursor row is on screen"),
                    col_u16(content.cursor.point.column.0),
                )
            }),
            cursor_shape: match content.cursor.shape {
                CursorShape::Underline => CursorKind::Underline,
                CursorShape::Beam => CursorKind::Beam,
                _ => CursorKind::Block,
            },
        }
    }

    /// The inline images and prompt marks that overlap the screen at `offset` lines up.
    fn overlays(&self, offset: i32) -> (Vec<VisibleImage>, Vec<VisiblePrompt>) {
        let mut visible_images = Vec::new();
        let mut visible_prompts = Vec::new();
        let Ok(img_store) = self.images.lock() else {
            return (visible_images, visible_prompts);
        };
        let lines = i32::from(self.size.lines);
        for p in img_store.placements() {
            let vis_row = line_i32(p.abs_line).saturating_add(offset);
            let end_row = vis_row.saturating_add(i32::from(p.rows));
            if end_row > 0 && vis_row < lines {
                visible_images.push(VisibleImage {
                    image_id: p.image_id,
                    row: vis_row,
                    col: p.col,
                    cols: p.cols,
                    rows: p.rows,
                });
            }
        }
        for m in img_store.prompts() {
            let vis_row = line_i32(m.abs_line).saturating_add(offset);
            if (0..lines).contains(&vis_row) {
                visible_prompts.push(VisiblePrompt {
                    row: u16::try_from(vis_row).expect("invariant: the prompt row is on screen"),
                    exit_code: m.exit_code,
                });
            }
        }
        (visible_images, visible_prompts)
    }

    /// The visible screen as plain text, one line per row with trailing blanks removed.
    #[cfg(test)]
    pub fn screen_text(&self) -> String {
        self.snapshot(&Palette::DARK)
            .rows
            .iter()
            .map(|runs| {
                let mut line = String::new();
                let mut col_cursor = 0usize;
                for run in runs {
                    let pad = usize::from(run.column).saturating_sub(col_cursor);
                    line.extend(std::iter::repeat_n(' ', pad));
                    line.push_str(&run.text);
                    col_cursor = usize::from(run.column) + usize::from(run.width);
                }
                line.trim_end().to_owned()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Adds one cell to its row's runs: joined to the previous run when they read as one word in
/// the same style, a run of its own otherwise; blank unstyled cells add nothing.
fn add_cell(runs: &mut Vec<Run>, cell: &Indexed<&Cell>, paint: &Paint) {
    let flags = cell.flags;
    if flags.contains(Flags::WIDE_CHAR_SPACER) {
        return;
    }
    let (mut fg, bg) = paint.cell_colors(cell);
    if flags.contains(Flags::LEADING_WIDE_CHAR_SPACER) {
        // Only paint selection/non-default background on the wrap padding cell.
        if bg.is_some() {
            runs.push(Run {
                column: col_u16(cell.point.column.0),
                text: String::from(" "),
                width: 1,
                fg,
                bg,
                bold: false,
                italic: false,
                underline: false,
                strike: false,
                hyperlink: None,
            });
        }
        return;
    }
    if flags.contains(Flags::DIM) {
        fg = dim(fg);
    }
    let ch = if flags.contains(Flags::HIDDEN) {
        ' '
    } else {
        cell.c
    };
    let hyperlink = cell.hyperlink().map(|h| Arc::<str>::from(h.uri()));
    if ch == ' '
        && bg.is_none()
        && hyperlink.is_none()
        && !flags.intersects(Flags::ALL_UNDERLINES | Flags::STRIKEOUT)
    {
        return;
    }
    let width = if flags.contains(Flags::WIDE_CHAR) {
        2
    } else {
        1
    };
    let zerowidth = cell.zerowidth();
    let can_join = zerowidth.is_none_or(<[char]>::is_empty)
        && !crate::terminal::box_draw::is_procedural_glyph(ch)
        && ((ch.is_ascii() && width == 1) || is_cursive_joining_script(ch));
    let mut text = String::from(ch);
    if let Some(zw) = zerowidth {
        text.extend(zw);
    }
    push_run(
        runs,
        Run {
            column: col_u16(cell.point.column.0),
            text,
            width,
            fg,
            bg,
            bold: flags.contains(Flags::BOLD),
            italic: flags.contains(Flags::ITALIC),
            underline: flags.intersects(Flags::ALL_UNDERLINES),
            strike: flags.contains(Flags::STRIKEOUT),
            hyperlink,
        },
        can_join,
    );
}

/// Appends `run`, a single character, to the last run when `can_join` and it continues it in
/// the same script and style; pushes it otherwise.
fn push_run(runs: &mut Vec<Run>, run: Run, can_join: bool) {
    let ch = run.text.chars().next().unwrap_or(' ');
    if can_join
        && let Some(last) = runs.last_mut()
        && last.column + last.width == run.column
        && ((ch.is_ascii() && last.text.is_ascii())
            || (is_cursive_joining_script(ch) && last.text.chars().all(is_cursive_joining_script)))
        && (
            last.fg,
            last.bg,
            last.bold,
            last.italic,
            last.underline,
            last.strike,
            &last.hyperlink,
        ) == (
            run.fg,
            run.bg,
            run.bold,
            run.italic,
            run.underline,
            run.strike,
            &run.hyperlink,
        )
    {
        last.text.push(ch);
        last.width += run.width;
        return;
    }
    runs.push(run);
}

fn is_cursive_joining_script(ch: char) -> bool {
    matches!(
        u32::from(ch),
        0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF
    )
}
