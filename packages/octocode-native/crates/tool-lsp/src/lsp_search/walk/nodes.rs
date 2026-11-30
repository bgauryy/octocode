//! Node identity for one walk: canonical keys, walk order, authorization, and
//! TypeScript built-in lib declarations.

use crate::lsp_search::render::uri_to_path;
use crate::lsp_search::source::item_uri_is_authorized;
use octocode_runtime_base::policy::path::PathPolicy;
use serde_json::Value;
use std::collections::HashMap;

/// Whether a hierarchy node is declared in a TypeScript built-in lib file
/// (`…/typescript/lib/lib.<name>.d.ts`): language built-ins, not project or
/// dependency code.
pub(in crate::lsp_search) fn is_builtin_lib_declaration(node: &Value) -> bool {
    let Some(uri) = node.get("uri").and_then(Value::as_str) else {
        return false;
    };
    let Some((dir, file)) = uri.rsplit_once('/') else {
        return false;
    };
    dir.ends_with("/typescript/lib") && file.starts_with("lib.") && file.ends_with(".d.ts")
}

/// A built-in lib item's name, qualified by its container when the server
/// names one (`String.toUpperCase`).
pub(in crate::lsp_search) fn builtin_name(node: &Value) -> String {
    let name = node.get("name").and_then(Value::as_str).unwrap_or("?");
    match node
        .get("detail")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|detail| !detail.is_empty() && !detail.contains(char::is_whitespace))
    {
        Some(container) => format!("{container}.{name}"),
        None => name.to_owned(),
    }
}

/// Memoized node identity and authorization for one walk.
pub(in crate::lsp_search) struct NodeKeys<'a> {
    paths: &'a PathPolicy,
    canonical: HashMap<String, String>,
    authorized: HashMap<String, bool>,
}

impl<'a> NodeKeys<'a> {
    pub(in crate::lsp_search) fn new(paths: &'a PathPolicy) -> Self {
        Self {
            paths,
            canonical: HashMap::new(),
            authorized: HashMap::new(),
        }
    }

    /// `(canonical path, selectionRange start/end)`; `range` when the item
    /// has no selection range.
    pub(in crate::lsp_search) fn key(&mut self, node: &Value) -> String {
        let (path, [start_line, start_character, end_line, end_character]) = self.place(node);
        format!("{path}\u{0}{start_line}:{start_character}-{end_line}:{end_character}")
    }

    /// Walk order of a node: canonical path, anchor range, then name. A
    /// level admits results in this order, so which nodes fit under the
    /// caps never depends on the order the server listed them in.
    pub(super) fn order(&mut self, node: &Value) -> (String, [u64; 4], String) {
        let (path, range) = self.place(node);
        let name = node.get("name").and_then(Value::as_str).unwrap_or_default();
        (path, range, name.to_owned())
    }

    /// The canonical path of a node's file.
    pub(super) fn file(&mut self, node: &Value) -> String {
        self.place(node).0
    }

    /// The canonical path and anchor range (start line/character, end
    /// line/character) of a node.
    fn place(&mut self, node: &Value) -> (String, [u64; 4]) {
        let uri = node.get("uri").and_then(Value::as_str).unwrap_or_default();
        let path = self.canonical_path(uri).clone();
        let range = anchor_range(node);
        let point = |pointer: &str| {
            range
                .and_then(|range| range.pointer(pointer))
                .and_then(Value::as_u64)
                .unwrap_or(0)
        };
        (
            path,
            [
                point("/start/line"),
                point("/start/character"),
                point("/end/line"),
                point("/end/character"),
            ],
        )
    }

    /// Whether a hierarchy result may be listed: the read policy allows
    /// every file it names, and none is a dependency's. A package manager's
    /// `node_modules` lies inside the workspace root, so the policy alone
    /// would list `@types/node` declarations; a Rust or Python dependency
    /// outside the root is withheld, and a dependency inside it is withheld
    /// the same way. A workspace package linked under `node_modules` is
    /// judged by its real path.
    pub(super) fn authorized(&mut self, result: &Value) -> bool {
        let uri = result
            .pointer("/from/uri")
            .or_else(|| result.pointer("/to/uri"))
            .or_else(|| result.get("uri"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        if let Some(known) = self.authorized.get(&uri) {
            return *known;
        }
        let allowed = item_uri_is_authorized(result, self.paths) && !self.in_dependency(&uri);
        self.authorized.insert(uri, allowed);
        allowed
    }
}

impl NodeKeys<'_> {
    /// The memoized canonical path of the file at `uri` (its decoded path
    /// when it cannot be canonicalized).
    fn canonical_path(&mut self, uri: &str) -> &String {
        self.canonical.entry(uri.to_owned()).or_insert_with(|| {
            let decoded = uri_to_path(uri);
            std::fs::canonicalize(&decoded)
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or(decoded)
        })
    }

    /// Whether the file at `uri` lies under a `node_modules` directory by
    /// its canonical path.
    fn in_dependency(&mut self, uri: &str) -> bool {
        std::path::Path::new(self.canonical_path(uri).as_str())
            .components()
            .any(|part| part.as_os_str() == "node_modules")
    }
}

/// The LSP name anchor of a hierarchy node: its `selectionRange`, else its
/// whole `range`.
pub(super) fn anchor_range(node: &Value) -> Option<&Value> {
    node.get("selectionRange").or_else(|| node.get("range"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use octocode_runtime_base::policy::path::PathPolicyConfig;
    use serde_json::json;

    /// A result in a dependency directory is withheld although the read
    /// policy allows the file; a project file beside it is listed.
    #[test]
    fn a_node_modules_result_is_not_authorized() {
        let dir = tempfile::tempdir().expect("tempdir");
        let here = std::fs::canonicalize(dir.path()).expect("canonical");
        let dependency = here.join("node_modules/@types/node");
        std::fs::create_dir_all(&dependency).expect("dirs");
        std::fs::write(dependency.join("fs.d.ts"), "").expect("write");
        std::fs::write(here.join("a.ts"), "").expect("write");
        let paths = PathPolicy::new(PathPolicyConfig {
            workspace_root: Some(here.clone()),
            ..PathPolicyConfig::default()
        })
        .expect("path policy");
        let mut keys = NodeKeys::new(&paths);
        let result =
            |path: std::path::PathBuf| json!({"to": {"uri": format!("file://{}", path.display())}});
        assert!(keys.authorized(&result(here.join("a.ts"))));
        assert!(!keys.authorized(&result(here.join("node_modules/@types/node/fs.d.ts"))));
    }
}
