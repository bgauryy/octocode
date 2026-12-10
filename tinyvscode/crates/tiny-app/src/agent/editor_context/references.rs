//! `@path` in a sent message names a workspace file. Each one that resolves to a file inside
//! the chat's trusted root is listed after the message, as the "Reference an open file" flow
//! does for open files: the agent reads it with its own tools, under the same confinement.
use std::path::Path;

use crate::app::App;
use crate::editor::fileops;

/// The most files one message lists; further references stay as plain text.
const MAX_REFERENCES: usize = 32;
const TRAILING: &[char] = &['.', ',', ';', ':', '!', '?', ')', ']'];

/// The labels written after `@` at the start of a word: `@path` or `@"path with spaces"`.
pub(super) fn labels(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let at_word = chars[i] == '@' && (i == 0 || chars[i - 1].is_whitespace());
        if !at_word {
            i += 1;
            continue;
        }
        let (label, end) = if chars.get(i + 1) == Some(&'"') {
            let close = chars[i + 2..].iter().position(|c| *c == '"');
            close.map_or((String::new(), i + 1), |close| {
                (chars[i + 2..i + 2 + close].iter().collect(), i + 3 + close)
            })
        } else {
            let end = chars[i..]
                .iter()
                .position(|c| c.is_whitespace())
                .map_or(chars.len(), |len| i + len);
            (chars[i + 1..end].iter().collect(), end)
        };
        if !label.is_empty() {
            found.push(label);
        }
        i = end.max(i + 1);
    }
    found
}

impl App {
    /// The workspace file a label names for chat slot `slot`, when it is a real file inside
    /// that slot's trusted root (and not a link out of it).
    fn referenced_file(&self, slot: usize, label: &str) -> Option<String> {
        let relative = Path::new(label);
        if slot == 0 {
            let path = self.resolve_workspace_path(relative);
            let shown = self.context_path(&path).ok()?;
            return path.is_file().then_some(shown);
        }
        let root = &self
            .agent
            .acp
            .worktree_slots
            .get(slot - 1)?
            .sandbox
            .worktree_path;
        let path = fileops::confined(root, relative).ok()?;
        (path.is_file() && !path.is_symlink()).then(|| label.to_owned())
    }

    /// `text` followed by the list of the files it references, or `None` when it names none.
    pub(super) fn with_file_references(&self, slot: usize, text: &str) -> Option<String> {
        let mut files: Vec<String> = Vec::new();
        for label in labels(text) {
            let resolved = self.referenced_file(slot, &label).or_else(|| {
                let trimmed = label.trim_end_matches(TRAILING);
                (trimmed != label)
                    .then(|| self.referenced_file(slot, trimmed))
                    .flatten()
            });
            if let Some(file) = resolved
                && !files.contains(&file)
                && files.len() < MAX_REFERENCES
            {
                files.push(file);
            }
        }
        if files.is_empty() {
            return None;
        }
        let mut out = format!("{text}\n\nReferenced workspace files:");
        for file in &files {
            out.push_str("\n- ");
            out.push_str(file);
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::labels;

    #[test]
    fn references_start_a_word_and_may_be_quoted() {
        assert_eq!(
            labels("see @src/main.rs, @\"design notes.md\" and mail@host @"),
            ["src/main.rs,", "design notes.md"]
        );
    }
}
#[cfg(test)]
mod debug_tests {
    #[test]
    fn debug_refs() {
        let (home, root) = (crate::agent::tests::tmp_dir(), crate::agent::tests::tmp_dir());
        let app = crate::app::App::for_test(home.path().into(), root.path().into(), true);
        std::fs::write(root.path().join("notes.md"), "plan").unwrap();
        let path = app.resolve_workspace_path(std::path::Path::new("notes.md"));
        eprintln!("root={:?} path={:?} label={:?} ctx={:?} spec_empty={} restricted={}", app.root, path, app.chat_file_label(&path), app.context_path(&path).map_err(|e| e.to_string()), app.workspace_spec.is_empty(), app.restricted);
    }
}
