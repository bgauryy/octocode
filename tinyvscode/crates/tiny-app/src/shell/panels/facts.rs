//! What the breadcrumbs and the status bar say about the editor on show: the caret's line,
//! column and symbol, the line endings, the language and the path's segments. Each is kept in
//! egui's memory and made again only when what it is made from changes, so a frame that
//! changed nothing counts nothing.

use std::path::Path;
use std::sync::Arc;

use eframe::egui::{self, Context, Id};

use crate::app::{App, Tab};
use crate::editor::files::Editor;

/// `make()`, kept under `id` until `key` changes.
pub(super) fn memo<K, V>(ctx: &Context, id: Id, key: K, make: impl FnOnce() -> V) -> V
where
    K: Clone + PartialEq + Send + Sync + 'static,
    V: Clone + Send + Sync + 'static,
{
    if let Some((known, value)) = ctx.data(|data| data.get_temp::<(K, V)>(id))
        && known == key
    {
        return value;
    }
    let value = make();
    ctx.data_mut(|data| data.insert_temp(id, (key, value.clone())));
    value
}

/// Where an editor's caret is, and how its text ends lines.
#[derive(Clone)]
pub(super) struct Caret {
    /// "Ln 3, Col 7", 1-based, as VS Code's status bar says it.
    pub(super) position: Arc<str>,
    /// "LF" or "CRLF".
    pub(super) eol: &'static str,
    /// The symbol the caret is in, for the breadcrumbs; `None` before the editor had the
    /// keyboard.
    pub(super) symbol: Option<Arc<str>>,
}

/// The caret of `editor`, counted again when its text, its caret or its symbols change.
pub(super) fn caret(ctx: &Context, editor: &Editor) -> Caret {
    let symbols = editor.view.lsp.document_symbols();
    let key = (
        editor.revision,
        editor.cursor,
        symbols.as_ptr().addr(),
        symbols.len(),
    );
    memo(ctx, Id::unique(("caret", editor.id)), key, || {
        // The line index answers in `O(groups)`, not by counting the text up to the caret.
        let (line, column) = line_column(&editor.buf, editor.cursor.unwrap_or(0));
        // A file's line ending is the first line's.
        let crlf = editor
            .text
            .find('\n')
            .is_some_and(|end| editor.text[..end].ends_with('\r'));
        Caret {
            position: format!("Ln {line}, Col {column}").into(),
            eol: if crlf { "CRLF" } else { "LF" },
            symbol: editor
                .cursor
                .and_then(|_| symbol_at(editor, line))
                .map(Into::into),
        }
    })
}

/// The 1-based line and column of the character `at`, from the line index in `O(groups)`; a
/// position past the end is at the end of the last line.
pub(super) fn line_column(buf: &crate::editor::buffer::PieceBuffer, at: usize) -> (usize, usize) {
    let line = usize::try_from(buf.char_to_line(at)).unwrap_or(1);
    let (_, start) = buf.line_start_offsets(line - 1);
    let (_, next) = buf.line_start_offsets(line);
    // The next line's start is past this line's newline; the last line has none.
    let end = if line < buf.len_lines() {
        next - 1
    } else {
        next
    };
    (line, at.min(end).saturating_sub(start) + 1)
}

/// The symbol whose definition is the last at or above `line`: from the language server
/// when it sent the file's symbols, else from the lines themselves.
fn symbol_at(editor: &Editor, line: usize) -> Option<String> {
    let wanted = u32::try_from(line).unwrap_or(u32::MAX);
    if let Some(best) = editor
        .view
        .lsp
        .document_symbols()
        .iter()
        .filter(|symbol| symbol.line <= wanted)
        .max_by_key(|symbol| symbol.line)
    {
        return Some(best.name.clone());
    }
    let markdown = editor
        .path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            ["md", "markdown", "mdx"]
                .iter()
                .any(|md| extension.eq_ignore_ascii_case(md))
        });
    editor
        .text
        .lines()
        .take(line)
        .filter_map(|text| crate::app::symbols::extract_line_symbol(text.trim(), markdown))
        .last()
        .map(|(_, name)| name)
}

/// The name of the language `path` is written in ("Rust", "Plain Text"). `None` on the first
/// frame, which does not wait for the server catalog to be read; the next frame says it.
pub(super) fn language(ctx: &Context, path: &Path) -> Option<Arc<str>> {
    if ctx.cumulative_frame_nr() == 0 {
        ctx.request_repaint();
        return None;
    }
    Some(memo(ctx, Id::unique(("language", path)), (), || {
        let catalog = tiny_core::lsp::catalog::Catalog::embedded();
        let id = catalog.language_id(path);
        // An extension no language claims comes back as itself.
        let unknown = catalog
            .key_of(path)
            .is_some_and(|key| key == id && catalog.language_of_key(&key).is_none());
        if id.is_empty() || unknown {
            "Plain Text".into()
        } else {
            crate::lsp::offer::notices::display(&id).into()
        }
    }))
}

