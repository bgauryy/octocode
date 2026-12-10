//! The editor area: tab strip, 2-pane side-by-side split (`Cmd/Ctrl+Alt+\`), and virtualized output / welcome views.

use eframe::egui::{
    self, CornerRadius, Frame, Margin, RichText, Sense, Stroke, Ui, UiBuilder, Vec2,
};

use super::note;
use super::output::output_content;
use crate::app::{Action, App, Tab};
use crate::scm::diff;
use crate::shell::overlay::OverlayKind;
use tiny_ui::design::{self, IconButton};
use tiny_ui::icons;

/// A row of the empty editor's command list: a list row with room for its keycaps.
const WELCOME_ROW: f32 = design::ROW + design::UNIT;
/// The space between the empty editor's name and the app's mark under it, and the least
/// kept clear above and below the whole block before the mark shrinks.
const MARK_GAP: f32 = 4.0 * design::UNIT;

impl App {
    pub(super) fn central(&mut self, ui: &mut Ui) {
        let full_rect = ui.available_rect_before_wrap();
        if self.tabs.is_empty() {
            if self.workspace_spec.is_empty() {
                self.welcome_screen(ui);
            } else {
                self.empty_state(ui);
            }
            self.central_drop_zones(ui, full_rect);
            return;
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        self.tab_strip(ui);
        let body_rect = ui.available_rect_before_wrap();
        let content = Margin {
            left: design::PAD,
            right: design::PAD,
            top: 0,
            bottom: 0,
        };
        Frame::NONE
            .inner_margin(content)
            .show(ui, |ui| self.editor_panes(ui));
        self.central_drop_zones(ui, body_rect);
    }

    fn editor_panes(&mut self, ui: &mut Ui) {
        let primary = self.active_tab;
        let secondary = self
            .ui_state
            .split_tab
            .filter(|&idx| idx < self.tabs.len() && idx != primary);
        let Some(sec_idx) = secondary else {
            self.ui_state.split_tab = None;
            self.ui_state.focused_pane = 0;
            self.show_tab_at(ui, primary);
            return;
        };
        let avail = ui.available_rect_before_wrap();
        let divider_w = design::SPLIT_DIVIDER;
        let pane_width = (avail.width() - divider_w).max(0.0);
        let min = design::SPLIT_MIN_PANE.min(pane_width * 0.5);
        let left_w = (pane_width * self.ui_state.split_ratio).clamp(min, pane_width - min);
        let left_rect = egui::Rect::from_min_size(avail.min, Vec2::new(left_w, avail.height()));
        let div_rect = egui::Rect::from_min_size(
            egui::pos2(left_rect.max.x, avail.min.y),
            Vec2::new(divider_w, avail.height()),
        );
        let right_rect =
            egui::Rect::from_min_max(egui::pos2(div_rect.max.x, avail.min.y), avail.max);
        let _ = ui.allocate_rect(avail, Sense::hover());

        ui.scope_builder(UiBuilder::new().max_rect(left_rect), |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(left_rect));
            if ui.input(|i| i.pointer.any_pressed()) && ui.rect_contains_pointer(left_rect) {
                self.ui_state.focused_pane = 0;
            }
            self.show_tab_at(ui, primary);
        });
        let div_resp = ui.interact(
            div_rect,
            egui::Id::unique("editor-split-div"),
            Sense::click_and_drag(),
        );
        let active = div_resp.hovered() || div_resp.dragged() || div_resp.has_focus();
        if div_resp.hovered() || div_resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        let mut ratio = self.ui_state.split_ratio;
        if div_resp.dragged() && pane_width > 2.0 * min {
            ratio += div_resp.drag_delta().x / pane_width;
        }
        // With the keyboard on the divider, Left and Right move it.
        if div_resp.has_focus() {
            let (left, right) = ui.input_mut(|i| {
                (
                    tiny_ui::input::take_key(i, egui::Modifiers::NONE, egui::Key::ArrowLeft),
                    tiny_ui::input::take_key(i, egui::Modifiers::NONE, egui::Key::ArrowRight),
                )
            });
            ratio += 0.05 * (f32::from(u8::from(right)) - f32::from(u8::from(left)));
        }
        self.ui_state.split_ratio = ratio.clamp(0.2, 0.8);
        let (width, color) = if active {
            (2.0, ui.visuals().selection.stroke.color)
        } else {
            (1.0, design::line_color(ui))
        };
        ui.painter().vline(
            div_rect.center().x,
            div_rect.y_range(),
            Stroke::new(width, color),
        );
        ui.scope_builder(UiBuilder::new().max_rect(right_rect), |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(right_rect));
            if ui.input(|i| i.pointer.any_pressed()) && ui.rect_contains_pointer(right_rect) {
                self.ui_state.focused_pane = 1;
            }
            self.show_tab_at(ui, sec_idx);
        });
    }

    fn diff_content(&mut self, ui: &mut Ui) {
        let (Some(_), Some(selected)) = (&self.diff, &self.selected) else {
            ui.add_space(6.0 * design::UNIT);
            ui.vertical_centered(|ui| note(ui, "Loading diff…"));
            return;
        };
        let path = selected.change.path.clone();
        let conflicted = selected.change.conflicted;
        let kind = selected.kind;
        let rect = self.breadcrumb(ui, &path);
        let open = egui::Rect::from_min_max(
            egui::pos2(rect.right() - design::ICON_BUTTON, rect.top()),
            rect.max,
        );
        if ui
            .put(open, IconButton::new(icons::OPEN, "Open file"))
            .clicked()
        {
            self.actions.push(Action::OpenFile(path));
        }
        if conflicted {
            ui.add_space(design::UNIT);
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Merge conflict: open the file, resolve the conflict markers, then stage it.",
            );
            ui.add_space(design::UNIT);
        }
        if let Some(state) = &mut self.diff {
            let path = self
                .selected
                .as_ref()
                .map(|selected| selected.change.path.clone())
                .unwrap_or_default();
            let actions = diff::show(ui, state, &path, kind, &mut self.split, &self.theme);
            for action in actions {
                self.actions.push(Action::Patch(action));
            }
        }
    }

    fn show_tab_at(&mut self, ui: &mut Ui, index: usize) {
        if matches!(self.tabs.get(index), Some(Tab::Editor(_) | Tab::Viewer(_))) {
            self.editor_header(ui, index);
        }
        match self.tabs.get_mut(index) {
            Some(Tab::Diff) => self.diff_content(ui),
            Some(Tab::Web(web)) => {
                ui.add_space(design::UNIT);
                let (asked, rect) = web.show(ui);
                self.web_rect = Some(rect);
                match asked {
                    crate::shell::web::Asked::Nothing => {}
                    crate::shell::web::Asked::OpenAsText(path) => {
                        self.actions.push(Action::OpenAsText(path));
                    }
                    crate::shell::web::Asked::Problem(problem) => self.notify(problem, true),
                }
            }
            Some(Tab::Viewer(viewer)) => {
                let size = Vec2::new(ui.available_width(), design::ROW + design::UNIT);
                let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
                let galley = design::label_galley(
                    ui,
                    &format!("{}  {}", icons::INFO, viewer.note),
                    design::SMALL,
                    self.theme.weak_text,
                    rect.width(),
                );
                design::paint_left(ui, rect, rect.left(), galley);
                response.on_hover_text(viewer.path.display().to_string());
                viewer.show(ui, self.theme.text, self.theme.weak_text);
            }
            Some(Tab::Editor(editor)) => {
                editor
                    .view
                    .debug_marks
                    .sync(&self.ui_state.debugger, &editor.path);
                if let Some(choice) = crate::editor::view::show(ui, editor) {
                    let p = editor.path.clone();
                    self.actions.push(Action::OnDisk(p, choice));
                }
                if let Some(line) = editor.view.debug_marks.toggle.take() {
                    self.actions
                        .push(Action::DebugBreakpointAt(editor.path.clone(), line));
                }
            }
            Some(Tab::Commit(view)) => {
                ui.add_space(design::UNIT);
                if let crate::scm::commit::Asked::CopyHash = view.show(ui, &self.theme) {
                    let h = view.hash.clone();
                    self.actions.push(Action::CopyText(h));
                }
            }
            Some(Tab::MultiReview(review)) => {
                use crate::scm::diff::multi_buffer::MultiReviewAction;
                let act = review.show(ui);
                match act {
                    Some(MultiReviewAction::RejectHunk {
                        file_idx,
                        updated_text,
                        ..
                    }) => {
                        if let Some(f) = review.files.get_mut(file_idx) {
                            let rel = std::path::Path::new(&f.rel_path);
                            if crate::editor::fileops::write_file(
                                &f.root,
                                rel,
                                updated_text.as_bytes(),
                            )
                            .is_ok()
                            {
                                f.after_text = updated_text;
                                self.files_changed();
                            }
                        }
                    }
                    Some(MultiReviewAction::StageFile { file_idx }) => {
                        if let Some(f) = review.files.get(file_idx)
                            && let Ok(repo) = tiny_core::git::Repo::discover_as(&f.root, true)
                        {
                            let _ = repo.stage(&[std::path::PathBuf::from(&f.rel_path)]);
                            self.files_changed();
                        }
                    }
                    Some(MultiReviewAction::OpenFile { full_path, line }) => {
                        self.open_file_at(&full_path, Some(line), true);
                    }
                    Some(MultiReviewAction::AcceptHunk { .. }) | None => {}
                }
            }
            Some(Tab::Output { text, .. }) => output_content(ui, text, index),
            Some(Tab::Chat) => self.chat_editor(ui),
            Some(Tab::Settings(_)) => self.settings_pane(ui, index),
            Some(Tab::Welcome) => self.welcome_screen(ui),
            None => {}
        }
    }

    /// The row above an editor: its breadcrumbs and, for a file that has a live preview
    /// (Markdown, HTML, SVG), a Preview button at the right.
    fn editor_header(&mut self, ui: &mut Ui, index: usize) {
        let previewed = match self.tabs.get(index) {
            Some(Tab::Editor(editor))
                if crate::shell::web::EMBEDDED && App::has_live_preview(&editor.path) =>
            {
                editor.path.clone()
            }
            _ => return self.editor_breadcrumb(ui, index),
        };
        // One shortcut previews all three kinds; it is listed under the Markdown command.
        let tip = crate::shell::commands::Keymap::hint(
            ui.ctx(),
            "Open Preview to the Side",
            "Markdown: Open Preview",
        );
        let row = Vec2::new(ui.available_width(), design::ROW);
        let right_to_left = egui::Layout::right_to_left(egui::Align::Center);
        ui.allocate_ui_with_layout(row, right_to_left, |ui| {
            ui.add_space(f32::from(design::PAD));
            let preview = IconButton::new("Preview", &tip).size(design::SMALL);
            if ui.add(preview).clicked() {
                self.actions.push(Action::PreviewFile(previewed));
            }
            let left_to_right = egui::Layout::left_to_right(egui::Align::Center);
            ui.with_layout(left_to_right, |ui| self.editor_breadcrumb(ui, index));
        });
    }

    fn empty_state(&mut self, ui: &mut Ui) {
        let entries: Vec<_> = crate::shell::commands::COMMANDS
            .iter()
            .filter(|command| command.welcome)
            .collect();
        let text = design::points(entries.len()) * WELCOME_ROW + design::HERO + 10.0 * design::UNIT;
        tiny_ui::scroll::vertical()
            .id_salt("empty-workbench")
            .auto_shrink(false)
            .show(ui, |ui| {
                // The mark takes the room the name and the commands leave, and goes when
                // that is too little to read it.
                let room = ui.available_height() - text - 2.0 * MARK_GAP;
                let mark = if room < design::LOGO / 2.0 {
                    0.0
                } else {
                    room.min(design::LOGO)
                };
                let height = text + if mark > 0.0 { mark + MARK_GAP } else { 0.0 };
                ui.add_space(((ui.available_height() - height) / 2.0).max(0.0));
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(
                        RichText::new("tinyeditor")
                            .size(design::HERO)
                            .strong()
                            .color(self.theme.text),
                    );
                    ui.add_space(design::UNIT);
                    note(ui, "By Octocode");
                    let parked_len = self.parked_count();
                    if parked_len > 0 {
                        ui.add_space(design::UNIT);
                        let warm_label = format!(
                            "{} {parked_len} active in background — Switch",
                            icons::ACTIVE_DOT,
                        );
                        let btn = egui::Button::new(
                            RichText::new(warm_label)
                                .size(design::SMALL)
                                .color(self.theme.link),
                        )
                        .frame(false);
                        if ui.add(btn).clicked() {
                            self.actions.push(Action::Open(OverlayKind::Recent));
                        }
                    }
                    if mark > 0.0 {
                        ui.add_space(MARK_GAP);
                        let (rect, _) = ui.allocate_exact_size(Vec2::splat(mark), Sense::hover());
                        let (ink, paper) = (self.theme.watermark(), self.theme.background);
                        design::logo::mark(ui.painter(), rect, ink, paper);
                    }
                    ui.add_space(5.0 * design::UNIT);
                    for command in entries {
                        self.empty_state_command(ui, command);
                    }
                });
            });
    }

    /// A command of the empty editor: its name, its keys, and a click that runs it.
    fn empty_state_command(&mut self, ui: &mut Ui, command: &crate::shell::commands::Command) {
        let width =
            (ui.available_width() - 2.0 * f32::from(design::PAD)).clamp(0.0, design::WELCOME_WIDTH);
        let size = Vec2::new(width, WELCOME_ROW);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        if response.hovered() {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(design::RADIUS),
                design::hover_fill(ui),
            );
        }
        let pad = 2.0 * design::UNIT;
        let keys = crate::shell::commands::Keymap::label_in(ui.ctx(), command);
        let keys_left =
            design::keycaps(ui, rect.right() - pad, rect.center().y, width * 0.4, &keys);
        // A quiet list of commands in the text color; the one under the pointer turns to
        // the link color, so it reads as the thing a click runs.
        let ink = if response.hovered() {
            self.theme.link
        } else {
            self.theme.text
        };
        let title = design::label_galley(
            ui,
            command.title,
            design::TEXT,
            ink,
            keys_left - rect.left() - 2.0 * pad,
        );
        design::paint_left(ui, rect, rect.left() + pad, title);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, command.title));
        design::focus_ring(ui, &response);
        if response
            .on_hover_text(format!("{} ({keys})", command.title))
            .clicked()
        {
            self.actions.push((command.action)());
        }
    }
}
