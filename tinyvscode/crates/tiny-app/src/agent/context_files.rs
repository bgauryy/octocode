//! File references selected by the user are plain draft text, scoped to the open workspace.
use crate::app::{App, Tab};
use crate::shell::smoke::publish_button;
use egui::{Popup, RectAlign, Response};
use std::{fmt::Write, path::Path};

impl App {
    pub(super) fn chat_file_label(&self, path: &Path) -> Option<String> {
        let (root, restricted) = self.owning_root(path)?;
        if restricted || self.workspace_spec.is_empty() {
            return None;
        }
        let rel = path.strip_prefix(root).ok()?.to_str()?;
        if self.extra_roots.is_empty() {
            Some(rel.to_owned())
        } else {
            let (_, name, _) = self
                .all_workspace_roots()
                .into_iter()
                .find(|(path, _, _)| path == root)?;
            Some(format!("{name}/{rel}"))
        }
    }

    pub(super) fn suggested_chat_file(&self) -> Option<String> {
        std::iter::once(self.active_tab)
            .chain(self.ui_state.tab_mru.iter().rev().copied())
            .filter_map(|index| self.tabs.get(index)?.path())
            .find_map(|path| self.chat_file_label(path))
    }

    pub(super) fn open_file_reference_menu(&mut self, anchor: &Response, input: egui::Id) {
        let mut selected = None;
        Popup::context_menu(anchor)
            .align(RectAlign::TOP_START)
            .show(|ui| {
                ui.set_max_width(340.0);
                ui.weak("Reference an open file");
                tiny_ui::scroll::vertical()
                    .max_height(210.0)
                    .show(ui, |ui| {
                        let mut any = false;
                        for label in self
                            .tabs
                            .iter()
                            .filter_map(Tab::path)
                            .filter_map(|p| self.chat_file_label(p))
                        {
                            any = true;
                            let response = ui
                                .add(egui::Button::new(&label).frame(false).truncate())
                                .on_hover_text(&label);
                            publish_button(
                                ui.ctx(),
                                &format!("Reference file: {label}"),
                                response.rect,
                            );
                            if response.clicked() {
                                selected = Some(label);
                                ui.close();
                            }
                        }
                        if !any {
                            ui.label("Open a workspace file to reference it here.");
                        }
                    });
            });
        if let Some(label) = selected {
            let draft = &mut self.agent.acp.draft;
            if !draft.is_empty() && !draft.ends_with(char::is_whitespace) {
                draft.push(' ');
            }
            let _ = write!(draft, "{label:?} ");
            let mut edit =
                egui::text_edit::TextEditState::load(&anchor.ctx, input).unwrap_or_default();
            edit.cursor
                .set_char_range(Some(egui::text::CCursorRange::one(
                    egui::text::CCursor::new(draft.chars().count()),
                )));
            edit.store(&anchor.ctx, input);
            self.agent.acp.focus_input = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_file_reference_stays_relative_and_inside_the_trusted_workspace() {
        let home = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut app = App::for_test(home.path().into(), root.path().into(), true);
        let local = app.root.join("design notes.md");
        assert_eq!(
            app.chat_file_label(&local).as_deref(),
            Some("design notes.md")
        );
        assert!(
            app.chat_file_label(&home.path().join("private.md"))
                .is_none()
        );
        app.restricted = true;
        assert!(app.chat_file_label(&local).is_none());
    }
}
