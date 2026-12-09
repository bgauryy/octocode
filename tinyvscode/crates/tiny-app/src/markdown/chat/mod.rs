//! Navigation and media in an agent conversation belong to the chat's workspace.
use crate::app::Action;
use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use tiny_core::fs::roots::{ResolvedPath, WorkspaceRoots};

mod links;
pub(crate) use links::link_widgets;
mod pictures;
pub(crate) use pictures::{Picture, Thumbnail};

#[derive(Clone)]
pub(crate) enum Folder {
    Workspace(Arc<RwLock<WorkspaceRoots>>),
    Worktree(PathBuf),
}

pub(crate) struct ChatContent {
    pub folder: Folder,
    pub clicked: Option<String>,
}

impl Folder {
    fn snapshot(&self) -> WorkspaceRoots {
        match self {
            Self::Workspace(roots) => roots
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone(),
            Self::Worktree(root) => WorkspaceRoots::single(root, Vec::new()),
        }
    }

    fn file(&self, href: &str) -> Result<(ResolvedPath, Option<u32>)> {
        let (path, fragment) = href
            .split_once('#')
            .map_or((href, None), |(p, frag)| (p, Some(frag)));
        let (path, suffix) = tiny_core::codec::split_line(path);
        let line = match fragment {
            Some(frag) => Some(
                frag.strip_prefix('L')
                    .and_then(|s| s.split('-').next())
                    .and_then(|s| s.parse::<u32>().ok())
                    .filter(|l| *l > 0)
                    .context("Unknown file position")?,
            ),
            None => suffix,
        };
        ensure!(
            !path.starts_with("//") && !path.contains('\\') && !path.is_empty(),
            "Unsupported chat link"
        );
        let decoded = if path.starts_with("file://") {
            tiny_core::lsp::path_of(path).context("Invalid file link")?
        } else {
            let text = tiny_core::codec::percent_decode_utf8(path)?;
            ensure!(
                !text.contains(['\0', '\\']) && !text.starts_with("//"),
                "Invalid file path"
            );
            let path = Path::new(&text);
            ensure!(
                path.is_absolute() || !text.split('/').next().unwrap_or("").contains(':'),
                "Unsupported chat link"
            );
            path.to_owned()
        };
        let roots = self.snapshot();
        let shown = if decoded.is_absolute() {
            roots
                .relative_shown(&decoded)
                .context("This link is outside the chat workspace")?
        } else {
            decoded
                .strip_prefix(".")
                .unwrap_or(&decoded)
                .to_string_lossy()
                .into_owned()
        };
        tiny_core::agent::paths::check_relative(&shown)?;
        let resolved = roots.resolve(&shown)?;
        // Refuse a symbolic link in the last component too; the capability names an actual file.
        ensure!(
            std::fs::symlink_metadata(&resolved.full)?.is_file(),
            "This link requires a regular workspace file"
        );
        Ok((resolved, line))
    }

    pub(crate) fn action(&self, href: &str) -> Result<Action> {
        ensure!(!href.chars().any(char::is_control), "Invalid chat link");
        if href.to_ascii_lowercase().starts_with("https://")
            || href.to_ascii_lowercase().starts_with("http://")
        {
            let valid = tiny_core::codec::validate_web_href(href)?;
            return Ok(Action::OpenBrowser(valid));
        }
        let (path, line) = self.file(href)?;
        Ok(match line {
            Some(l) => Action::OpenFileAt(path.full, l),
            None => Action::OpenFile(path.full),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn links_open_only_web_or_regular_files_in_the_chat_workspace() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let file = root.join("review notes.rs");
        std::fs::write(&file, "\n\nproof").unwrap();
        let scope = Folder::Worktree(root);
        for href in [
            "review%20notes.rs#L3-L6".to_owned(),
            format!("{}:3", file.display()),
            format!("{}#L3", tiny_core::lsp::uri(&file)),
        ] {
            assert!(matches!(scope.action(&href).unwrap(),Action::OpenFileAt(p,3) if p==file));
        }
        assert!(matches!(
            scope.action("https://example.invalid/docs").unwrap(),
            Action::OpenBrowser(_)
        ));
        for href in [
            "javascript:alert(1)",
            "data:image/png;base64,AA",
            "../outside",
            "/etc/passwd",
            "/%2e%2e/file",
            "//example.invalid",
            "file://example.invalid/etc/passwd",
            "https://sensitive@example.invalid",
        ] {
            assert!(scope.action(href).is_err(), "{href}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&file, temp.path().join("symlink")).unwrap();
            assert!(scope.action("symlink").is_err());
        }
    }
}
