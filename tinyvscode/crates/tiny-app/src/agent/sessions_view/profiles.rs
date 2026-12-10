//! Chat history also lists the live chats of other profiles; a click goes back to one.
use super::{Selection, SessionBrowser, Source, filters};
use crate::shell::smoke::publish_button;
use egui::Ui;

impl SessionBrowser {
    /// The section of other profiles' live chats, and the one the user chose.
    pub(super) fn other_profiles(&self, ui: &mut Ui, source: &Source<'_>) -> Option<Selection> {
        if self.archived || source.others.is_empty() {
            return None;
        }
        let query = self.query.trim().to_lowercase();
        let mut chats = source
            .others
            .iter()
            .filter(|chat| {
                filters::contains_lowercased(&chat.title, &query)
                    || filters::contains_lowercased(&chat.profile, &query)
            })
            .peekable();
        chats.peek()?;
        ui.weak("Other profiles");
        let mut selected = None;
        tiny_ui::scroll::vertical()
            .id_salt("other-profile-chats")
            .max_height(ui.available_height() * 0.3)
            .show(ui, |ui| {
                for chat in chats {
                    let label = format!("{} · {} · {}", chat.label, chat.title, chat.status);
                    let response = ui
                        .add(egui::Button::new(&label).frame(false).truncate())
                        .on_hover_text(&label);
                    publish_button(ui.ctx(), &chat.target(), response.rect);
                    if response.clicked() {
                        selected = Some(Selection::Profile(chat.profile.clone(), chat.generation));
                    }
                }
            });
        selected
    }
}
