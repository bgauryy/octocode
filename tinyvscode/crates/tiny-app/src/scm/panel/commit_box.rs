//! The commit message box and the split commit button with its menu.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Key, Modifiers, Popup, Pos2, RectAlign, Response,
    Sense, Stroke, Ui, Vec2,
};

use crate::app::{Action, App};
use tiny_ui::design;
use tiny_ui::icons;
use tiny_ui::theme::mix;

/// The commit button: the action at the left, a drop-down of the other ways to commit at the
/// right, both in the accent. Returns the two halves.
fn split_button(ui: &mut Ui, label: &str, on_accent: Color32) -> (Response, Response) {
    let enabled = ui.is_enabled();
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, design::BUTTON), Sense::hover());
    let arrow_w = design::BUTTON;
    let split = rect.right() - arrow_w;
    let main_rect = egui::Rect::from_min_max(rect.min, Pos2::new(split, rect.bottom()));
    let arrow_rect = egui::Rect::from_min_max(Pos2::new(split, rect.top()), rect.max);
    let main = ui.interact(main_rect, ui.scope_id().with("commit"), Sense::click());
    let arrow = ui.interact(
        arrow_rect,
        ui.scope_id().with("commit-menu"),
        Sense::click(),
    );

    let visuals = ui.visuals().clone();
    let accent = visuals.hyperlink_color;
    let fill = |response: &Response| {
        // Disabled is neutral: a pale accent leaves a light label unreadable on light themes.
        if !enabled {
            mix(visuals.panel_fill, visuals.text_color(), 0.12)
        } else if response.is_pointer_button_down_on() {
            mix(accent, on_accent, 0.2)
        } else if response.hovered() {
            mix(accent, on_accent, 0.1)
        } else {
            accent
        }
    };
    let radius = CornerRadius::same(design::RADIUS);
    let left = CornerRadius {
        ne: 0,
        se: 0,
        ..radius
    };
    let right = CornerRadius {
        nw: 0,
        sw: 0,
        ..radius
    };
    ui.painter().rect_filled(main_rect, left, fill(&main));
    ui.painter().rect_filled(arrow_rect, right, fill(&arrow));
    // A disabled part of the window is drawn faded already, so the label starts at full
    // strength.
    let text = if enabled {
        on_accent
    } else {
        visuals.text_color()
    };
    // The divider between the halves, inset from the top and bottom.
    ui.painter().vline(
        split,
        rect.shrink(1.5 * design::UNIT).y_range(),
        Stroke::new(1.0, mix(fill(&main), text, 0.35)),
    );
    let galley = design::label_galley(ui, label, design::TEXT, text, main_rect.width());
    ui.painter()
        .galley(main_rect.center() - galley.size() / 2.0, galley, text);
    ui.painter().text(
        arrow_rect.center(),
        Align2::CENTER_CENTER,
        icons::EXPANDED,
        FontId::proportional(design::SMALL),
        text,
    );
    (main, arrow)
}

impl App {
    /// The message box and the commit button with its menu.
    pub(super) fn commit_box(&mut self, ui: &mut Ui) {
        let hint = if cfg!(target_os = "macos") {
            "Message (Cmd+Enter to commit)"
        } else {
            "Message (Ctrl+Enter to commit)"
        };
        let message = ui.add(
            egui::TextEdit::multiline(&mut self.commit_message)
                .hint_text(hint)
                .desired_rows(3)
                .desired_width(f32::INFINITY),
        );
        if message.has_focus()
            && ui.input_mut(|input| tiny_ui::input::take_key(input, Modifiers::COMMAND, Key::Enter))
        {
            self.actions.push(Action::Commit);
        }
        ui.add_space(design::UNIT / 2.0);
        let label = if self.amend {
            format!("{}  Amend Commit", icons::CHECK)
        } else {
            format!("{}  Commit", icons::CHECK)
        };
        let on_accent = self.theme.on_accent();
        let (commit, more) = ui
            .add_enabled_ui(!self.restricted, |ui| split_button(ui, &label, on_accent))
            .inner;
        let off = "Off in restricted mode: a commit runs the folder's hooks";
        let commit = commit.on_disabled_hover_text(off);
        let more = more
            .on_hover_text("More ways to commit")
            .on_disabled_hover_text(off);
        crate::shell::smoke::publish_button(ui.ctx(), "More ways to commit", more.rect);
        if commit.clicked() {
            self.actions.push(Action::Commit);
        }
        let mut amend = self.amend;
        let mut stage_all = false;
        Popup::menu(&more).align(RectAlign::BOTTOM_END).show(|ui| {
            ui.set_min_width(design::MENU_WIDTH);
            let commit_btn = design::menu_item(ui, "Commit", String::new(), true);
            crate::shell::smoke::publish_button(ui.ctx(), "Commit", commit_btn.rect);
            if commit_btn.clicked() {
                amend = false;
                self.actions.push(Action::Commit);
            }
            let stage_btn = design::menu_item(ui, "Stage All and Commit", String::new(), true);
            crate::shell::smoke::publish_button(ui.ctx(), "Stage All and Commit", stage_btn.rect);
            if stage_btn.clicked() {
                stage_all = true;
            }
            design::menu_separator(ui);
            if ui
                .add(design::menu_entry(
                    "Amend Last Commit",
                    String::new(),
                    amend,
                ))
                .clicked()
            {
                amend = !amend;
            }
        });
        if amend != self.amend {
            self.amend = amend;
            if amend {
                self.load_last_message();
            }
        }
        if stage_all {
            if self.commit_message.trim().is_empty() {
                // The ordinary commit path says what is missing.
                self.actions.push(Action::Commit);
            } else {
                self.commit_now(true);
            }
        }
    }
}
