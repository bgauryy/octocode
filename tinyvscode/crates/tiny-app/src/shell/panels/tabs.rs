//! The row of editor tabs: disambiguated titles, italic preview tabs, MRU tracking, and menus.

use std::collections::HashMap;
use std::path::Path;

use eframe::egui::{self, ScrollArea, Sense, Stroke, Ui, UiBuilder, Vec2};
use tiny_git::DiffKind;

use crate::app::{App, Tab};
use crate::look::design::{self, TabKind};
use crate::shell::menu::{self, TabShows};

const CHAT_TAB_TITLE_CHARS: usize = 48;
const CHAT_TAB_TOOLTIP_CHARS: usize = 120;

impl App {
    fn tab_title(&self, tab: &Tab, duplicate_names: &HashMap<String, usize>) -> (String, bool) {
        let name = |path: &Path| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        let disambiguated = |path: &Path| {
            let base = name(path);
            if duplicate_names.get(&base).copied().unwrap_or(0) > 1
                && let Some(parent) = path
                    .parent()
                    .and_then(|p| p.file_name())
                    .map(|p| p.to_string_lossy())
                && !parent.is_empty()
            {
                format!("{parent}/{base}")
            } else {
                base
            }
        };
        match tab {
            Tab::Diff => match &self.selected {
                Some(selected) => {
                    let group = if selected.kind == DiffKind::Staged {
                        "Staged"
                    } else {
                        "Changes"
                    };
                    (format!("{} ({group})", name(&selected.change.path)), false)
                }
                None => ("Diff".to_owned(), false),
            },
            Tab::Editor(editor) => (disambiguated(&editor.path), editor.dirty),
            Tab::Viewer(viewer) => {
                let base = name(&viewer.path);
                let title = if duplicate_names.get(&base).copied().unwrap_or(0) > 1 {
                    disambiguated(&viewer.path)
                } else {
                    viewer.title()
                };
                (title, false)
            }
            Tab::Web(web) => (web.title().to_owned(), false),
            Tab::Output { title, .. } => (title.clone(), false),
            Tab::Commit(view) => (view.title(), false),
            Tab::MultiReview(rv) => (format!("Review: {}", rv.client), false),
            Tab::Chat => (self.chat_editor_title(CHAT_TAB_TITLE_CHARS), false),
            Tab::Settings(_) => ("Settings".to_owned(), false),
            Tab::Welcome => ("Welcome".to_owned(), false),
        }
    }

    fn tab_tooltip(&self, tab: &Tab) -> String {
        match tab {
            Tab::Diff => match &self.selected {
                Some(selected) => {
                    let long = if selected.kind == DiffKind::Staged {
                        "staged changes"
                    } else {
                        "changes in the working tree"
                    };
                    format!("{} · {long}", selected.change.path.display())
                }
                None => String::new(),
            },
            Tab::Editor(editor) => {
                if editor.deleted {
                    format!("{} · Deleted on disk", editor.path.display())
                } else {
                    editor.path.display().to_string()
                }
            }
            Tab::Viewer(viewer) => viewer.path.display().to_string(),
            Tab::Web(web) => web.url().to_owned(),
            Tab::Output { title, .. } => title.clone(),
            Tab::Commit(view) => view.title(),
            Tab::MultiReview(rv) => format!("Multi-file changeset review for {}", rv.client),
            Tab::Chat => self.chat_editor_title(CHAT_TAB_TOOLTIP_CHARS),
            Tab::Settings(_) => "Personal Settings".to_owned(),
            Tab::Welcome => "tinyeditor Welcome".to_owned(),
        }
    }

