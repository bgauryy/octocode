//! Admitting the query's path and workspace root: policy checks, directory
//! roots and the caller's spelling of the root.
use super::*;

pub(super) fn set_path(query: &mut LspSearchQuery, path: String) {
    macro_rules! assign {
        ($field:expr) => {
            if let Ok(value) = path.clone().try_into() {
                *$field = value;
            }
        };
    }
    match query {
        LspSearchQuery::AnchoredLocations(q) => assign!(&mut q.path),
        LspSearchQuery::AnchoredLocationsFiles(q) => assign!(&mut q.path),
        LspSearchQuery::AnchoredReferences(q) => assign!(&mut q.path),
        LspSearchQuery::AnchoredReferencesFiles(q) => assign!(&mut q.path),
        LspSearchQuery::AnchoredCallers(q) => assign!(&mut q.path),
        LspSearchQuery::AnchoredHierarchy(q) => assign!(&mut q.path),
        LspSearchQuery::AnchoredSubtypes(q) => assign!(&mut q.path),
        LspSearchQuery::AnchoredHover(q) => assign!(&mut q.path),
        LspSearchQuery::LspDocument(q) => assign!(&mut q.path),
        LspSearchQuery::LspWorkspace(q) => {
            if q.path.is_some()
                && let Ok(value) = path.clone().try_into()
            {
                q.path = Some(value);
            }
        }
    }
}

pub(super) fn set_workspace_root(query: &mut LspSearchQuery, root: String) {
    macro_rules! optional {
        ($field:expr) => {
            if let Ok(value) = root.clone().try_into() {
                *$field = Some(value);
            }
        };
    }
    match query {
        LspSearchQuery::AnchoredLocations(q) => optional!(&mut q.workspace_root),
        LspSearchQuery::AnchoredLocationsFiles(q) => optional!(&mut q.workspace_root),
        LspSearchQuery::AnchoredReferences(q) => optional!(&mut q.workspace_root),
        LspSearchQuery::AnchoredReferencesFiles(q) => optional!(&mut q.workspace_root),
        LspSearchQuery::AnchoredCallers(q) => optional!(&mut q.workspace_root),
        LspSearchQuery::AnchoredHierarchy(q) => optional!(&mut q.workspace_root),
        LspSearchQuery::AnchoredSubtypes(q) => optional!(&mut q.workspace_root),
        LspSearchQuery::AnchoredHover(q) => optional!(&mut q.workspace_root),
        LspSearchQuery::LspDocument(q) => optional!(&mut q.workspace_root),
        LspSearchQuery::LspWorkspace(q) => optional!(&mut q.workspace_root),
    }
}

/// Validate the anchor file (or, with no file, the workspace root) once
/// and name it and the workspace root by their canonical paths, so a
/// continuation that spells them relative to the workspace (or absolute)
/// replays the same snapshot. Returns the canonical request path.
pub(super) fn resolve_paths(
    query: &mut LspSearchQuery,
    paths: &PathPolicy,
    discovery: &octocode_engine::lsp::config::LspDiscoveryOptions,
) -> Result<String, LspFailure> {
    if let Some(root) = lsp_search_query::workspace_root(query)
        && let Ok(valid) = paths.validate(root)
    {
        set_workspace_root(query, valid.canonical.to_string_lossy().into_owned());
    }
    let path = match lsp_search_query::path(query) {
        Some(uri) => {
            let decoded = decode_uri_path(uri).map_err(LspFailure::invalid_query)?;
            if let Some(root) = directory_as_workspace_root(query, &decoded, paths, discovery) {
                return Ok(root);
            }
            let path = paths
                .validate_read(&decoded)
                .map_err(LspFailure::path_denied)?
                .canonical
                .to_string_lossy()
                .into_owned();
            set_path(query, path.clone());
            // A root that does not hold the file roots the server in another
            // project: its answer would silently miss this one's importers.
            if let Some(root) = lsp_search_query::workspace_root(query)
                && Path::new(root).is_absolute()
                && !Path::new(&path).starts_with(root)
            {
                return Err(LspFailure::invalid_query(format!(
                    "workspaceRoot {root} does not contain path {path}; pass the project root above the file, or omit workspaceRoot to infer it."
                )));
            }
            path
        }
        // A workspace search names neither: it runs from the workspace root.
        None => paths
            .validate(lsp_search_query::workspace_root(query).unwrap_or("."))
            .map_err(LspFailure::path_denied)?
            .canonical
            .to_string_lossy()
            .into_owned(),
    };
    Ok(path)
}

