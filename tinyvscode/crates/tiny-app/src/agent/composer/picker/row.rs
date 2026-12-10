//! One row of the composer's `/` and `@` list: an icon, the name with the typed letters in
//! the link color, its folder or description dimmer after it, and where it comes from at the
//! right. A row whose group differs from the row above starts under a hairline.
use std::ops::Range;

use egui::text::LayoutJob;
use egui::{Color32, CornerRadius, FontId, Role, Sense, Ui, WidgetInfo};
use tiny_ui::design;
use tiny_ui::file_icons::Tint;

use crate::shell::overlay::{Span, append_marked};
use crate::shell::smoke::publish_button;

/// The narrowest list that still shows a row's origin at its right.
const TRAILING_FROM: f32 = 1.5 * design::TAB_MAX;

/// One row: a name, a line that says what it is, and how they are drawn.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::agent) struct Row {
    /// A glyph and its color: a file's kind, a skill's box, a command's prompt.
    pub icon: Option<(&'static str, Tint)>,
    pub title: String,
    /// The byte ranges of `title` that the query matched.
    pub marks: Vec<Range<usize>>,
    pub detail: String,
    /// The byte ranges of `detail` that the query matched.
    pub detail_marks: Vec<Range<usize>>,
    /// Where the row comes from (`workspace`, `personal`, `command`), at the right.
    pub trailing: String,
    /// Rows of one group sit together; a hairline parts two groups.
    pub group: u8,
}

#[cfg(any(test, feature = "scripted"))]
impl Row {
    /// A row with a name and a detail and nothing marked (the design lab's fixture rows).
    pub(in crate::agent) fn plain(title: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            detail: detail.into(),
            ..Self::default()
        }
    }
}

/// The colors a row is drawn in, from the theme.
#[derive(Debug, Clone, Copy)]
pub(in crate::agent) struct Look {
    /// The typed letters.
    pub link: Color32,
    /// The terminal colors a file icon is tinted with (`Theme::code`).
    pub code: [Color32; 6],
}

impl Look {
    pub(in crate::agent) fn of(theme: &tiny_ui::theme::Theme) -> Self {
        Self {
            link: theme.link,
            code: theme.code,
        }
    }

    fn tint(&self, tint: Tint, weak: Color32) -> Color32 {
        tint.ansi()
            .and_then(|ansi| ansi.checked_sub(1))
            .and_then(|index| self.code.get(index).copied())
            .unwrap_or(weak)
    }
}

/// The title and detail of `row` as one line: the title in `text`, the detail smaller in
/// `weak`, the marked letters of both in `link`.
pub(super) fn text_job(
    ui: &Ui,
    row: &Row,
    (text, weak, link): (Color32, Color32, Color32),
) -> LayoutJob {
    let body = egui::TextStyle::Body.resolve(ui.style());
    let small = FontId::proportional(design::SMALL);
    let mut job = LayoutJob::default();
    let title = Span::new(0..row.title.len(), 0.0);
    append_marked(&mut job, &row.title, title, &row.marks, (body, text), link);
    if !row.detail.is_empty() {
        let detail = Span::new(0..row.detail.len(), 2.0 * design::UNIT);
        let marks = &row.detail_marks;
        append_marked(&mut job, &row.detail, detail, marks, (small, weak), link);
    }
    job
}

/// Draws `row`, lit when it is the highlighted one, under a hairline when `divided`.
/// Returns whether it was clicked.
pub(super) fn paint(ui: &mut Ui, row: &Row, lit: bool, divided: bool, look: &Look) -> bool {
    let size = egui::vec2(ui.available_width(), design::ROW);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::ListBoxOption, true, lit, &row.title));
    publish_button(ui.ctx(), &row.title, rect);
    if !ui.is_rect_visible(rect) {
        return response.clicked();
    }
    let radius = CornerRadius::same(design::RADIUS);
    if lit {
        ui.painter()
            .rect_filled(rect, radius, design::selected_fill(ui));
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, radius, design::hover_fill(ui));
    }
    if divided {
        let x = rect.x_range();
        ui.painter().hline(x, rect.top(), design::soft_line(ui));
    }
    let visuals = ui.visuals();
    let (text, weak) = (visuals.text_color(), visuals.weak_text_color());
    let pad = f32::from(design::PAD);
    let mut left = rect.left() + pad;
    if let Some((glyph, tint)) = row.icon {
        let center = egui::pos2(left + design::ICON / 2.0, rect.center().y);
        let font = FontId::proportional(design::ICON * 0.875);
        let color = look.tint(tint, weak);
        ui.painter()
            .text(center, egui::Align2::CENTER_CENTER, glyph, font, color);
        left += design::ICON + 1.5 * design::UNIT;
    }
    let mut right = rect.right() - pad;
    if !row.trailing.is_empty() && rect.width() >= TRAILING_FROM {
        // Secondary text is held to the text floor on the selection fill, as in the overlays.
        let color = if lit { text } else { weak };
        let tag = design::label_galley(ui, &row.trailing, design::SMALL, color, rect.width() / 3.0);
        right -= tag.size().x;
        design::paint_left(ui, rect, right, tag);
        right -= 2.0 * design::UNIT;
    }
    let galley = design::one_line(ui, text_job(ui, row, (text, weak, look.link)), right - left);
    let cut = galley.elided;
    design::paint_left(ui, rect, left, galley);
    let response = if cut {
        let whole = if row.detail.is_empty() {
            row.title.clone()
        } else {
            format!("{}\n{}", row.title, row.detail)
        };
        response.on_hover_text(whole)
    } else {
        response
    };
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marked_letters_take_the_link_color_and_the_rest_keep_theirs() {
        let ctx = tiny_ui::typeface::test_context();
        let (text, weak, link) = (Color32::WHITE, Color32::GRAY, Color32::BLUE);
        let row = Row {
            title: "instructions.ts".into(),
            marks: vec![Range { start: 0, end: 4 }],
            detail: "packages/src".into(),
            detail_marks: vec![Range { start: 9, end: 12 }],
            ..Row::default()
        };
        let mut job = LayoutJob::default();
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            job = text_job(ui, &row, (text, weak, link));
        });
        output.drop_without_applying_deltas();
        let spans: Vec<(&str, Color32)> = job
            .sections
            .iter()
            .map(|section| {
                (
                    &job.text[section.byte_range.start.0..section.byte_range.end.0],
                    section.format.color,
                )
            })
            .collect();
        assert_eq!(
            spans,
            [
                ("inst", link),
                ("ructions.ts", text),
                ("packages/", weak),
                ("src", link)
            ]
        );
        let detail_size = job.sections[2].format.font_id.size;
        assert!(
            detail_size < job.sections[0].format.font_id.size,
            "the folder is smaller"
        );
    }

    #[test]
    fn a_file_icon_takes_its_language_color_and_an_unknown_one_the_dim_color() {
        let theme = tiny_ui::theme::Theme::dark();
        let look = Look::of(&theme);
        assert_eq!(look.tint(Tint::Red, Color32::GRAY), theme.code[0]);
        assert_eq!(look.tint(Tint::Cyan, Color32::GRAY), theme.code[5]);
        assert_eq!(look.tint(Tint::Dim, Color32::GRAY), Color32::GRAY);
    }
}
