//! The visible screen as styled runs, with the inline images, prompt marks and cursor on it.

use std::sync::Arc;

use alacritty_terminal::grid::{Dimensions, Indexed};
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::selection::SelectionRange;
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Rgb};

use super::palette::{self, dim};
use super::{
    AnsiPalette, CursorKind, Run, Snapshot, Terminal, VisibleImage, VisiblePrompt, col_u16,
    grid_i32, line_i32,
};

/// Returns `true` when `ch` belongs to box-drawing (`U+2500..=U+257F`), block elements
/// (`U+2580..=U+259F`), Braille patterns (`U+2800..=U+28FF`), or Powerline symbols
/// (`U+E0B0..=U+E0B6`), which views draw procedurally one cell at a time.
#[inline]
pub fn is_procedural_glyph(ch: char) -> bool {
    matches!(
        u32::from(ch),
        0x2500..=0x259F | 0x2800..=0x28FF | 0xE0B0..=0xE0B6
    )
}

/// How cells get their colors: the program's color table, the palette, the selection.
struct Paint<'a> {
    colors: &'a Colors,
    selection: Option<SelectionRange>,
    palette: &'a AnsiPalette,
    /// The last color asked of [`Paint::readable`] and its answer: cells next to each other
    /// mostly share one.
    readable: std::cell::Cell<Option<(Rgb, Rgb)>>,
}

