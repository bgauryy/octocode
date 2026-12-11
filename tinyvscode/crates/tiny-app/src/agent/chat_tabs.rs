//! Every open chat, of any agent profile, as a row of tabs above the conversation, as a
//! browser shows its pages: a click shows that chat with its own agent and model, × closes
//! an idle one and + starts another on the agent picked. The row appears once a second
//! chat is open.
use eframe::egui::{self, Popup, Ui};

use crate::app::App;
use crate::shell::smoke::publish_button;
use tiny_ui::{design, icons};

/// Where an open chat lives, which says how a click brings it on screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::agent) enum Place {
    /// The profile on show: the chat on screen or one parked beside it.
    Here,
    /// The chat another profile left on screen when the person switched away.
    Main(String),
    /// A chat parked beside another profile's main chat.
    Parked(String),
}

/// One open chat in the tab row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::agent) struct ChatTab {
    /// The chat's connection generation, which names it among the open chats.
    pub(in crate::agent) generation: u64,
    pub(in crate::agent) place: Place,
    /// The conversation it shows; two places holding one conversation are one tab.
    pub(in crate::agent) session_id: Option<String>,
    /// Its agent profile's glyph and name.
    pub(in crate::agent) agent: String,
    /// Its agent profile's glyph, drawn before the title.
    pub(in crate::agent) icon: Option<&'static str>,
    pub(in crate::agent) title: String,
    /// What it is doing, in the words of the session list.
    pub(in crate::agent) status: &'static str,
    /// The chat on show.
    pub(in crate::agent) shown: bool,
    /// A reply is running or a decision waits: the tab carries a dot and cannot close.
    pub(in crate::agent) working: bool,
}

/// The tab row: the chat on show and the others in the order they were opened. An entry
/// that names the chat on show, or a conversation an earlier tab already shows, is the same
/// chat and is not repeated; the chat on show wins.
pub(in crate::agent) fn tab_order(shown: Option<ChatTab>, others: Vec<ChatTab>) -> Vec<ChatTab> {
    let mut tabs: Vec<ChatTab> = Vec::new();
    for tab in shown.into_iter().chain(others) {
        let same = |kept: &ChatTab| {
            kept.generation == tab.generation
                || (tab.session_id.is_some() && kept.session_id == tab.session_id)
        };
        if !tabs.iter().any(same) {
            tabs.push(tab);
        }
    }
    tabs.sort_by_key(|tab| tab.generation);
    tabs
}

/// The tab to show when the chat `generation` closes: the one after it, else the one before.
pub(in crate::agent) fn neighbour(tabs: &[ChatTab], generation: u64) -> Option<&ChatTab> {
    let at = tabs.iter().position(|tab| tab.generation == generation)?;
    tabs.get(at + 1)
        .or_else(|| at.checked_sub(1).and_then(|before| tabs.get(before)))
}

/// What a click in the tab row asked for.
enum Pick {
    Show(ChatTab),
    Close(u64),
    /// A new chat on this agent profile.
    New(String),
}

impl App {
    /// Draws the tab row when two or more chats are open, and applies its click.
    pub(in crate::agent) fn chat_tab_strip(&mut self, ui: &mut Ui) {
        let tabs = self.chat_tabs();
        if tabs.len() < 2 {
            return;
        }
        let agents = self.new_chat_agents();
        let mut pick = None;
        tiny_ui::scroll::horizontal()
            .id_salt("chat-tabs")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(f32::from(design::PAD));
                    // The row shares its width among the tabs, leaving room for +.
                    let room = ui.available_width() - design::ICON_BUTTON;
                    let each = room / f32::from(u16::try_from(tabs.len()).unwrap_or(u16::MAX));
                    for (index, tab) in tabs.iter().enumerate() {
                        let tooltip = format!("{} · {} · {}", tab.title, tab.agent, tab.status);
                        let face = tab.icon.map_or_else(
                            || tab.title.clone(),
                            |icon| format!("{icon} {}", tab.title),
                        );
                        let out =
                            design::fitted_tab(ui, &face, (tab.shown, tab.working), &tooltip, each);
                        publish_button(ui.ctx(), &format!("chat-tab:{index}"), out.response.rect);
                        if tab.shown {
                            out.response.scroll_to_me(None);
                        }
                        if out.close {
                            pick = Some(Pick::Close(tab.generation));
                        } else if out.response.clicked() && !tab.shown {
                            pick = Some(Pick::Show(tab.clone()));
                        }
                    }
                    let new = ui.add(design::IconButton::new(icons::NEW, "New Chat on…"));
                    publish_button(ui.ctx(), "chat-tab:new", new.rect);
                    Popup::menu(&new).show(|ui| {
                        for (name, label, enabled) in &agents {
                            let row = ui.add_enabled(*enabled, egui::Button::new(label));
                            publish_button(ui.ctx(), &format!("chat-tab:new:{name}"), row.rect);
                            if row.clicked() {
                                pick = Some(Pick::New(name.clone()));
                                ui.close();
                            }
                        }
                    });
                });
            });
        match pick {
            Some(Pick::Show(tab)) => {
                self.show_chat_tab(&tab);
            }
            Some(Pick::Close(generation)) => self.close_chat_tab(generation),
            Some(Pick::New(profile)) => self.new_agent_session(&profile),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(generation: u64, shown: bool) -> ChatTab {
        ChatTab {
            generation,
            place: Place::Here,
            session_id: Some(format!("s{generation}")),
            agent: "alpha".into(),
            icon: None,
            title: format!("chat {generation}"),
            status: "Ready",
            shown,
            working: false,
        }
    }

    #[test]
    fn tabs_keep_the_order_chats_were_opened_with_the_shown_chat_in_its_place() {
        let tabs = tab_order(Some(tab(2, true)), vec![tab(3, false), tab(1, false)]);
        let order: Vec<_> = tabs.iter().map(|tab| (tab.generation, tab.shown)).collect();
        assert_eq!(order, [(1, false), (2, true), (3, false)]);
    }

    #[test]
    fn a_parked_entry_for_the_shown_chat_is_not_a_second_tab() {
        let tabs = tab_order(Some(tab(2, true)), vec![tab(2, false), tab(1, false)]);
        assert_eq!(tabs.len(), 2);
        assert!(tabs.iter().filter(|tab| tab.shown).count() == 1);
    }

    #[test]
    fn one_conversation_held_in_two_places_is_one_tab_the_shown_one() {
        let mut other = tab(5, false);
        other.session_id = Some("s2".into());
        other.place = Place::Main("beta".into());
        let tabs = tab_order(Some(tab(2, true)), vec![other, tab(1, false)]);
        let order: Vec<_> = tabs.iter().map(|tab| (tab.generation, tab.shown)).collect();
        assert_eq!(order, [(1, false), (2, true)]);
    }

    #[test]
    fn closing_a_tab_shows_the_next_one_else_the_previous() {
        let tabs = tab_order(None, vec![tab(1, false), tab(2, false), tab(3, false)]);
        let next = |tabs: &[ChatTab], generation| neighbour(tabs, generation).map(|t| t.generation);
        assert_eq!(next(&tabs, 2), Some(3));
        assert_eq!(next(&tabs, 3), Some(2));
        assert_eq!(next(&tabs[..1], 1), None);
        assert_eq!(next(&tabs, 9), None);
    }
}
