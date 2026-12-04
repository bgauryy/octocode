//! Git tree and Contents entries as listing entries, and the typed failures of a path that is not a listable directory.
use super::*;

/// A ref that did not resolve names the ref, like ghGetFileContent does.
pub(in crate::gh_structure) fn missing_ref(
    error: ProviderError,
    owner: &str,
    repo: &str,
    reference: &str,
) -> ProviderError {
    if error.reason != Some(ProviderErrorReason::RefNotFound) {
        return error;
    }
    let mut missing = ProviderError::new(
        ProviderErrorKind::NotFound,
        format!("Branch, tag, or SHA not found for {owner}/{repo}: \"{reference}\""),
    )
    .with_reason(ProviderErrorReason::RefNotFound);
    missing.status = error.status;
    missing
}

/// A tree listing of a path that is not a directory, typed for its repair: a
/// file or a symlink ([`ProviderErrorReason::PathIsFile`]) is read (a read
/// follows a symlink to its file), and a submodule
/// ([`ProviderErrorReason::Submodule`]) leads to its own repository.
pub(in crate::gh_structure) fn not_a_directory(path: &str, kind: &str) -> ProviderError {
    let (kind, reason) = match kind {
        "blob" | "file" => ("a file", Some(ProviderErrorReason::PathIsFile)),
        "symlink" => ("a symlink", Some(ProviderErrorReason::PathIsFile)),
        "commit" | "submodule" => ("a git submodule", Some(ProviderErrorReason::Submodule)),
        _ => ("an unsupported entry", None),
    };
    let error = ProviderError::new(
        ProviderErrorKind::Validation,
        format!("Path \"{path}\" is {kind}, not a directory"),
    );
    match reason {
        Some(reason) => error.with_reason(reason),
        None => error,
    }
}

pub(in crate::gh_structure) fn traversal_from_git_tree(
    tree: octocode_github::TreeResponse,
    listing: &Listing<'_>,
) -> Traversal {
    let (root, max_depth) = (listing.root, listing.max_depth);
    let prefix = if root.is_empty() {
        String::new()
    } else {
        format!("{root}/")
    };
    let mut traversal = Traversal::default();
    for entry in tree.tree {
        let relative = if root.is_empty() {
            entry.path.clone()
        } else if entry.path == root {
            continue;
        } else if let Some(stripped) = entry.path.strip_prefix(&prefix) {
            stripped.to_owned()
        } else {
            continue;
        };
        let depth = relative.split('/').filter(|part| !part.is_empty()).count();
        if depth == 0 {
            continue;
        }
        let path = if root.is_empty() {
            relative
        } else {
            format!("{root}/{relative}")
        };
        let kind = match git_kind(&entry) {
            "blob" => EntryKind::File,
            "tree" => EntryKind::Dir,
            "symlink" => EntryKind::Link,
            // Past the depth, nothing is listed or named.
            _ if depth > max_depth => continue,
            other => {
                note_unlisted(&mut traversal, &path, other);
                continue;
            }
        };
        let entry = TreeEntry {
            oid: file_oid(kind, entry.sha.as_deref()),
            path,
            kind,
            size: entry.size,
        };
        // Past the depth, an entry only counts under the folder above it.
        if depth > max_depth {
            traversal.deeper.push(entry);
        } else {
            traversal.entries.push(entry);
        }
    }
    traversal
}

/// The blob id of a listed file or link; a directory's id names a tree,
/// never a blob.
pub(in crate::gh_structure) fn file_oid(kind: EntryKind, sha: Option<&str>) -> Option<String> {
    sha.filter(|_| kind != EntryKind::Dir).map(str::to_owned)
}

/// A git tree entry's type, with a `blob` of the symlink mode (`120000`)
/// typed `symlink`: a link is listed as a link, never read as a file. Only
/// the mode tells them apart: a Contents listing types a link to a file
/// `file`.
pub(super) fn git_kind(entry: &octocode_github::TreeEntry) -> &str {
    if entry.kind == "blob" && entry.mode.as_deref() == Some("120000") {
        "symlink"
    } else {
        &entry.kind
    }
}

/// A submodule has no listable content: name it by its repository-relative
/// `path` instead of dropping it silently.
pub(super) fn note_unlisted(traversal: &mut Traversal, path: &str, kind: &str) {
    if !matches!(kind, "submodule" | "commit") {
        return;
    }
    traversal
        .omitted
        .entry("submodule".to_owned())
        .or_default()
        .insert(path.to_owned());
}

/// The entry kind [`note_unlisted`] names: the listing's own type, or a
/// submodule the listing types `file`.
pub(super) fn unlisted_kind(entry: &ContentsEntry) -> &str {
    if entry.is_submodule() {
        "submodule"
    } else {
        &entry.kind
    }
}

pub(in crate::gh_structure) fn entry_kind(entry: &ContentsEntry) -> Option<EntryKind> {
    if entry.is_submodule() {
        return None;
    }
    match entry.kind.as_str() {
        "file" => Some(EntryKind::File),
        "dir" => Some(EntryKind::Dir),
        "symlink" => Some(EntryKind::Link),
        _ => None,
    }
}
