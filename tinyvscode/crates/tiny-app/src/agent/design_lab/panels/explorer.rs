use std::path::Path;

use egui::{RichText, Ui};
use tiny_ui::{design, file_icons, icons, theme::Theme};

use super::{action, described_row, edit, primary, publish, row, tab};

#[derive(Clone, Copy)]
struct File {
    path: &'static str,
    source: &'static str,
    line: usize,
}

const FILES: [File; 3] = [
    File {
        path: "src/status.rs",
        source: "pub fn status(changes: &[Change]) -> String {",
        line: 18,
    },
    File {
        path: "src/main.rs",
        source: "    commands::status(&workspace)",
        line: 42,
    },
    File {
        path: "README.md",
        source: "Run `tinyeditor status` to list changed files.",
        line: 12,
    },
];

pub(super) struct Files {
    expanded: bool,
    selected: Option<usize>,
}

impl Default for Files {
    fn default() -> Self {
        Self {
            expanded: true,
            selected: None,
        }
    }
}

impl Files {
    pub(super) fn show(&mut self, ui: &mut Ui, theme: &Theme) {
        let folder = if self.expanded {
            icons::FOLDER_OPEN
        } else {
            icons::FOLDER
        };
        let response = design::disclosure_row(ui, folder, ("src", "2 files"), self.expanded);
        if publish(ui, "src", response).clicked() {
            self.expanded = !self.expanded;
        }
        for (index, file) in FILES.iter().enumerate() {
            if index < 2 && !self.expanded {
                continue;
            }
            let (glyph, tint) = file_icons::file_icon(Path::new(file.path));
            let detail = if index == 0 { "Modified" } else { "" };
            let ink = tint
                .ansi()
                .map_or(theme.weak_text, |i| theme.terminal.ansi[i]);
            if described_row(
                ui,
                file.path,
                detail,
                self.selected == Some(index),
                Some((glyph, ink)),
            ) {
                self.selected = Some(index);
            }
        }
        file_preview(ui, self.selected.map(|index| FILES[index]));
    }
}

pub(super) struct Search {
    query: String,
    case: bool,
    selected: Option<usize>,
}

impl Default for Search {
    fn default() -> Self {
        Self {
            query: "status".into(),
            case: false,
            selected: None,
        }
    }
}

impl Search {
    pub(super) fn show(&mut self, ui: &mut Ui) {
        let changed = edit(ui, "Search workspace", &mut self.query).changed();
        let toggled = tab(ui, "Match case", self.case);
        if toggled {
            self.case = !self.case;
        }
        if changed || toggled {
            self.selected = None;
        }
        let query = self.query.trim();
        if query.is_empty() {
            design::panel::empty(ui, "Enter text to search the sample workspace");
            return;
        }
        let lower = query.to_lowercase();
        let matches = FILES.iter().enumerate().filter(|(_, file)| {
            if self.case {
                file.source.contains(query)
            } else {
                file.source.to_lowercase().contains(&lower)
            }
        });
        let count = matches.clone().count();
        if count == 0 {
            design::panel::empty(ui, "No matching results");
            return;
        }
        design::panel::note(ui, &format!("{count} matches in {count} files"));
        for (index, file) in matches {
            let label = format!("{}:{}", file.path, file.line);
            if row(ui, &label, file.source, self.selected == Some(index)) {
                self.selected = Some(index);
            }
        }
        file_preview(ui, self.selected.map(|index| FILES[index]));
    }
}

fn file_preview(ui: &mut Ui, file: Option<File>) {
    if let Some(file) = file {
        ui.add_space(design::UNIT);
        design::well(ui).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new(file.path).strong());
            ui.monospace(file.source);
        });
    }
}

#[derive(Default)]
pub(super) struct SourceControl {
    staged: bool,
    message: String,
    committed: Option<String>,
}

impl SourceControl {
    pub(super) fn show(&mut self, ui: &mut Ui, theme: &Theme) {
        design::status_pill(ui, icons::BRANCH, "main", theme.accent);
        if let Some(commit) = &self.committed {
            design::status_pill(ui, icons::CHECK, "Committed", theme.added);
            design::panel::note(ui, commit);
            design::panel::empty(ui, "Working tree clean");
            return;
        }
        edit(ui, "Commit message", &mut self.message);
        design::panel::heading(
            ui,
            if self.staged {
                "Staged changes"
            } else {
                "Changes"
            },
        );
        ui.horizontal_wrapped(|ui| {
            ui.monospace(FILES[0].path);
            design::status_pill(ui, "", "Modified", theme.modified);
            let label = if self.staged { "Unstage" } else { "Stage" };
            if action(ui, label) {
                self.staged = !self.staged;
            }
        });
        ui.add_enabled_ui(self.staged && !self.message.trim().is_empty(), |ui| {
            if primary(ui, theme, "Commit sample") {
                self.committed = Some(std::mem::take(&mut self.message));
            }
        });
    }
}
