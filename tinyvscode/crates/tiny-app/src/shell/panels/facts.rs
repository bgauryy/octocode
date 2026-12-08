//! What the breadcrumbs and the status bar say about the editor on show: the caret's line,
//! column and symbol, the line endings, the language and the path's segments. Each is kept in
//! egui's memory and made again only when what it is made from changes, so a frame that
//! changed nothing counts nothing.

use std::path::Path;
use std::sync::Arc;

use eframe::egui::{Context, Id};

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
        let (line, column) = line_column(&editor.text, editor.cursor.unwrap_or(0));
        Caret {
            position: format!("Ln {line}, Col {column}").into(),
            eol: if editor.text.contains("\r\n") {
                "CRLF"
            } else {
                "LF"
            },
            symbol: editor
                .cursor
                .and_then(|_| symbol_at(editor, line))
                .map(Into::into),
        }
    })
}

/// The 1-based line and column of the character `at` characters from the start of `text`.
pub(super) fn line_column(text: &str, at: usize) -> (usize, usize) {
    text.chars()
        .take(at)
        .fold((1, 1), |(line, column), c| match c {
            '\n' => (line + 1, 1),
            _ => (line, column + 1),
        })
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
        let catalog = tiny_lsp::catalog::Catalog::embedded();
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
    /// What the status bar and the breadcrumbs show of the focused editor depends on: which
    /// tab it is, its text and its caret. When the editor changes it after they were drawn,
    /// the frame is drawn once more so they do not lag a step behind.
    pub(super) fn caret_key(&self) -> (usize, Option<(u64, u64, Option<usize>)>) {
        let at = self.focused_tab_index();
        let editor = match self.tabs.get(at) {
            Some(Tab::Editor(editor)) => Some((editor.id, editor.revision, editor.cursor)),
            _ => None,
        };
        (at, editor)
    }
}

#[cfg(test)]
mod tests {
    use super::line_column;

    #[test]
    fn line_and_column_count_from_one() {
        let text = "ab\ncdé\n\nx";
        assert_eq!(line_column(text, 0), (1, 1));
        assert_eq!(line_column(text, 2), (1, 3));
        assert_eq!(line_column(text, 3), (2, 1));
        // A character, not a byte: the column after `é` is 4.
        assert_eq!(line_column(text, 6), (2, 4));
        assert_eq!(line_column(text, 8), (4, 1));
        // Past the end stays at the end.
        assert_eq!(line_column(text, 100), (4, 2));
    }
}
