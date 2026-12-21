//! Snapshot health: diagnostics, unlinked imports, staleness and the
//! re-ingest call.
use super::*;
use crate::ast_graph::build_scope::BuildScope;
use octocode_contract_types::{GraphBuildQuery, GraphUnlinkedImport};
use octocode_runtime_base::response::result::Continuation;

pub(super) fn diagnostics(g: &Graph, filter: Option<&str>) -> Page {
    let rows =
        g.t.diagnostics
            .iter()
            .filter(|diag| g.key_in_scope(g.t.str(diag.file)))
            .filter(|diag| {
                filter.is_none_or(|f| g.t.str(diag.code) == f || g.t.str(diag.file).starts_with(f))
            })
            .map(|diag| {
                let mut row = json!({
                    "path": g.t.str(diag.file),
                    "code": g.t.str(diag.code),
                    "message": g.t.str(diag.message),
                });
                if diag.line != NONE {
                    row["line"] = json!(diag.line);
                }
                if diag.target != NONE {
                    row["target"] = json!(g.key(diag.target));
                }
                if diag.import_kind != NONE {
                    let kind = g.t.str(diag.import_kind);
                    row["importKind"] = json!(kind);
                    if let Some(load) = crate::ast_graph::edges::load(kind).name() {
                        row["load"] = json!(load);
                    }
                }
                row
            })
            .collect::<Vec<_>>();
    Page {
        total: rows.len(),
        rows,
        start: 0,
    }
}

/// The unlinked path imports that name `file` (see the ingest's
/// `unlinked-path-import` diagnostics): importers no edge records.
pub(super) fn unlinked_path_imports(g: &Graph, file: u32) -> Vec<GraphUnlinkedImport> {
    g.t.diagnostics
        .iter()
        .filter(|diag| {
            diag.target == file && g.t.str(diag.code) == DiagnosticCode::UnlinkedPathImport.as_str()
        })
        .map(|diag| GraphUnlinkedImport {
            path: g.t.str(diag.file).to_owned(),
            line: i64::from(diag.line),
            message: g.t.str(diag.message).to_owned(),
        })
        .collect()
}

/// The related graphBuild call that rebuilds the snapshot of `manifest`
/// with its own scan options: its root (workspace-relative), excluded
/// directories, parser globs and walk scope (`scan.walk`).
pub(super) fn reingest_call(manifest: &Value) -> Option<Value> {
    let scan = &manifest["scan"];
    let root = manifest
        .get("fileScope")
        .unwrap_or(&manifest["root"])
        .as_str()
        .unwrap_or_default();
    let path = manifest["workspace"]
        .as_str()
        .and_then(|workspace| Path::new(root).strip_prefix(workspace).ok())
        .map(|relative| relative.to_string_lossy().into_owned())
        .map_or_else(
            || root.to_owned(),
            |relative| {
                if relative.is_empty() {
                    ".".to_owned()
                } else {
                    relative
                }
            },
        );
    let mut row = json!({"path": path});
    BuildScope::of_manifest(scan).write_row(&mut row);
    let build: GraphBuildQuery = typed_row(row)?;
    Some(Continuation::related_query(build).build())
}

/// What changed under the snapshot's root since ingest: sources edited,
/// removed or added, and linking configs (manifests, tsconfig, ...) edited,
/// removed or added; the same check an ingest runs before reusing it.
pub(super) fn stale(g: &Graph, paths: &PathPolicy) -> (Map<String, Value>, Page) {
    let root = PathBuf::from(g.manifest["root"].as_str().unwrap_or_default());
    let freshness = super::super::snapshot_changes(paths, &root, &g.t, &g.manifest, false);
    let rows = freshness
        .changes
        .into_iter()
        .filter(|change| g.key_in_scope(&change.file))
        .map(|change| {
            let mut row = json!({"path": change.file, "status": change.status});
            if change.config {
                row["config"] = json!(true);
            }
            row
        })
        .collect::<Vec<_>>();
    let mut extra = Map::new();
    let analysis_current = super::super::analysis_current(&g.manifest);
    extra.insert("analysisCurrent".into(), json!(analysis_current));
    let checked =
        g.t.digests
            .iter()
            .filter(|(file, _)| g.key_in_scope(g.t.str(*file)))
            .count();
    extra.insert("checked".into(), json!(checked));
    let fresh = rows.is_empty() && analysis_current;
    extra.insert("fresh".into(), json!(fresh));
    if !fresh && let Some(call) = reingest_call(&g.manifest) {
        extra.insert("reingest".into(), call);
    }
    (
        extra,
        Page {
            total: rows.len(),
            rows,
            start: 0,
        },
    )
}
