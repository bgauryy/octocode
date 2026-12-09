//! The floating Find bar: query box, match count, previous/next and close.

use eframe::egui::{self, CornerRadius, Key, Rect, Response, Ui, UiBuilder, Vec2, Visuals};

use super::{TermView, find_bar_rect, is_mac_cmd};
use crate::terminal::session::{SearchMatch, Terminal};
use tiny_ui::design::{self, IconButton};
use tiny_ui::icons;

/// What the user did in the Find bar this frame.
#[derive(Default)]
struct FindInput {
    close_bar: bool,
    step_dir: Option<isize>,
    input_focused: bool,
}

impl TermView {
    /// Draws the Find bar over the pane `outer`. Returns whether its query box holds focus.
    pub(super) fn draw_find_bar(
        &mut self,
        ui: &mut Ui,
        outer: Rect,
        terminal: &mut Terminal,
        hits: &[SearchMatch],
        term_response: &Response,
    ) -> bool {
        let bar = find_bar_rect(outer);
        let visuals = ui.visuals().clone();
        let painter = ui.painter_at(bar.expand(2.0));
        painter.rect_filled(
            bar,
            CornerRadius::same(design::RADIUS_LARGE),
            visuals.panel_fill,
        );
        painter.rect_stroke(
            bar,
            CornerRadius::same(design::RADIUS_LARGE),
            design::line(ui),
            egui::StrokeKind::Inside,
        );

        let mut input = FindInput::default();
        let inner = bar.shrink2(Vec2::new(6.0, 3.0));
        ui.scope_builder(
            UiBuilder::new().id_salt("term-find-bar").max_rect(inner),
            |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    self.query_box(ui, inner, terminal, &mut input);
                    self.count_and_buttons(ui, &visuals, hits, &mut input);
                });
            },
        );

        if let Some(dir) = input.step_dir
            && !hits.is_empty()
        {
            let len = hits.len();
            self.find_active = if dir < 0 {
                (self.find_active + len - 1) % len
            } else {
                (self.find_active + 1) % len
            };
            self.scroll_rest = 0.0;
            terminal.scroll_to_abs_line(hits[self.find_active].abs_line);
        }
        if input.close_bar {
            self.find_open = false;
            term_response.request_focus();
            return false;
        }
        input.input_focused
    }

    /// The query box and its keys: Escape closes, Cmd+K clears, Enter/F3/Cmd+G steps.
    fn query_box(&mut self, ui: &mut Ui, inner: Rect, terminal: &Terminal, input: &mut FindInput) {
        let edit = ui.add(
            egui::TextEdit::singleline(&mut self.find_query)
                .hint_text("Find in terminal…")
                .desired_width((inner.width() - 122.0).max(60.0))
                .frame(egui::Frame::NONE),
        );
        if std::mem::take(&mut self.find_focus_input) {
            edit.request_focus();
        }
        input.input_focused = edit.has_focus();
        if !input.input_focused {
            return;
        }
        let mods = ui.input(|i| i.modifiers);
        let clear_combo = if mods.shift {
            mods.ctrl
        } else {
            is_mac_cmd(mods)
        };
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            input.close_bar = true;
        } else if clear_combo && ui.input(|i| i.key_pressed(Key::K)) {
            self.scroll_rest = 0.0;
            terminal.clear();
        } else if ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::F3))
            || (is_mac_cmd(mods) && ui.input(|i| i.key_pressed(Key::G)))
        {
            input.step_dir = Some(if mods.shift { -1 } else { 1 });
            edit.request_focus();
        }
    }

    /// `active/total`, previous, next and close.
    fn count_and_buttons(
        &self,
        ui: &mut Ui,
        visuals: &Visuals,
        hits: &[SearchMatch],
        input: &mut FindInput,
    ) {
        let (count_txt, count_col) = if self.find_query.is_empty() {
            (String::new(), visuals.weak_text_color())
        } else if hits.is_empty() {
            ("0/0".to_owned(), visuals.error_fg_color)
        } else {
            (
                format!("{}/{}", self.find_active + 1, hits.len()),
                visuals.weak_text_color(),
            )
        };
        ui.add_sized(
            [44.0, design::ICON_BUTTON],
            egui::Label::new(
                egui::RichText::new(count_txt)
                    .size(design::SMALL)
                    .color(count_col),
            )
            .truncate(),
        );

        let has_hits = !hits.is_empty();
        if ui
            .add_enabled(
                has_hits,
                IconButton::new(icons::AHEAD, "Previous match (Shift+Enter)").size(design::SMALL),
            )
            .clicked()
        {
            input.step_dir = Some(-1);
        }
        if ui
            .add_enabled(
                has_hits,
                IconButton::new(icons::BEHIND, "Next match (Enter)").size(design::SMALL),
            )
            .clicked()
        {
            input.step_dir = Some(1);
        }
        if ui
            .add(IconButton::new(icons::CLOSE, "Close Find (Escape)").size(design::TEXT))
            .clicked()
        {
            input.close_bar = true;
        }
    }
}
