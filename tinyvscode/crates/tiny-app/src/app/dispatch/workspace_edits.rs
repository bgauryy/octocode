//! Workspace text edits enforce editor limits and report every failed file.
use crate::app::{App, Msg};
use crate::editor::fileops::confined;
use crate::editor::files::{MAX_EDITOR_BYTES, MAX_EDITOR_BYTES_USIZE};
use anyhow::{Result, ensure};
use std::{io::Read, path::Path, time::Instant};
use tiny_core::lsp::TextEdit;

impl App {
    pub(crate) fn apply_workspace_edit(&mut self, edit: tiny_core::lsp::WorkspaceEdit) {
        self.apply_workspace_edit_reply(edit, None);
    }
    pub(crate) fn apply_server_workspace_edit(
        &mut self,
        edit: tiny_core::lsp::WorkspaceEdit,
        reply: tiny_core::lsp::ServerReply,
    ) {
        self.apply_workspace_edit_reply(edit, Some(reply));
    }
    fn apply_workspace_edit_reply(
        &mut self,
        edit: tiny_core::lsp::WorkspaceEdit,
        reply: Option<tiny_core::lsp::ServerReply>,
    ) {
        if self.restricted {
            self.notify("Trust this folder before applying workspace edits", true);
            return;
        }
        if edit.has_unsupported_resource_ops {
            self.notify(
                "Refused workspace edit containing unsupported file create/rename/delete operations",
                true,
            );
            return;
        }
        let mut validated = Vec::with_capacity(edit.changes.len());
        for (target, edits) in edit.changes {
            let Some((root, restricted)) = self.owning_root(&target) else {
                self.notify(
                    format!("Refused edit outside workspace roots: {}", target.display()),
                    true,
                );
                return;
            };
            if restricted {
                self.notify("Refused edit inside untrusted workspace root", true);
                return;
            }
            let rel = target.strip_prefix(root).unwrap_or(&target);
            let Ok(safe) = confined(root, rel) else {
                self.notify(
                    format!("Refused symlink/traversal edit path: {}", target.display()),
                    true,
                );
                return;
            };
            validated.push((root.to_owned(), safe, edits));
        }
        // Open tabs change in memory and save after the pause as usual; the files no tab has
        // open are read and written on a worker.
        let now = Instant::now();
        let mut open = 0usize;
        let mut closed = Vec::new();
        let mut errors = Vec::new();
        for (root, safe_path, edits) in validated {
            let tab = super::super::tabs::editor_mut(&mut self.tabs, &safe_path);
            if let Some(ed) = tab {
                match bounded_edits(&ed.text, &edits) {
                    Ok(updated) => {
                        ed.text = updated;
                        ed.changed(now);
                        open += 1;
                    }
                    Err(error) => errors.push(format!("{}: {error}", safe_path.display())),
                }
            } else {
                closed.push((root, safe_path, edits));
            }
        }
        self.spawn(move || {
            let mut written = 0;
            for (root, path, edits) in closed {
                match edit_closed(&root, &path, &edits) {
                    Ok(()) => written += 1,
                    Err(error) => errors.push(format!("{}: {error:#}", path.display())),
                }
            }
            match reply {
                Some(reply) => Msg::LspEditApplied {
                    reply,
                    files: open + written,
                    errors,
                },
                None => Msg::EditsApplied {
                    files: open + written,
                    errors,
                },
            }
        });
    }
}

fn bounded_edits(source: &str, edits: &[TextEdit]) -> Result<String> {
    let updated = tiny_core::lsp::apply_text_edits(source, edits);
    ensure!(
        updated.len() <= MAX_EDITOR_BYTES_USIZE,
        "Edit exceeds the editable-text size limit"
    );
    Ok(updated)
}

fn edit_closed(root: &Path, path: &Path, edits: &[TextEdit]) -> Result<()> {
    check_source(root, path)?;
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_EDITOR_BYTES + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= MAX_EDITOR_BYTES_USIZE,
        "File exceeds the editable-text size limit"
    );
    let source = String::from_utf8(bytes)?;
    let updated = bounded_edits(&source, edits)?;
    tiny_core::fs::save::write_file_checked(path, updated.as_bytes(), || {
        check_source(root, path)?;
        let mut current = Vec::new();
        std::fs::File::open(path)?
            .take(MAX_EDITOR_BYTES + 1)
            .read_to_end(&mut current)?;
        ensure!(
            current == source.as_bytes(),
            "Source changed while preparing workspace edit"
        );
        Ok(())
    })
}

fn check_source(root: &Path, path: &Path) -> Result<()> {
    confined(root, path.strip_prefix(root)?)?;
    ensure!(
        std::fs::symlink_metadata(path)?.file_type().is_file(),
        "Source is no longer a regular file"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_cannot_grow_an_editor_past_its_cap() {
        let edit = TextEdit {
            range: tiny_core::lsp::Range::default(),
            new_text: "x".into(),
        };
        assert!(bounded_edits(&"a".repeat(MAX_EDITOR_BYTES_USIZE), &[edit]).is_err());
    }

    #[test]
    fn failed_closed_edits_preserve_original_file() {
        let base =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../.octocode/tmp/tiny-leftovers");
        std::fs::create_dir_all(&base).unwrap();
        let dir = tempfile::tempdir_in(base).unwrap();
        let path = dir.path().join("source.rs");
        std::fs::write(&path, "original").unwrap();
        let edit = TextEdit {
            range: tiny_core::lsp::Range::default(),
            new_text: "x".repeat(MAX_EDITOR_BYTES_USIZE),
        };
        assert!(edit_closed(dir.path(), &path, &[edit]).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "original");
    }
}