    pub(super) fn tab_strip(&mut self, ui: &mut Ui) {
        let size = Vec2::new(ui.available_width(), design::TAB);
        let (strip, _) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().rect_filled(strip, 0.0, self.theme.panel);
        ui.painter().hline(
            strip.x_range(),
            strip.bottom() - 0.5,
            Stroke::new(1.0, design::line_color(ui)),
        );
        let dup_counts = count_duplicate_names(&self.tabs);
        let labels: Vec<_> = self
            .tabs
            .iter()
            .map(|tab| self.tab_title(tab, &dup_counts))
            .collect();
        let shown_id = egui::Id::unique("editor-tabs-shown");
        let key = (self.active_tab, self.tabs.len());
        let changed = ui.data(|data| data.get_temp::<(usize, usize)>(shown_id)) != Some(key);
        ui.data_mut(|data| data.insert_temp(shown_id, key));
        let active_fill = self.theme.background;
        let preview_idx = self.ui_state.preview_tab;
        let split_idx = self.ui_state.split_tab;
        let mut close = None;
        let mut clicked_tab = None;
        let mut pinned_tab = None;
        ui.scope_builder(UiBuilder::new().max_rect(strip), |ui| {
            ScrollArea::horizontal()
                .id_salt("editor-tabs")
                .auto_shrink(false)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let dragging = egui::DragAndDrop::has_any_payload(ui.ctx());
                        for (index, (title, dirty)) in labels.iter().enumerate() {
                            if *dirty && preview_idx == Some(index) {
                                pinned_tab = Some(index);
                            }
                            let active = index == self.active_tab || split_idx == Some(index);
                            let mut tab = design::tab(
                                ui,
                                TabKind::Editor {
                                    active_fill,
                                    deleted: matches!(
                                        &self.tabs[index],
                                        Tab::Editor(editor) if editor.deleted
                                    ),
                                    preview: preview_idx == Some(index) && !*dirty,
                                },
                                title,
                                active,
                                *dirty,
                                "",
                            );
                            if !dragging {
                                tab.response = tab.response.on_hover_ui(|ui| {
                                    let tip = self.tab_tooltip(&self.tabs[index]);
                                    if !tip.is_empty() {
                                        ui.label(tip);
                                    }
                                });
                            }
                            if index == self.active_tab && changed {
                                tab.response.scroll_to_me(None);
                            }
                            let tab_path = self.tabs[index].path().map(Path::to_owned);
                            self.tab_dnd(ui, index, title, tab_path.as_deref(), &tab.response);
                            let all_tabs = &self.tabs;
                            menu::attach(ui, &tab.response, menu::key::tab(index), || {
                                editor_tab_menu_target(all_tabs, index)
                            });
                            if tab.close {
                                close = Some(index);
                            } else if tab.response.double_clicked() {
                                pinned_tab = Some(index);
                                clicked_tab = Some(index);
                            } else if tab.response.clicked() {
                                clicked_tab = Some(index);
                            }
                        }
                    });
                });
        });
        if let Some(index) = pinned_tab {
            self.ui_state.pin_if_preview(index);
        }
        if let Some(index) = clicked_tab {
            self.activate_clicked_tab(index);
        }
        if let Some(index) = close {
            self.ask_close_tab(index);
        }
        self.tab_strip_drop(ui, strip);
    }

    fn activate_clicked_tab(&mut self, index: usize) {
        if self.ui_state.split_tab == Some(index) {
            self.ui_state.focused_pane = 1;
        } else {
            self.active_tab = index;
            self.ui_state.focused_pane = 0;
        }
        self.ui_state.record_active(index, self.tabs.len());
    }
}

fn editor_tab_menu_target(all_tabs: &[Tab], index: usize) -> menu::Target {
    let shown = &all_tabs[index];
    let kind = match shown {
        Tab::Editor(_) | Tab::Viewer(_) => TabShows::Text,
        Tab::Web(web) if web.preview_of.is_some() => TabShows::Preview,
        _ => TabShows::Other,
    };
    menu::Target::EditorTab {
        index,
        count: all_tabs.len(),
        path: shown.path().map(Path::to_owned),
        shows: kind,
    }
}

fn count_duplicate_names(tabs: &[Tab]) -> HashMap<String, usize> {
    let mut dup_counts: HashMap<String, usize> = HashMap::new();
    for tab in tabs {
        if let Some(file_name) = tab
            .path()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
        {
            *dup_counts.entry(file_name).or_insert(0) += 1;
        }
    }
    dup_counts
}