/// A `workspaceSymbol` `path` naming an authorized directory is read as
/// its `workspaceRoot` (a workspace-wide search has no anchor file):
/// the query keeps the directory and searches from it.
pub(super) fn directory_as_workspace_root(
    query: &mut LspSearchQuery,
    decoded: &str,
    paths: &PathPolicy,
    discovery: &octocode_engine::lsp::config::LspDiscoveryOptions,
) -> Option<String> {
    if lsp_search_query::op(query) != Op::WorkspaceSymbol {
        return None;
    }
    let directory = paths
        .validate(decoded)
        .ok()
        .filter(|valid| valid.canonical.is_dir())?
        .canonical
        .to_string_lossy()
        .into_owned();
    if lsp_search_query::workspace_root(query).is_none() {
        // A source directory (`src`) is searched from its project root,
        // where the server finds tsconfig.json, Cargo.toml, and the like: the
        // root a call on the file it routes by runs from, when its files and
        // not its own markers choose the language (a folder of scripts in
        // another language's project).
        use octocode_engine::lsp::config::{directory_representative, workspace_root_languages};
        // A folder of several member projects (`packages`) is searched from
        // the workspace that lists them, so every member is covered, not the
        // one project its first file belongs to.
        let workspace = octocode_engine::lsp::workspace::project_root_of_dir(Path::new(&directory))
            .filter(|root| {
                octocode_engine::lsp::config::member_projects_under(
                    &directory,
                    &root.to_string_lossy(),
                )
                .len()
                    > 1
            });
        let by_files = workspace_root_languages(&directory)
            .is_empty()
            .then(|| directory_representative(&directory, &directory))
            .flatten()
            .filter(|_| workspace.is_none());
        let project = match by_files {
            Some(file) => octocode_engine::lsp::config::workspace_root_for_file(&file, discovery)
                .ok()
                .map(std::path::PathBuf::from),
            None => workspace.or_else(|| {
                octocode_engine::lsp::workspace::project_root_of_dir(Path::new(&directory))
            }),
        };
        let root = project
            .as_deref()
            .and_then(rust_workspace_of)
            .into_iter()
            .chain(project.clone())
            .filter_map(|root| paths.validate(&root).ok())
            .find(|valid| valid.canonical.is_dir())
            .map_or_else(
                || directory.clone(),
                |valid| valid.canonical.to_string_lossy().into_owned(),
            );
        set_workspace_root(query, root);
    }
    set_path(query, directory.clone());
    Some(directory)
}

/// The Cargo workspace above `project`: one rust-analyzer analyzes every member,
/// so a member crate names the root a Rust file in it does and shares that
/// server. `None` outside a workspace, or when `project` or the workspace would
/// select another language's server.
fn rust_workspace_of(project: &Path) -> Option<std::path::PathBuf> {
    let selects_rust = |root: &Path| {
        octocode_engine::lsp::config::workspace_root_languages(&root.to_string_lossy()).first()
            == Some(&".rs")
    };
    if !selects_rust(project) {
        return None;
    }
    octocode_engine::lsp::workspace::cargo_workspace_root(project).filter(|root| selects_rust(root))
}

/// The directory an anchor stands in, whose ancestors a server searches for
/// its project: the anchor itself when it is a directory, else its parent.
pub(super) fn anchor_dir(anchor: &Path) -> &Path {
    if anchor.is_dir() {
        anchor
    } else {
        anchor.parent().unwrap_or(anchor)
    }
}
