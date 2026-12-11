//! The history list: its heading, search, rows, and what a row offers (open, archive,
//! rename, export).
use super::{Selection, SessionBrowser, Source, filters, row};
use crate::shell::smoke::publish_button;
use egui::{Align, Layout, Role, Ui, WidgetInfo};
use tiny_ui::design::{self, IconButton};
use tiny_ui::icons;

impl SessionBrowser {
    fn heading(&mut self, ui: &mut Ui, source: &Source<'_>, narrow: bool) -> Option<Selection> {
        let mut selection = None;
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), design::ROW),
            Layout::right_to_left(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = design::UNIT;
                let close = ui.add(IconButton::new(icons::CLOSE, "Close sessions"));
                publish_button(ui.ctx(), "Close sessions", close.rect);
                if close.clicked() {
                    self.open = Some(false);
                }
                let refresh = ui.add_enabled(
                    source.caps.can_list_sessions,
                    IconButton::new(icons::RELOAD, "Refresh sessions"),
                );
                if refresh.clicked() {
                    self.archive_flags.clear();
                    self.archive_rev = self.archive_rev.wrapping_add(1);
                    selection = Some(Selection::Refresh);
                }
                if source.current.is_some() {
                    let more = ui.add(IconButton::new(icons::MORE, "Session actions"));
                    publish_button(ui.ctx(), "Export chat", more.rect);
                    egui::Popup::menu(&more).show(|ui| {
                        use super::export::Format;
                        if source.caps.can_compact_session {
                            let fork = ui.add_enabled(
                                source.connected && source.idle,
                                egui::Button::new("Fork current session"),
                            );
                            publish_button(ui.ctx(), "Fork Session", fork.rect);
                            if fork.clicked() {
                                selection = Some(Selection::Fork);
                                ui.close();
                            }
                        }
                        for (label, format) in [
                            ("Export as Markdown…", Format::Markdown),
                            ("Export as JSON…", Format::Json),
                        ] {
                            if ui.button(label).clicked() {
                                selection = Some(Selection::Export(format));
                                ui.close();
                            }
                        }
                    });
                }
                let can_create = source.connected && (source.idle || source.parallel);
                let create = ui.add_enabled(can_create, IconButton::new(icons::NEW, "New Session"));
                create.widget_info(|| WidgetInfo::labeled(Role::Button, can_create, "New Session"));
                publish_button(ui.ctx(), "New Session", create.rect);
                if create.clicked() {
                    selection = Some(Selection::New);
                }
                if narrow && matches!(selection, Some(Selection::New | Selection::Fork)) {
                    self.open = Some(false);
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.strong("Chat history");
                });
            },
        );
        selection
    }

    pub(super) fn draw(
        &mut self,
        ui: &mut Ui,
        source: &Source<'_>,
        narrow: bool,
    ) -> anyhow::Result<Option<Selection>> {
        ui.spacing_mut().item_spacing.y = design::UNIT;
        ui.spacing_mut().interact_size.y = design::ROW;
        let mut selection = self.heading(ui, source, narrow);
        self.filters(ui);
        self.cache.sync(
            self.slot,
            self.archived,
            &self.query,
            source,
            &mut self.archive_flags,
            self.archive_rev,
        )?;
        if let Some(chat) = self.unlisted_chats(ui, source) {
            selection = Some(Selection::Restore(chat));
        }
        selection = self.other_profiles(ui, source).or(selection);
        self.body_hits(ui);
        if let Some(open) = self.other_hits(ui, source) {
            selection = Some(open);
        }
        if narrow && selection.as_ref().is_some_and(Selection::leaves_list) {
            self.open = Some(false);
        }
        ui.add_space(design::UNIT);
        if self.cache.entries.is_empty() {
            ui.weak(self.empty_text(source));
            return Ok(selection);
        }
        let row_h = 10.0 * design::UNIT;
        let mut asked = Asked::default();
        let (entries, renaming) = (&self.cache.entries, &mut self.renaming);
        tiny_ui::list::virtual_list(
            ui,
            egui::Id::unique(("sessions", self.slot)),
            row_h,
            entries.len(),
            None,
            None,
            |ui, range| {
                ui.spacing_mut().item_spacing.y = design::UNIT;
                for entry in &entries[range] {
                    match *entry {
                        filters::ListEntry::Group(group) => group_row(ui, group, row_h),
                        filters::ListEntry::Session {
                            index,
                            archived,
                            age,
                        } => {
                            let row = &source.rows[index];
                            if let Some((_, text)) =
                                renaming.as_mut().filter(|(id, _)| *id == row.id)
                            {
                                asked.renamed = rename_field(ui, text, row_h).or(asked.renamed);
                                continue;
                            }
                            let action = row::session_row(ui, source, row, (archived, age), row_h);
                            asked.take(action, row, archived);
                        }
                    }
                }
            },
        );
        self.finish(asked, source, narrow, &mut selection)?;
        Ok(selection)
    }

    /// Peers may assign the same remote ID to independent live conversations.
    /// Those and chats absent from history still have a connection-specific target.
    fn unlisted_chats(&self, ui: &mut Ui, source: &Source<'_>) -> Option<u64> {
        if self.archived || source.parked.is_empty() {
            return None;
        }
        let query = self.query.trim().to_lowercase();
        let listed: std::collections::HashSet<_> = self
            .cache
            .entries
            .iter()
            .filter_map(|entry| match entry {
                filters::ListEntry::Session { index, .. } => Some(source.rows[*index].id.as_str()),
                filters::ListEntry::Group(_) => None,
            })
            .collect();
        let mut chats = source
            .parked
            .iter()
            .filter(|chat| {
                let has_row = chat.session_id.as_deref().is_some_and(|id| {
                    listed.contains(id)
                        && source.current != Some(id)
                        && source.parked_session(id).is_some()
                });
                !has_row && filters::contains_lowercased(&chat.title, &query)
            })
            .peekable();
        chats.peek()?;
        ui.weak("Open chats");
        let mut selected = None;
        tiny_ui::scroll::vertical()
            .id_salt("open-chats")
            .max_height(ui.available_height() * 0.4)
            .show(ui, |ui| {
                for chat in chats {
                    let label = format!("{} · {}", chat.title, chat.status);
                    let response = ui
                        .add(egui::Button::new(&label).frame(false).truncate())
                        .on_hover_text(&label);
                    publish_button(
                        ui.ctx(),
                        &format!("open-chat:{}", chat.generation),
                        response.rect,
                    );
                    if response.clicked() {
                        selected = Some(chat.generation);
                    }
                }
            });
        selected
    }

    fn empty_text(&self, source: &Source<'_>) -> &'static str {
        if !source.connected {
            "Connect to view sessions."
        } else if !source.caps.can_list_sessions {
            "This agent does not list sessions."
        } else if !self.query.trim().is_empty() {
            "No matching sessions."
        } else if self.archived {
            "No archived sessions."
        } else {
            "No recent sessions."
        }
    }

    /// Hits in the open chat's messages for the search, as snippets.
    fn body_hits(&self, ui: &mut Ui) {
        if self.query.trim().is_empty() {
            return;
        }
        let Some(hits) = self.bodies.hits() else {
            return;
        };
        if hits.is_empty() {
            return;
        }
        ui.weak("In this chat");
        for hit in hits {
            ui.add(
                egui::Label::new(egui::RichText::new(hit).small())
                    .selectable(true)
                    .wrap(),
            );
        }
    }

    /// Other chats whose title or messages match, from the agent's search of every chat.
    fn other_hits(&self, ui: &mut Ui, source: &Source<'_>) -> Option<Selection> {
        if self.query.trim().is_empty() || !source.connected || !source.caps.can_search_sessions {
            return None;
        }
        let others = &self.others;
        if others.answered.as_deref() != Some(self.query.trim()) {
            ui.weak("Searching chats…");
            return None;
        }
        if let Some(error) = &others.error {
            ui.weak("Could not search chats.").on_hover_text(error);
            return None;
        }
        let mut open = None;
        let hits: Vec<_> = others
            .hits
            .iter()
            .filter(|hit| source.current != Some(hit.session_id.as_str()))
            .collect();
        if !hits.is_empty() {
            ui.weak("In other chats");
        }
        for hit in hits {
            let parked = source.parked_session(&hit.session_id);
            let row = ui
                .add_enabled(
                    parked.is_some() || source.can_open(),
                    egui::Button::new(egui::RichText::new(&hit.title).small())
                        .frame(false)
                        .truncate(),
                )
                .on_hover_text(&hit.title)
                .on_disabled_hover_text(source.unavailable_reason());
            ui.add(
                egui::Label::new(egui::RichText::new(&hit.snippet).small().weak())
                    .selectable(true)
                    .wrap(),
            );
            publish_button(
                ui.ctx(),
                &format!("search-hit:{}", hit.session_id),
                row.rect,
            );
            if row.clicked() {
                open = Some(parked.map_or_else(
                    || Selection::Open(hit.session_id.clone()),
                    |chat| Selection::Restore(chat.generation),
                ));
            }
        }
        if others.unsearched > 0 {
            ui.weak(format!(
                "{} more chats were not searched",
                others.unsearched
            ));
        }
        open
    }

    /// Applies what the rows asked for once the list is drawn.
    fn finish(
        &mut self,
        asked: Asked,
        source: &Source<'_>,
        narrow: bool,
        selection: &mut Option<Selection>,
    ) -> anyhow::Result<()> {
        if let Some(id) = asked.open
            && source.current != Some(&id)
        {
            *selection = Some(Selection::Open(id));
        }
        if asked.opened && narrow {
            self.open = Some(false);
        }
        match asked.menu {
            Some(Selection::Rename(id, title)) => self.renaming = Some((id, title)),
            Some(other) => *selection = Some(other),
            None => {}
        }
        if let Some(commit) = asked.renamed
            && let Some((id, title)) = self.renaming.take()
            && commit
        {
            *selection = Some(Selection::Rename(id, title));
        }
        if let Some((id, flag)) = asked.toggled
            && let Some(store) = source.store
        {
            store.set_choice(&source.key(&id), (!flag).then_some("1"))?;
            self.archive_flags.insert(id, !flag);
            self.archive_rev = self.archive_rev.wrapping_add(1);
        }
        Ok(())
    }
}

