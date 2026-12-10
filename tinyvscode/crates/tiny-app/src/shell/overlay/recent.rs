//! `OverlayKind::Recent`: instant fuzzy project & workspace switcher (`File: Open Recent…`).

#[path = "recent_rows.rs"]
mod recent_rows;

use eframe::egui::{self, Align2, Context, Key, Margin};
use recent_rows::{
    RecentRow, RowAction, apply_row_action, build_recent_rows, draw_recent_row,
    row_to_default_action,
};

use super::{Overlay, OverlayKind, VISIBLE_ROWS, dim_behind, pressed_outside};
use crate::app::App;
use crate::editor::files::best_matches;
use tiny_ui::design;

impl Overlay {
    pub(super) fn show_recent(&mut self, ctx: &Context, app: &mut App) -> bool {
        if let Some(rest) = self.query.strip_prefix('>') {
            let trimmed = rest.trim_start().to_owned();
            app.replace_overlay(Self::with_query(OverlayKind::Commands, trimmed));
            return true;
        }
        let filtered = filter_recent_rows(&build_recent_rows(app), self.query.trim());
        let len = filtered.len();
        self.cursor = self.cursor.min(len.saturating_sub(1));
        let mut cursor = self.cursor;
        let mut open = true;
        let mut picked: Option<(usize, bool)> = None;

        ctx.input_mut(|input| {
            if tiny_ui::input::take_key(input, egui::Modifiers::NONE, Key::Escape) {
                open = false;
            }
            if tiny_ui::input::take_key(input, egui::Modifiers::NONE, Key::ArrowDown) && len > 0 {
                cursor = (cursor + 1) % len;
                self.follow = true;
            }
            if tiny_ui::input::take_key(input, egui::Modifiers::NONE, Key::ArrowUp) && len > 0 {
                cursor = (cursor + len - 1) % len;
                self.follow = true;
            }
            if tiny_ui::input::take_key(input, egui::Modifiers::COMMAND, Key::Enter) {
                picked = (cursor < len).then_some((cursor, true));
            } else if tiny_ui::input::take_key(input, egui::Modifiers::NONE, Key::Enter) {
                picked = (cursor < len).then_some((cursor, false));
            }
        });

        let follow = std::mem::take(&mut self.follow);
        dim_behind(ctx, app);
        let colors = (app.theme.text, app.theme.weak_text, app.theme.accent);
        let mut clicked_action: Option<RowAction> = None;

        let frame = design::overlay_frame(&ctx.global_style());
        let win = egui::Window::new("overlay-recent")
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .frame(frame)
            .anchor(Align2::CENTER_TOP, [0.0, design::OVERLAY_TOP])
            .show(ctx, |ui| {
                ui.set_width(super::overlay_width(ui.ctx()));
                ui.spacing_mut().item_spacing.y = design::UNIT;
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text(
                            "Switch project or workspace (Enter: here · Cmd/Ctrl+Enter: new window · > commands)",
                        )
                        .margin(Margin::symmetric(design::PAD, design::PAD / 2))
                        .desired_width(f32::INFINITY),
                );
                if std::mem::take(&mut self.fresh) {
                    edit.request_focus();
                }
                if edit.changed() {
                    cursor = 0;
                }
                if filtered.is_empty() {
                    ui.add_space(design::UNIT);
                    ui.label(
                        egui::RichText::new("No matching folders or workspaces")
                            .size(design::SMALL)
                            .color(colors.1),
                    );
                    return;
                }
                design::tight(ui, |ui| {
                    tiny_ui::scroll::vertical()
                        .max_height(design::OVERLAY_ROWS * design::ROW)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for (idx, row) in filtered.iter().enumerate() {
                                if let Some(act) =
                                    draw_recent_row(ui, row, idx == cursor, follow, colors)
                                {
                                    clicked_action = Some(act);
                                }
                            }
                        });
                });
            });

        self.cursor = cursor;
        if pressed_outside(ctx, win.map(|w| w.response.rect)) {
            open = false;
        }
        if clicked_action.is_none()
            && let Some((at, new_win)) = picked
            && let Some(row) = filtered.get(at)
        {
            clicked_action = Some(row_to_default_action(row, new_win));
        }
        if let Some(act) = clicked_action {
            return apply_row_action(app, act);
        }
        open
    }
}

fn filter_recent_rows(all_rows: &[RecentRow], wanted: &str) -> Vec<RecentRow> {
    let match_strings: Vec<String> = all_rows.iter().map(RecentRow::match_text).collect();
    best_matches(
        wanted,
        match_strings.iter().map(String::as_str),
        VISIBLE_ROWS,
    )
    .into_iter()
    .filter_map(|m| {
        let pos = match_strings.iter().position(|s| s == m)?;
        all_rows.get(pos).cloned()
    })
    .collect()
}
