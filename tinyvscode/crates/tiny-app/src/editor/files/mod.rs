//! The file tree, the editor and viewer buffers, and quick-open matching.

mod editor;
mod quick_open;
pub(crate) use tiny_core::fs::save;
mod tree;
mod viewer;

use std::io::Read as _;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result, bail};

use crate::editor::highlight::Language;
pub use editor::{DiskCheck, DiskSeen, Editor};
pub(crate) use quick_open::ranked_matches;
pub use quick_open::{best_matches, parse_goto_line};
pub use save::write_file;
pub use tiny_core::codec::split_line;
#[cfg(any(test, feature = "scripted"))]
pub use tree::double_click_scripted;
pub use tree::{Node, TreeAsk, note_tree_viewport_focus, path_moved, selected, tree_focused};
pub use viewer::{Recolored, Viewer};

/// The largest file opened for editing (`16 MiB`). Large editable buffers (> `2,000` lines)
/// render through `PieceBuffer` + viewport-windowed `ScrollArea` layout (`O(viewport_rows)`).
pub const MAX_EDITOR_BYTES: u64 = 16 << 20;
/// The largest file opened at all. Larger than [`MAX_EDITOR_BYTES`] opens read-only in a
/// viewer that draws only the lines in view.
pub const MAX_VIEWER_BYTES: u64 = 64 << 20;

pub(crate) const MAX_EDITOR_BYTES_USIZE: usize = 16 << 20;

/// Returns `true` when replacing `removed_bytes` with `added_bytes` inside `cur_bytes` would
/// exceed [`MAX_EDITOR_BYTES`].
#[inline]
pub const fn would_exceed_editor_cap(
    cur_bytes: usize,
    removed_bytes: usize,
    added_bytes: usize,
) -> bool {
    cur_bytes
        .saturating_sub(removed_bytes)
        .saturating_add(added_bytes)
        > MAX_EDITOR_BYTES_USIZE
}

/// A file opened from disk: editable, or read-only.
#[derive(Debug)]
pub enum Opened {
    /// Boxed: an editor carries its undo history and is much larger than a viewer.
    Editor(Box<Editor>),
    Viewer(Viewer),
}

/// Opens a file the way its size and content allow: text up to [`MAX_EDITOR_BYTES`] for
/// editing, anything else up to [`MAX_VIEWER_BYTES`] read-only. A `WebAssembly` module opens
/// as a listing of its sections and instructions; any other binary file is refused.
/// Reads the whole file, so call it off the UI thread. `language` colors it (the app's
/// [`crate::editor::highlight::Registry::shared`] for the path).
pub fn open(path: &Path, language: Option<Arc<Language>>) -> Result<Opened> {
    let size = std::fs::metadata(path)
        .with_context(|| format!("could not read {}", path.display()))?
        .len();
    if size > MAX_VIEWER_BYTES {
        bail!(
            "{} is {} MiB; files up to {} MiB can be opened",
            path.display(),
            size >> 20,
            MAX_VIEWER_BYTES >> 20
        );
    }
    // Before the text is tried: a small module can be valid UTF-8, and is not text to edit.
    let mut magic = [0; 4];
    let starts_as_module = std::fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut magic))
        .is_ok_and(|()| tiny_core::plugin::is_wasm(&magic));
    if starts_as_module {
        let listing = std::fs::read(path)
            .map_err(anyhow::Error::from)
            .and_then(|bytes| tiny_core::plugin::listing(&bytes))
            .with_context(|| format!("{} is not a valid WebAssembly module", path.display()))?;
        return Ok(Opened::Viewer(Viewer::module_listing(path, listing)));
    }
    if size <= MAX_EDITOR_BYTES
        && let Ok(mut editor) = Editor::open(path)
    {
        editor.language = language;
        return Ok(Opened::Editor(Box::new(editor)));
    }
    let bytes =
        std::fs::read(path).with_context(|| format!("could not read {}", path.display()))?;
    // Git's rule of thumb: a NUL byte near the start means the file is not text.
    if bytes.iter().take(8000).any(|byte| *byte == 0) {
        bail!(
            "{} is a binary file ({} KiB)",
            path.display(),
            (size / 1024).max(1)
        );
    }
    let text = match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(err) => String::from_utf8_lossy(err.as_bytes()).into_owned(),
    };
    Ok(Opened::Viewer(Viewer::new(path, text, language)))
}