/// What the rows of one frame asked for.
#[derive(Default)]
struct Asked {
    open: Option<String>,
    opened: bool,
    toggled: Option<(String, bool)>,
    menu: Option<Selection>,
    /// The title being edited was kept (`true`) or dropped (`false`).
    renamed: Option<bool>,
}

impl Asked {
    fn take(
        &mut self,
        action: row::RowAction,
        row: &tiny_core::agent::acp::SessionSummary,
        archived: bool,
    ) {
        if action.open {
            self.open = Some(row.id.clone());
            self.opened = true;
        }
        if action.toggle {
            self.toggled = Some((row.id.clone(), archived));
        }
        if action.menu.is_some() {
            self.menu = action.menu;
        }
    }
}

fn group_row(ui: &mut Ui, group: &str, height: f32) {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), height),
        Layout::bottom_up(Align::Min),
        |ui| {
            ui.add_space(design::UNIT);
            ui.weak(group);
        },
    );
}

/// The title of the session being renamed, edited in its row. Enter keeps it, Escape drops it.
fn rename_field(ui: &mut Ui, text: &mut String, height: f32) -> Option<bool> {
    let id = ui.make_persistent_id("session-rename");
    let edit = ui
        .allocate_ui(egui::vec2(ui.available_width(), height), |ui| {
            ui.add(
                egui::TextEdit::singleline(text)
                    .id(id)
                    .hint_text("Session title")
                    .desired_width(f32::INFINITY),
            )
        })
        .inner;
    publish_button(ui.ctx(), "Session title", edit.rect);
    if !edit.has_focus() && !edit.lost_focus() {
        edit.request_focus();
    }
    let (enter, escape) = ui.input(|i| {
        (
            i.key_pressed(egui::Key::Enter),
            i.key_pressed(egui::Key::Escape),
        )
    });
    if escape {
        Some(false)
    } else if edit.lost_focus() {
        Some(enter || !text.trim().is_empty())
    } else {
        None
    }
}
