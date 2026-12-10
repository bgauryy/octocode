//! Notifications the window answers, and highlighting offers.

use std::path::{Path, PathBuf};

use tiny_core::notify::{Notification, Source};

use crate::shell::notify_view::{AsyncNeverChoices, NeverChoices};

use super::msg::Msg;
use super::tabs::Tab;
use super::{ADD_HIGHLIGHTING, App, HIGHLIGHT_OFFER};

impl App {
    pub(super) fn show_toasts(&mut self, ctx: &egui::Context) {
        let overlay_open = self.overlay.is_some()
            || self.menu.is_some()
            || matches!(self.tabs.get(self.focused_tab_index()), Some(Tab::Chat));
        self.notifications.toasts(ctx, &self.theme, overlay_open);
    }

    /// Shows a notification a plugin or worker sent, honoring "Don't ask again".
    pub(super) fn post_notification(&mut self, notification: Notification) {
        let never = NeverChoices(self.store.as_deref());
        self.notifications.center.post(notification, &never);
    }

    /// Offers to add highlighting for a file no language colors when `grammars.toml` has a
    /// grammar for it: once per key in a window, never again after "Don't ask again".
    pub(super) fn offer_highlighting(&mut self, path: &Path) {
        if self.languages.lookup(path).is_some() {
            return;
        }
        let Some((grammar, key)) = crate::editor::highlight::grammar_for(path) else {
            return;
        };
        if !self.highlight_offered.insert(key.to_owned()) {
            return;
        }
        let plugins = self.plugins_dir();
        let offer = Notification::new(
            format!("{HIGHLIGHT_OFFER}{key}"),
            format!("Add {} highlighting?", grammar.title),
            tiny_core::notify::Level::Info,
            Source::App,
        )
        .body(format!(
            "Writes the plugin {} in {}; edit or delete it there.",
            grammar.plugin_name(),
            plugins.display()
        ))
        .button(ADD_HIGHLIGHTING, "Add highlighting", true)
        .never(format!("hl.never.{key}"));
        let never = NeverChoices(self.store.as_deref());
        self.notifications.center.post(offer, &never);
    }

    /// The highlighting offer with this notification key was accepted: writes its plugin on
    /// a background thread, then the plugins load again.
    pub(super) fn add_highlighting(&mut self, key: &str) {
        let Some(grammar) = key.strip_prefix(HIGHLIGHT_OFFER).and_then(|key| {
            crate::editor::highlight::grammars()
                .iter()
                .find(|grammar| grammar.language.extensions.iter().any(|known| known == key))
        }) else {
            return;
        };
        let plugins = self.plugins_dir();
        self.spawn(move || Msg::HighlightAdded {
            title: grammar.title.clone(),
            result: grammar.write_plugin(&plugins),
        });
    }

    /// Routes the notification buttons clicked this frame to whoever posted them.
    pub(super) fn answer_notifications(&mut self) {
        let answers = self
            .notifications
            .apply(&mut AsyncNeverChoices(self.store.clone()));
        for answer in answers {
            if answer.source == Source::Lsp
                && self.answer_server_action(&answer.key, answer.button.as_deref())
            {
                continue;
            }
            match (answer.source, answer.button) {
                (Source::Agent(_), button) => self.agent.answered(&answer.key, button),
                (Source::Lsp, Some(button)) => {
                    for effect in self.lsp_offers.clicked(&answer.key, &button) {
                        self.apply_lsp(effect);
                    }
                }
                (Source::Plugin(name), Some(button))
                    if button != tiny_core::notify::NEVER_BUTTON =>
                {
                    self.plugin_clicked(&name, &answer.key, &button);
                }
                (Source::App, Some(button)) if button == ADD_HIGHLIGHTING => {
                    self.add_highlighting(&answer.key);
                }
                // Closing an offer is "not now"; app notices have no other buttons.
                (Source::Lsp | Source::App | Source::Plugin(_), _) => {}
            }
        }
    }

    pub(crate) fn question_open(&self) -> bool {
        self.ui_state.exit_question
            || self.ui_state.exit_checkpoint.is_some()
            || self.ui_state.workspace_close.is_some()
            || self.choosing_context_destination()
            || self.confirm_delete.is_some()
            || self.confirm_patch.is_some()
            || self.confirm_discard.is_some()
            || self.unsaved.is_some()
            || self.ask_stage_all
            || self.ask_terminal.is_some()
            || self.confirm_close_terminal.is_some()
            || self.pending_plugin_install.is_some()
            || self.confirm_revert.is_some()
    }

    pub(super) fn on_recolored(&mut self, path: &Path, recolored: crate::editor::files::Recolored) {
        for tab in &mut self.tabs {
            if let Tab::Viewer(viewer) = tab
                && viewer.path == path
            {
                viewer.recolor(recolored);
                break;
            }
        }
    }

    pub(super) fn on_highlight_added(&mut self, title: &str, result: std::io::Result<PathBuf>) {
        match result {
            Ok(dir) => {
                self.notify(
                    format!("{title} highlighting added: {}", dir.display()),
                    false,
                );
                self.load_plugins();
            }
            Err(err) => self.notify(format!("Could not add {title} highlighting: {err}"), true),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chat_editor_defers_toasts_without_losing_notifications() {
        let base =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/chat-toast-tests");
        std::fs::create_dir_all(&base).unwrap();
        let fixture = tempfile::TempDir::new_in(base).unwrap();
        let mut app = App::for_test(fixture.path().join("home"), fixture.path().to_owned(), true);
        app.tabs = vec![Tab::Chat];
        app.active_tab = 0;
        app.notify("Build finished", false);
        let count = app.notifications.center.visible().count();
        let ctx = app.ctx.clone();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| app.show_toasts(ui.ctx()));
        output.textures_delta.clear();
        assert!(!app.notifications.covers_rect(None));
        assert_eq!(app.notifications.center.visible().count(), count);
        assert!(count > 0);
    }
}
