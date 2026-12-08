//! Pixel-exact procedural rendering for terminal box-drawing (`U+2500..=U+257F`), block
//! elements (`U+2580..=U+259F`), Braille patterns (`U+2800..=U+28FF`), and Powerline symbols
//! (`U+E0B0..=U+E0B6`).
//!
//! Font glyphs for these ranges suffer from subpixel row gaps because line height exceeds
//! font ascender + descender. Painting geometry aligned directly to the terminal cell `Rect`
//! produces seamless TUI borders (`tmux`, `lazygit`, Claude/Codex boxes), `btop` Braille
//! charts, progress bars and Powerline prompts even when no Nerd Font is installed.
//!
//! - `specs`: the arm table of the box-drawing range;
//! - `lines`: box-drawing lines, tees and crosses; `shapes`: their dashes, arcs and diagonals;
//! - `blocks`: block elements, Braille and Powerline symbols.

#![forbid(unsafe_code)]

mod blocks;
mod lines;
mod shapes;
mod specs;

use eframe::egui::{Color32, Painter, Rect};

/// Returns `true` when `ch` is drawn procedurally by [`paint_cell_glyph`].
#[inline]
pub fn is_procedural_glyph(ch: char) -> bool {
    matches!(
        u32::from(ch),
        0x2500..=0x259F | 0x2800..=0x28FF | 0xE0B0..=0xE0B6
    )
}

/// Paints `ch` inside `cell_rect` using `fg`. Returns `true` if handled procedurally.
pub fn paint_cell_glyph(painter: &Painter, cell_rect: Rect, ch: char, fg: Color32) -> bool {
    let cp = u32::from(ch);
    // Each range below is at most 256 code points wide, so its offset fits in a `u8`.
    let offset = |start: u32| u8::try_from(cp - start).expect("invariant: offset within a range");
    match cp {
        0x2500..=0x257F => {
            lines::paint_box_drawing(painter, cell_rect, usize::from(offset(0x2500)), fg);
            true
        }
        0x2580..=0x259F => {
            blocks::paint_block_element(painter, cell_rect, offset(0x2580), fg);
            true
        }
        0x2800..=0x28FF => {
            blocks::paint_braille(painter, cell_rect, offset(0x2800), fg);
            true
        }
        0xE0B0..=0xE0B6 => {
            blocks::paint_powerline(painter, cell_rect, offset(0xE0B0), fg);
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui;
    use eframe::egui::Pos2;

    use super::*;

    #[test]
    fn covers_all_box_block_braille_and_powerline_ranges_without_panicking() {
        let ctx = crate::look::typeface::test_context();
        let rect = Rect::from_min_size(Pos2::new(10.0, 20.0), egui::vec2(8.0, 16.0));
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let painter = ui.painter();
            for cp in (0x2500u32..=0x259F)
                .chain(0x2800..=0x28FF)
                .chain(0xE0B0..=0xE0B6)
            {
                let ch = char::from_u32(cp).unwrap();
                assert!(is_procedural_glyph(ch));
                assert!(paint_cell_glyph(painter, rect, ch, Color32::WHITE));
            }
            assert!(!is_procedural_glyph('A'));
            assert!(!paint_cell_glyph(painter, rect, 'A', Color32::WHITE));
        });
        out.textures_delta.clear();
    }
}
