//! Virtual search/problem excerpts. The source Editor owns every edit and undo step.
use super::{Action, App, tabs};
use eframe::egui::{self, Context};
use std::path::PathBuf;
use std::time::Instant;

#[derive(Debug)]
pub(crate) struct Row {
    path: PathBuf,
    line: u32,
    snapshot: Option<(u64, u64, std::ops::Range<usize>, String)>,
    text: String,
    requested: bool,
}

impl Row {
    pub fn new(path: PathBuf, line: u32) -> Self {
        Self {
            path,
            line,
            snapshot: None,
            text: String::new(),
            requested: false,
        }
    }
}

#[derive(Debug)]
pub(crate) struct Excerpts {
    root: PathBuf,
    rows: Vec<Row>,
}

impl App {
    pub(crate) fn edit_excerpts(&mut self, rows: Vec<Row>) {
        self.ui_state.excerpts = Some(Excerpts {
            root: self.root.clone(),
            rows,
        });
    }

    pub(crate) fn show_excerpts(&mut self, ctx: &Context) {
        let Some(mut excerpts) = self.ui_state.excerpts.take() else {
            return;
        };
        if excerpts.root != self.root {
            return;
        }
        let mut open = true;
        egui::Window::new("Edit excerpts")
            .open(&mut open)
            .default_width(700.0)
            .show(ctx, |ui| {
                ui.label("Apply changes to the source file. Undo and Save work in its editor tab.");
                tiny_ui::list::virtual_list(
                    ui,
                    egui::Id::unique("editable-excerpts"),
                    3.0 * tiny_ui::design::ROW,
                    excerpts.rows.len(),
                    None,
                    None,
                    |ui, visible| {
                        for index in visible {
                            let row = &mut excerpts.rows[index];
                            ui.push_id(index, |ui| {
                                ui.set_min_height(3.0 * tiny_ui::design::ROW);
                                self.excerpt_row(ui, row);
                            });
                        }
                    },
                );
            });
        if open {
            self.ui_state.excerpts = Some(excerpts);
        }
    }

    fn excerpt_row(&mut self, ui: &mut egui::Ui, row: &mut Row) {
        if ui
            .button(format!("{}:{}", row.path.display(), row.line))
            .clicked()
        {
            self.actions
                .push(Action::OpenFileAt(row.path.clone(), row.line));
        }
        let Some(editor) = tabs::editor_mut(&mut self.tabs, &row.path) else {
            if !row.requested || ui.button("Retry opening source").clicked() {
                self.actions
                    .push(Action::OpenExcerptSource(row.path.clone(), row.line));
                row.requested = true;
            }
            ui.label("Opening source editor…");
            return;
        };
        if row.snapshot.is_none() {
            capture(row, editor);
        }
        let Some((id, revision, range, original)) = &row.snapshot else {
            ui.label("This line no longer exists.");
            return;
        };
        let stale = *id != editor.id || *revision != editor.revision;
        let mut reload = false;
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut row.text)
                    .desired_width(ui.available_width() - 100.0),
            );
            if stale {
                if ui.button("Reload line").clicked() {
                    reload = true;
                }
            } else if ui
                .add_enabled(row.text != *original, egui::Button::new("Apply"))
                .clicked()
            {
                reload = apply(editor, *id, *revision, range.clone(), original, &row.text);
                if !reload {
                    ui.label("Cannot apply: source changed or editor size limit exceeded.");
                }
            }
        });
        if reload {
            row.snapshot = None;
        }
    }
}

fn capture(row: &mut Row, editor: &crate::editor::files::Editor) {
    let index = row.line.saturating_sub(1) as usize;
    let Some(line) = editor.text.split('\n').nth(index) else {
        return;
    };
    let start = editor
        .text
        .split_inclusive('\n')
        .take(index)
        .map(str::len)
        .sum::<usize>();
    let line = line.trim_end_matches('\r');
    line.clone_into(&mut row.text);
    row.snapshot = Some((
        editor.id,
        editor.revision,
        start..start + line.len(),
        line.to_owned(),
    ));
}

fn apply(
    editor: &mut crate::editor::files::Editor,
    id: u64,
    revision: u64,
    range: std::ops::Range<usize>,
    original: &str,
    text: &str,
) -> bool {
    if editor.id != id
        || editor.revision != revision
        || editor.text.get(range.clone()) != Some(original)
    {
        return false;
    }
    if crate::editor::files::would_exceed_editor_cap(editor.text.len(), range.len(), text.len()) {
        return false;
    }
    editor.text.replace_range(range, text);
    editor.changed(Instant::now());
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stale_excerpt_never_overwrites_source_and_edit_is_one_undo() {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../.octocode/tmp/tiny-leftovers");
        std::fs::create_dir_all(&base).unwrap();
        let dir = tempfile::tempdir_in(base).unwrap();
        let path = dir.path().join("a.rs");
        std::fs::write(&path, "α\r\nbeta\r\n").unwrap();
        let mut editor = crate::editor::files::Editor::open(&path).unwrap();
        let mut row = Row::new(path, 2);
        capture(&mut row, &editor);
        let (id, rev, range, original) = row.snapshot.unwrap();
        assert!(apply(&mut editor, id, rev, range.clone(), &original, "γ"));
        assert_eq!(editor.text, "α\r\nγ\r\n");
        assert!(!apply(&mut editor, id, rev, range, &original, "lost"));
        assert_eq!(editor.take_lsp_deltas().len(), 1);
        editor.undo(Instant::now());
        assert_eq!(editor.text, "α\r\nbeta\r\n");
    }
}