/// The segments of `path` (a folder each, then the file), split once per path.
pub(super) fn crumbs(ctx: &Context, path: &Path) -> Arc<[Arc<str>]> {
    memo(ctx, Id::unique(("crumbs", path)), (), || {
        path.components()
            .map(|part| part.as_os_str().to_string_lossy().into())
            .collect()
    })
}

impl App {
    /// What the breadcrumbs above the editor show depends on: the tab and the caret's line.
    /// They are drawn before the editor moves its caret, so a frame whose caret changed line
    /// asks for one more; a keystroke on the same line does not.
    pub(super) fn breadcrumb_key(&self) -> (usize, Option<(u64, u32)>) {
        let at = self.focused_tab_index();
        let editor = match self.tabs.get(at) {
            Some(Tab::Editor(editor)) => Some((
                editor.id,
                editor.buf.char_to_line(editor.cursor.unwrap_or(0)),
            )),
            _ => None,
        };
        (at, editor)
    }

    pub(super) fn language_status_item(
        &mut self,
        ui: &mut egui::Ui,
        path: &Path,
        lang: &str,
        text: egui::Color32,
    ) {
        use crate::app::servers::FileLspStatus;
        use egui::{Popup, RectAlign, RichText};
        use tiny_ui::{design, icons};

        let lsp = self.file_lsp_status(path);
        let origin = self
            .file_lsp_origin(path)
            .map_or_else(String::new, |found| format!(" · {found}"));
        let (label, tip, summary) = match &lsp {
            FileLspStatus::Running(srv) => (
                format!("{} {lang}", icons::ACTIVE_DOT),
                format!("{lang} — Language server running ({srv}{origin}). Click for LSP options."),
                format!("{} {srv} (running){origin}", icons::ACTIVE_DOT),
            ),
            FileLspStatus::Starting(srv) => (
                format!("◌ {lang}"),
                format!("{lang} — Starting language server ({srv}{origin})…"),
                format!("◌ Starting {srv}…{origin}"),
            ),
            FileLspStatus::Failed(srv) => (
                format!("{} {lang}", icons::WARNING),
                format!("{lang} — Language server stopped ({srv}). Click to restart."),
                format!("{} {srv} (stopped)", icons::WARNING),
            ),
            FileLspStatus::Restricted => (
                lang.to_owned(),
                format!("{lang} — Language servers disabled in Restricted Mode"),
                "Restricted Mode (trust folder to enable LSP)".to_owned(),
            ),
            FileLspStatus::Unserved => (
                lang.to_owned(),
                format!("{lang} — Click for language server status & settings"),
                "No language server active for this file".to_owned(),
            ),
        };
        let resp = super::status_item(ui, &label, text, &tip);
        crate::shell::smoke::publish_button(ui.ctx(), "Language status", resp.rect);
        let trusted = !self.restricted;
        let mut actions = Vec::new();
        Popup::menu(&resp).align(RectAlign::TOP_END).show(|ui| {
            ui.set_min_width(design::MENU_WIDTH);
            ui.label(
                RichText::new(&summary)
                    .size(design::SMALL)
                    .color(self.theme.weak_text),
            );
            design::menu_separator(ui);
            super::menu_command(
                ui,
                "Language Server: Restart",
                "Restart Language Server",
                trusted,
                &mut actions,
            );
            super::menu_command(
                ui,
                "Preferences: Open Settings (TOML)",
                "Configure [lsp] in Settings…",
                true,
                &mut actions,
            );
            super::menu_command(
                ui,
                "Problems: Show Errors and Warnings",
                "Show Problems",
                true,
                &mut actions,
            );
        });
        self.actions.extend(actions);
    }
}

#[cfg(test)]
mod tests {
    use super::line_column;
    use crate::editor::buffer::PieceBuffer;

    #[test]
    fn line_and_column_count_from_one() {
        let buf = PieceBuffer::from_text("ab\ncdé\n\nx");
        assert_eq!(line_column(&buf, 0), (1, 1));
        assert_eq!(line_column(&buf, 2), (1, 3));
        assert_eq!(line_column(&buf, 3), (2, 1));
        // A character, not a byte: the column after `é` is 4.
        assert_eq!(line_column(&buf, 6), (2, 4));
        assert_eq!(line_column(&buf, 8), (4, 1));
        // Past the end stays at the end.
        assert_eq!(line_column(&buf, 100), (4, 2));
    }
}
