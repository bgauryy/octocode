//! **Format Document** and **Format Selection**: the file's language server computes the edits;
//! they apply as one undo step, and only to the text they were computed for.

use std::path::Path;
use std::time::Instant;

use tiny_core::lsp::{FormatOptions, TextEdit};

use crate::editor::indent::Indent;
use crate::lsp::Ask;

use super::super::App;
use super::super::tabs::Tab;

impl App {
    /// Folds or unfolds the focused editor's code at its caret; the caret moves to a folded
    /// header so the fold stays closed.
    pub(in crate::app) fn fold_focused(&mut self, op: crate::app::FoldOp) {
        use crate::app::FoldOp;
        let index = self.focused_tab_index();
        let Some(Tab::Editor(editor)) = self.tabs.get_mut(index) else {
            return;
        };
        if crate::editor::view::windowed_edit::is_windowed(editor) {
            self.notify("Folding works in files up to 2,000 lines and 1 MiB", false);
            return;
        }
        let caret = editor.cursor.unwrap_or(0);
        let line = usize::try_from(editor.buf.char_to_line(caret)).unwrap_or(1) - 1;
        let folds = &mut editor.view.folds;
        folds.set_language(editor.language.clone());
        let header = match op {
            FoldOp::Fold => folds.fold_at(&editor.text, line),
            FoldOp::FoldAll => {
                folds.fold_all(&editor.text);
                folds.header_over(line)
            }
            FoldOp::Unfold => {
                folds.unfold_at(line);
                None
            }
            FoldOp::UnfoldAll => {
                folds.unfold_all();
                None
            }
        };
        if let (Some(header), Some(id)) = (header, editor.view.widget) {
            let (_, start) = editor.buf.line_start_offsets(header);
            let end = editor.text[..]
                .split('\n')
                .nth(header)
                .map_or(0, |l| l.trim_end_matches('\r').chars().count());
            editor.cursor = Some(start + end);
            crate::editor::view::select(&self.ctx, id, start + end, start + end);
        }
        self.ctx.request_repaint();
    }

    pub(in crate::app) fn format_focused(&mut self, selection: bool) {
        let index = self.focused_tab_index();
        let Some(Tab::Editor(editor)) = self.tabs.get_mut(index) else {
            return;
        };
        let range = if selection {
            match crate::editor::edit_ops::keys::selection(&self.ctx, editor) {
                Some((lo, hi)) if lo < hi => Some((lo, hi)),
                _ => {
                    self.notify("Select the lines to format first", false);
                    return;
                }
            }
        } else {
            None
        };
        let options = match Indent::detect(&editor.text) {
            Indent::Tabs => FormatOptions {
                tab_size: u32::from(Indent::Tabs.columns()),
                insert_spaces: false,
            },
            Indent::Spaces(n) => FormatOptions {
                tab_size: u32::from(n),
                insert_spaces: true,
            },
        };
        let ask = Ask::Format { range, options };
        let (text, revision) = (editor.text.clone(), editor.revision);
        if !editor.view.lsp.send_format(ask, &text, revision) {
            self.notify(
                "No language server that can format this file is running",
                false,
            );
        }
    }

    /// A format answer for `path`: applied when the file is still at the revision it was asked
    /// at, otherwise dropped with a notice.
    pub(in crate::app) fn on_lsp_format(
        &mut self,
        path: &Path,
        seq: u64,
        result: anyhow::Result<Vec<TextEdit>>,
    ) {
        let Some(editor) = super::super::tabs::editor_mut(&mut self.tabs, path) else {
            return;
        };
        let Some(revision) = editor.view.lsp.take_format(seq) else {
            return;
        };
        let edits = match result {
            Ok(edits) => edits,
            Err(err) => {
                self.notify(format!("Format failed: {err:#}"), true);
                return;
            }
        };
        if editor.revision != revision {
            self.notify("Format skipped: the file changed while formatting", false);
            return;
        }
        let formatted = tiny_core::lsp::apply_text_edits(&editor.text, &edits);
        if formatted != editor.text {
            editor.text = formatted;
            editor.changed(Instant::now());
        }
    }
}

#[cfg(test)]
mod tests {
    use tiny_core::lsp::{Position, Range};

    use super::*;
    use crate::editor::files::Editor;

    fn edit(line: u32, from: u32, to: u32, new_text: &str) -> TextEdit {
        TextEdit {
            range: Range {
                start: Position {
                    line,
                    character: from,
                },
                end: Position {
                    line,
                    character: to,
                },
            },
            new_text: new_text.to_owned(),
        }
    }

    #[test]
    fn format_edits_apply_once_and_only_to_the_text_they_were_computed_for() {
        let base = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.octocode/tmp/tiny-app-tests");
        std::fs::create_dir_all(&base).unwrap();
        let (home, root) = (
            tempfile::TempDir::new_in(&base).unwrap(),
            tempfile::TempDir::new_in(&base).unwrap(),
        );
        let path = root.path().join("a.go");
        std::fs::write(&path, "x  :=  1\n").unwrap();
        let mut app = App::for_test(home.path().to_path_buf(), root.path().to_path_buf(), true);
        app.tabs = vec![Tab::Editor(Editor::open(&path).unwrap())];
        app.active_tab = 0;
        let Tab::Editor(ed) = &mut app.tabs[0] else {
            panic!("one editor tab")
        };
        ed.view.lsp.expect_format(7, ed.revision);
        app.on_lsp_format(&path, 7, Ok(vec![edit(0, 1, 3, " "), edit(0, 5, 7, " ")]));
        let Tab::Editor(ed) = &mut app.tabs[0] else {
            panic!("one editor tab")
        };
        assert_eq!(ed.text, "x := 1\n");
        // The same answer again is no longer expected and changes nothing.
        app.on_lsp_format(&path, 7, Ok(vec![edit(0, 0, 1, "y")]));
        let Tab::Editor(ed) = &mut app.tabs[0] else {
            panic!("one editor tab")
        };
        assert_eq!(ed.text, "x := 1\n");
        // An answer for an older revision is dropped.
        ed.view.lsp.expect_format(8, ed.revision);
        ed.text.push_str("// typed\n");
        ed.changed(Instant::now());
        app.on_lsp_format(&path, 8, Ok(vec![edit(0, 0, 1, "y")]));
        let Tab::Editor(ed) = &app.tabs[0] else {
            panic!("one editor tab")
        };
        assert_eq!(ed.text, "x := 1\n// typed\n");
    }
}
