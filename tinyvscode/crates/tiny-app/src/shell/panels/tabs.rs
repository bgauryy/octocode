//! The row of editor tabs: each tab's title, tooltip and unsaved mark, its menu, and the
//! scrolling that keeps the active tab in view.

use std::path::Path;

use eframe::egui::{self, ScrollArea, Sense, Stroke, Ui, UiBuilder, Vec2};
use tiny_git::DiffKind;

use crate::app::{App, Tab};
use crate::look::design::{self, TabKind};
use crate::shell::menu::{self, TabShows};

impl App {
    /// The title of a tab, the tooltip that names it in full, and whether it has unsaved
    /// edits.
    fn tab_label(&self, tab: &Tab) -> (String, String, bool) {
        let name = |path: &Path| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        match tab {
            Tab::Diff => match &self.selected {
                Some(selected) => {
                    let (group, long) = if selected.kind == DiffKind::Staged {
                        ("Staged", "staged changes")
                    } else {
                        ("Changes", "changes in the working tree")
                    };
                    let path = &selected.change.path;
                    (
                        format!("{} ({group})", name(path)),
                        format!("{} · {long}", path.display()),
                        false,
                    )
                }
                None => ("Diff".to_owned(), String::new(), false),
            },
            Tab::Editor(editor) => (
                // The tab draws the unsaved dot itself, in place of its close button.
                name(&editor.path),
                if editor.deleted {
                    format!("{} · Deleted on disk", editor.path.display())
                } else {
                    editor.path.display().to_string()
                },
                editor.dirty,
            ),
            Tab::Viewer(viewer) => (viewer.title(), viewer.path.display().to_string(), false),
            Tab::Web(web) => (web.title().to_owned(), web.url().to_owned(), false),
            Tab::Output { title, .. } => (title.clone(), title.clone(), false),
            Tab::Commit(view) => (view.title(), view.title(), false),
            Tab::Welcome => ("Welcome".to_owned(), "tinyeditor Welcome".to_owned(), false),
        }
    }

    /// The row of editor tabs. It scrolls sideways when the tabs do not fit, and brings the
    /// active tab into view when it changes.
    pub(super) fn tab_strip(&mut self, ui: &mut Ui) {
        let size = Vec2::new(ui.available_width(), design::TAB);
        let (strip, _) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().rect_filled(strip, 0.0, self.theme.panel);
        ui.painter().hline(
            strip.x_range(),
            strip.bottom() - 0.5,
            Stroke::new(1.0, design::line_color(ui)),
        );
        let labels: Vec<_> = self.tabs.iter().map(|tab| self.tab_label(tab)).collect();
        let shown_id = egui::Id::unique("editor-tabs-shown");
        let key = (self.active_tab, self.tabs.len());
        let changed = ui.data(|data| data.get_temp::<(usize, usize)>(shown_id)) != Some(key);
        ui.data_mut(|data| data.insert_temp(shown_id, key));
        let active_fill = self.theme.background;
        let mut close = None;
        ui.scope_builder(UiBuilder::new().max_rect(strip), |ui| {
            ScrollArea::horizontal()
                .id_salt("editor-tabs")
                .auto_shrink(false)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        for (index, (title, tooltip, dirty)) in labels.iter().enumerate() {
                            let active = index == self.active_tab;
                            let tab = design::tab(
                                ui,
                                TabKind::Editor {
                                    active_fill,
                                    deleted: matches!(
                                        &self.tabs[index],
                                        Tab::Editor(editor) if editor.deleted
                                    ),
                                },
                                title,
                                active,
                                *dirty,
                                tooltip,
                            );
                            if active && changed {
                                tab.response.scroll_to_me(None);
                            }
                            let all_tabs = &self.tabs;
                            menu::attach(ui, &tab.response, menu::key::tab(index), || {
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
                            });
                            if tab.close {
                                close = Some(index);
                            } else if tab.response.clicked() {
                                self.active_tab = index;
                            }
                        }
                    });
                });
        });
        if let Some(index) = close {
            self.ask_close_tab(index);
        }
    }
}
