//! Notifications the window answers, and highlighting offers.

use std::path::{Path, PathBuf};

use tiny_core::notify::{Notification, Source};

use crate::shell::notify_view::{AsyncNeverChoices, NeverChoices};

use super::msg::Msg;
use super::tabs::Tab;
use super::{ADD_HIGHLIGHTING, App, HIGHLIGHT_OFFER};

impl App {
    pub(super) fn show_toasts(&mut self, ctx: &egui::Context) {
        let overlay_open = self.overlay.is_some() || self.menu.is_some();
        self.notifications.toasts(
            ctx,
            &self.theme,
            self.ui_state.right_panel_width,
            overlay_open,
        );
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
        self.choosing_context_destination()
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
