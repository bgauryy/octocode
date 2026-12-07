//! The editor area: the tab strip over the active tab's content (a diff, an editor, a viewer,
//! a web tab, a commit or output), or the ways in when nothing is open.

use std::path::Path;

use eframe::egui::{self, CornerRadius, Frame, Margin, RichText, ScrollArea, Sense, Ui, Vec2};

use super::note;
use crate::app::{Action, App, Tab};
use crate::look::design::{self, IconButton};
use crate::look::icons;
use crate::scm::diff;

/// Output longer than this draws only the lines on show.
const VIRTUALIZE_OVER: usize = 16 * 1024;

/// The text of an output tab, selectable. Long output draws only the rows on show, each cut
/// to 4096 bytes.
fn output_content(ui: &mut Ui, text: &str, active: usize) {
    ui.add_space(design::UNIT);
    let area = ScrollArea::both()
        .id_salt(("output", active))
        .auto_shrink(false);
    if text.len() <= VIRTUALIZE_OVER {
        area.show(ui, |ui| {
            ui.add(
                egui::Label::new(RichText::new(text).monospace())
                    .selectable(true)
                    .extend(),
            );
        });
    } else {
        let lines: Vec<&str> = text.lines().collect();
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let row_h = ui.fonts_mut(|fonts| fonts.row_height(&font)) + 2.0;
        let previous = ui.spacing().item_spacing.y;
        ui.spacing_mut().item_spacing.y = 0.0;
        area.show_rows(ui, row_h, lines.len(), |ui, range| {
            for &line in &lines[range] {
                let shown = if line.len() > 4096 {
                    &line[..line.floor_char_boundary(4096)]
                } else {
                    line
                };
                ui.add_sized(
                    [ui.available_width(), row_h],
                    egui::Label::new(RichText::new(shown).monospace())
                        .selectable(true)
                        .extend(),
                );
            }
        });
        ui.spacing_mut().item_spacing.y = previous;
    }
}

impl App {
    pub(super) fn central(&mut self, ui: &mut Ui) {
        if self.tabs.is_empty() {
            if self.workspace_spec.is_empty() {
                return self.welcome_screen(ui);
            }
            return self.empty_state(ui);
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        self.tab_strip(ui);
        let content = Margin {
            left: design::PAD,
            right: design::PAD,
            top: 0,
            bottom: 0,
        };
        Frame::NONE
            .inner_margin(content)
            .show(ui, |ui| self.tab_content(ui));
    }

    /// A row above a tab's content: a file's folder dimmed, then its name.
    fn breadcrumb(&self, ui: &mut Ui, path: &Path) -> egui::Rect {
        let size = Vec2::new(ui.available_width(), design::ROW + design::UNIT);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let folder = path
            .parent()
            .map(|parent| parent.display().to_string())
            .filter(|folder| !folder.is_empty())
            .map(|folder| format!("{folder}{}", std::path::MAIN_SEPARATOR))
            .unwrap_or_default();
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut job = design::row_text(ui, &[(&folder, self.theme.weak_text)]);
        job.append(
            &name,
            0.0,
            egui::TextFormat::simple(egui::TextStyle::Body.resolve(ui.style()), self.theme.text),
        );
        let galley = design::one_line(ui, job, rect.width() - 3.0 * design::ICON_BUTTON);
        design::paint_left(ui, rect, rect.left(), galley);
        rect
    }

    /// The diff of the selected change, under its breadcrumb and a button that opens the
    /// file; a conflict says how to resolve it.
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
                "Merge conflict: open the file, resolve the conflict markers, then \
                 stage it.",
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

    fn tab_content(&mut self, ui: &mut Ui) {
        let active = self.active_tab;
        match self.tabs.get_mut(active) {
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
                    &format!(
                        "{}  Read-only: too large to edit here, or not UTF-8 text",
                        icons::INFO
                    ),
                    design::SMALL,
                    self.theme.weak_text,
                    rect.width(),
                );
                design::paint_left(ui, rect, rect.left(), galley);
                response.on_hover_text(viewer.path.display().to_string());
                viewer.show(ui, self.theme.text, self.theme.weak_text);
            }
            Some(Tab::Editor(editor)) => {
                if let Some(choice) = crate::editor::view::show(ui, editor) {
                    self.actions
                        .push(Action::OnDisk(editor.path.clone(), choice));
                }
            }
            Some(Tab::Commit(view)) => {
                ui.add_space(design::UNIT);
                if let crate::scm::commit::Asked::CopyHash = view.show(ui, &self.theme) {
                    self.actions.push(Action::CopyText(view.hash.clone()));
                }
            }
            Some(Tab::Output { text, .. }) => output_content(ui, text, active),
            Some(Tab::Welcome) => self.welcome_screen(ui),
            None => {}
        }
    }

    /// What the editor area shows with nothing open: the ways in, each with its shortcut.
    #[expect(
        clippy::cast_precision_loss,
        reason = "a handful of welcome commands, far inside the integers f32 holds exactly"
    )]
    fn empty_state(&mut self, ui: &mut Ui) {
        let entries: Vec<_> = crate::shell::commands::COMMANDS
            .iter()
            .filter(|command| command.welcome)
            .collect();
        let height = entries.len() as f32 * design::ROW + design::HERO + 10.0 * design::UNIT;
        ui.add_space(((ui.available_height() - height) / 2.0).max(0.0));
        let folder = self.workspace_spec.display_name();
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.label(
                RichText::new("tinyeditor")
                    .size(design::HERO)
                    .color(self.theme.weak_text),
            );
            ui.add_space(design::UNIT);
            note(ui, &folder);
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
                        .color(self.theme.accent),
                )
                .frame(false);
                if ui.add(btn).clicked() {
                    self.actions
                        .push(Action::Open(crate::shell::overlay::OverlayKind::Recent));
                }
            }
            ui.add_space(5.0 * design::UNIT);
            for command in entries {
                let size = Vec2::new(design::WELCOME_WIDTH, design::ROW);
                let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                if response.hovered() {
                    ui.painter().rect_filled(
                        rect,
                        CornerRadius::same(design::RADIUS),
                        design::hover_fill(ui),
                    );
                }
                let pad = 2.0 * design::UNIT;
                let keys = command
                    .keys
                    .map(crate::shell::commands::Keys::label)
                    .unwrap_or_default();
                let keys = design::label_galley(
                    ui,
                    &keys,
                    design::TEXT,
                    self.theme.weak_text,
                    rect.width() / 2.0,
                );
                let title = design::label_galley(
                    ui,
                    command.title,
                    design::TEXT,
                    self.theme.accent,
                    rect.width() - keys.size().x - 3.0 * pad,
                );
                design::paint_left(ui, rect, rect.left() + pad, title);
                design::paint_left(ui, rect, rect.right() - pad - keys.size().x, keys);
                if response.clicked() {
                    self.actions.push((command.action)());
                }
            }
        });
    }
}
