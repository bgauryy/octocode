//! Strike deleted labels through visible glyphs, independent of font ascent padding.

use egui::{Color32, Galley, Rect, Stroke, Ui, pos2, vec2};
use std::ops::Range;

fn ink_bounds(galley: &Galley, range: Range<usize>) -> Rect {
    let mut bounds = Rect::NOTHING;
    let mut index = 0;
    for row in &galley.rows {
        for glyph in &row.glyphs {
            if range.contains(&index) && !glyph.chr.is_whitespace() {
                let start = glyph.first_vertex as usize;
                if let Some(vertices) = row.visuals.mesh.vertices.get(start..start + 4) {
                    for vertex in vertices {
                        bounds.extend_with(vertex.pos + row.pos.to_vec2());
                    }
                }
            }
            index += 1;
        }
    }
    bounds
}

/// Paint a horizontal strike over a character range in a single-line label.
/// Uses its cached glyph mesh, so filenames, icons and secondary text remain one layout.
pub fn paint_struck_range(
    ui: &Ui,
    row: Rect,
    left: f32,
    galley: &Galley,
    range: Range<usize>,
    ink: Color32,
) {
    let bounds =
        ink_bounds(galley, range).translate(vec2(left, row.center().y - galley.size().y / 2.0));
    if bounds.is_positive() {
        ui.painter().line_segment(
            [
                pos2(bounds.left(), bounds.center().y),
                pos2(bounds.right(), bounds.center().y),
            ],
            Stroke::new(1.0, ink),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strike_uses_only_filename_ink_even_with_prefix_and_folder() {
        let ctx = crate::typeface::test_context();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            for width in [45., 300.] {
                let galley = super::super::label_galley(
                    ui,
                    "● deleted.rs folder",
                    13.,
                    Color32::WHITE,
                    width,
                );
                let bounds = ink_bounds(&galley, 2..12);
                assert!(bounds.is_positive());
                assert!(bounds.right() <= galley.mesh_bounds.right());
                assert!(bounds.left() > galley.mesh_bounds.left());
                assert!(!ink_bounds(&galley, 100..110).is_positive());
            }
        });
        output.textures_delta.clear();
    }
}