impl Paint<'_> {
    fn resolve(&self, color: Color) -> Rgb {
        match color {
            Color::Spec(rgb) => rgb,
            Color::Indexed(index) => self.colors[usize::from(index)]
                .unwrap_or_else(|| palette::indexed(self.palette, index)),
            Color::Named(name) => {
                self.colors[name].unwrap_or_else(|| palette::named(self.palette, name))
            }
        }
    }

    /// `color` as text on the terminal's own background, at the contrast floor
    /// ([`palette::readable`]).
    fn readable(&self, color: Rgb) -> Rgb {
        if let Some((asked, answer)) = self.readable.get()
            && asked == color
        {
            return answer;
        }
        let answer = palette::readable(self.palette, color);
        self.readable.set(Some((color, answer)));
        answer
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
    pub fn snapshot(&self, palette: &AnsiPalette) -> Snapshot {
        let term = self.term.lock();
        let content = term.renderable_content();
        let offset = grid_i32(content.display_offset);
        let lines = usize::from(self.size.lines);
        let mut rows: Vec<Vec<Run>> = vec![Vec::new(); lines];
        let paint = Paint {
            colors: content.colors,
            selection: content.selection,
            palette,
            readable: std::cell::Cell::new(None),
        };

        for cell in content.display_iter {
            let row = cell.point.line.0 + offset;
            if let Some(runs) = usize::try_from(row).ok().and_then(|row| rows.get_mut(row)) {
                add_cell(runs, &cell, &paint);
            }
        }

        let display_offset = content.display_offset;
        let history_size = term.grid().history_size();
        let top_overhang_row = (!content.mode.contains(TermMode::ALT_SCREEN)
            && display_offset < history_size)
            .then(|| {
                let grid = term.grid();
                let above = Line(-offset - 1);
                let row = &grid[above];
                let cols = term.columns();
                let mut runs = Vec::new();
                for col in 0..cols {
                    let indexed = Indexed {
                        point: Point::new(above, Column(col)),
                        cell: &row[Column(col)],
                    };
                    add_cell(&mut runs, &indexed, &paint);
                }
                runs
            });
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
            top_overhang_row,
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
        self.snapshot(&AnsiPalette::default_dark())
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

#[inline]
fn is_skippable_blank(cell: &Indexed<&Cell>, flags: Flags, paint: &Paint<'_>) -> bool {
    (cell.c == ' ' || flags.contains(Flags::HIDDEN))
        && cell.bg == Color::Named(NamedColor::Background)
        && cell.extra.is_none()
        && !flags.intersects(
            Flags::INVERSE
                | Flags::ALL_UNDERLINES
                | Flags::STRIKEOUT
                | Flags::LEADING_WIDE_CHAR_SPACER,
        )
        && paint
            .selection
            .is_none_or(|range| !range.contains(cell.point))
}

/// Adds one cell to its row's runs: joined to the previous run when they read as one word in
/// the same style, a run of its own otherwise; blank unstyled cells add nothing.
fn add_cell(runs: &mut Vec<Run>, cell: &Indexed<&Cell>, paint: &Paint) {
    let flags = cell.flags;
    if flags.contains(Flags::WIDE_CHAR_SPACER) || is_skippable_blank(cell, flags, paint) {
        return;
    }
    let (mut fg, bg) = paint.cell_colors(cell);
    if flags.contains(Flags::LEADING_WIDE_CHAR_SPACER) {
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
    // Text on the terminal's own background is held to the contrast floor: a program's
    // colors are picked for one kind of theme. A cell with a background of its own keeps the
    // program's pair, and a glyph drawn as a shape (a box line, a Powerline edge) its color,
    // which has to meet its neighbour's.
    if bg.is_none() && !is_procedural_glyph(ch) {
        fg = paint.readable(fg);
    }
    let has_extra = cell.extra.is_some();
    let hyperlink = if has_extra { cell.hyperlink() } else { None };
    let link_uri = hyperlink
        .as_ref()
        .map(alacritty_terminal::term::cell::Hyperlink::uri);
    if ch == ' '
        && bg.is_none()
        && link_uri.is_none()
        && !flags.intersects(Flags::ALL_UNDERLINES | Flags::STRIKEOUT)
    {
        return;
    }
    let width = if flags.contains(Flags::WIDE_CHAR) {
        2
    } else {
        1
    };
    let zerowidth = if has_extra { cell.zerowidth() } else { None };
    let can_join = zerowidth.is_none_or(<[char]>::is_empty)
        && !is_procedural_glyph(ch)
        && ((ch.is_ascii() && width == 1) || is_cursive_joining_script(ch));
    let column = col_u16(cell.point.column.0);
    let bold = flags.contains(Flags::BOLD);
    let italic = flags.contains(Flags::ITALIC);
    let underline = flags.intersects(Flags::ALL_UNDERLINES);
    let strike = flags.contains(Flags::STRIKEOUT);

    // Merge into the previous run in place before allocating a per-cell String or Arc<str>.
    if can_join
        && let Some(last) = runs.last_mut()
        && last.column + last.width == column
        && ((ch.is_ascii() && last.text.is_ascii())
            || (is_cursive_joining_script(ch) && last.text.chars().all(is_cursive_joining_script)))
        && (
            last.fg,
            last.bg,
            last.bold,
            last.italic,
            last.underline,
            last.strike,
            last.hyperlink.as_deref(),
        ) == (fg, bg, bold, italic, underline, strike, link_uri)
    {
        last.text.push(ch);
        last.width += width;
        return;
    }

    let mut text = String::with_capacity(if can_join { 32 } else { ch.len_utf8() });
    text.push(ch);
    if let Some(zw) = zerowidth {
        text.extend(zw);
    }
    runs.push(Run {
        column,
        text,
        width,
        fg,
        bg,
        bold,
        italic,
        underline,
        strike,
        hyperlink: link_uri.map(Arc::<str>::from),
    });
}

fn is_cursive_joining_script(ch: char) -> bool {
    matches!(
        u32::from(ch),
        0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::palette::{MIN_CONTRAST, contrast, indexed, light};

    /// The runs of one cell holding `ch` in the prompt green of a dark terminal (color 76),
    /// on the terminal's own background or on one of the cell's own.
    fn green_cell(palette: &AnsiPalette, ch: char, own_background: bool) -> Vec<Run> {
        let mut cell = Cell {
            c: ch,
            fg: Color::Indexed(76),
            ..Cell::default()
        };
        if own_background {
            cell.bg = Color::Indexed(236);
        }
        let colors = Colors::default();
        let paint = Paint {
            colors: &colors,
            selection: None,
            palette,
            readable: std::cell::Cell::new(None),
        };
        let mut runs = Vec::new();
        let at = Indexed {
            point: Point::new(Line(0), Column(0)),
            cell: &cell,
        };
        add_cell(&mut runs, &at, &paint);
        runs
    }

    /// A program's text reads on the terminal's own background in a light theme; where the
    /// program set the background too, and for a glyph drawn as a shape, its colors stay.
    #[test]
    fn text_on_the_terminals_background_is_held_to_the_contrast_floor() {
        let palette = light();
        let green = indexed(&palette, 76);
        assert!(contrast(green, palette.background) < MIN_CONTRAST);

        let text = &green_cell(&palette, 'm', false)[0];
        assert!(contrast(text.fg, palette.background) >= MIN_CONTRAST);
        assert_eq!(green_cell(&palette, 'm', true)[0].fg, green);
        assert_eq!(green_cell(&palette, '\u{e0b0}', false)[0].fg, green);
        assert_eq!(green_cell(&palette, '\u{2502}', false)[0].fg, green);

        // On a dark ground the same green reads, and is left alone.
        let dark = AnsiPalette::default_dark();
        assert_eq!(green_cell(&dark, 'm', false)[0].fg, indexed(&dark, 76));
    }
}
