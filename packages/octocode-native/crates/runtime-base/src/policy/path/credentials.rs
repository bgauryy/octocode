//! The unconditional denylist shared by local paths and repository file names.
use super::PathPolicy;
use crate::policy::discovery::{
    EntryKind, is_sensitive_path, is_sensitive_repository_file, repository_path,
};
use std::path::Path;

impl PathPolicy {
    /// The unconditional credential denylist, evaluated on an absolute,
    /// lexically normalized path. Reads also check the canonical target, so
    /// an alias or symlink cannot grant access to a withheld file.
    pub fn withholds(&self, path: &Path, kind: EntryKind) -> bool {
        let absolute = if path.is_absolute() {
            std::borrow::Cow::Borrowed(path)
        } else {
            std::borrow::Cow::Owned(
                self.workspace_root
                    .as_deref()
                    .unwrap_or(Path::new("/"))
                    .join(path),
            )
        };
        is_sensitive_path(&octocode_engine::text::lexical(&absolute), kind)
    }

    /// Apply the same denylist to a repository-rooted file, before fetching.
    pub fn withholds_repository_file(&self, path: &str) -> bool {
        self.withholds(&repository_path(path), EntryKind::File)
    }

    /// Whether this policy withholds the text of a repository file by any of
    /// the names that identify it: its own `path`, the `previous` path of a
    /// rename, and the `link_target` a symlink resolves to. This is the one
    /// decision for every place file text enters a response or the disk (a
    /// read, a search row, a patch, a link target, a saved answer).
    pub fn withheld_text(
        &self,
        path: &str,
        previous: Option<&str>,
        link_target: Option<&str>,
    ) -> bool {
        withheld_names(path, previous, link_target, |name| {
            self.withholds_repository_file(name)
        })
    }
}

/// The same denylist without a local path policy: repository text kept on
/// disk or handled by a caller the runtime gave no local policy.
pub fn withheld_text_by_default(
    path: &str,
    previous: Option<&str>,
    link_target: Option<&str>,
) -> bool {
    withheld_names(path, previous, link_target, is_sensitive_repository_file)
}

fn withheld_names(
    path: &str,
    previous: Option<&str>,
    link_target: Option<&str>,
    withholds: impl Fn(&str) -> bool,
) -> bool {
    std::iter::once(path)
        .chain(previous)
        .chain(link_target)
        .any(withholds)
}

#[cfg(test)]
mod tests;
