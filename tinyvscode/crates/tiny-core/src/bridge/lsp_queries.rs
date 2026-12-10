//! Typed `LSP` request dispatch (`send_lsp_request`, `send_workspace_symbols`) and diagnostic
//! page formatting shared by desktop (`tiny-app`) and `--headless` (`tiny-core`) workspaces.

use std::path::Path;
use std::sync::mpsc::Sender;

use anyhow::Result;
use serde_json::{Value, json};
use tiny_agent::window::{DiagnosticsQuery, LspAction, LspQuery};
use tiny_lsp::{Diagnostic, InlayHintKind, Location, NavTarget, Position, Range, Server, Severity};

use super::roots::WorkspaceRoots;

pub fn send_lsp_request(
    server: &mut Server,
    path: &Path,
    query: &LspQuery,
    tx: &Sender<Result<Value>>,
) {
    let pos = Position {
        line: u32::try_from(query.line.unwrap_or(1))
            .unwrap_or(u32::MAX)
            .saturating_sub(1),
        character: u32::try_from(query.column.unwrap_or(1))
            .unwrap_or(u32::MAX)
            .saturating_sub(1),
    };
    let (limit, reply) = (query.limit, tx.clone());
    let sent = match query.action {
        LspAction::Hover => server.hover(path, pos, move |res| {
            let _ = reply.send(
                res.map(|opt| opt.map_or(Value::Null, |h| json!({ "contents": h.markdown }))),
            );
        }),
        LspAction::Definition => server.definition_with(path, pos, move |res| {
            let _ = reply.send(res.map(|opt| opt.as_ref().map_or(Value::Null, loc_json)));
        }),
        LspAction::TypeDefinition => {
            send_nav(server, NavTarget::TypeDefinition, path, pos, limit, reply)
        }
        LspAction::Implementation => {
            send_nav(server, NavTarget::Implementation, path, pos, limit, reply)
        }
        LspAction::Declaration => send_nav(server, NavTarget::Declaration, path, pos, limit, reply),
        LspAction::References => server.references(path, pos, move |res| {
            let _ = reply.send(
                res.map(|locs| json!(locs.iter().take(limit).map(loc_json).collect::<Vec<_>>())),
            );
        }),
        LspAction::DocumentSymbols => server.document_symbols(path, move |res| {
            let _ = reply.send(res.map(|syms| {
                json!(
                    syms.into_iter()
                        .take(limit)
                        .map(|s| json!({ "name": s.name, "kind": s.kind, "line": s.line }))
                        .collect::<Vec<_>>()
                )
            }));
        }),
        LspAction::InlayHints => send_inlays(server, path, pos.line, limit, reply),
        LspAction::Rename | LspAction::Formatting | LspAction::CodeActions => {
            super::lsp_refactor::preview(server, path, pos, query, reply)
        }
        LspAction::Symbols => unreachable!("handled before document dispatch"),
    };
    if let Err(err) = sent {
        let _ = tx.send(Err(err));
    }
}

fn send_nav(
    server: &mut Server,
    target: NavTarget,
    path: &Path,
    pos: Position,
    limit: usize,
    reply: Sender<Result<Value>>,
) -> Result<tiny_lsp::RequestId> {
    server.navigate(target, path, pos, move |res| {
        let _ = reply
            .send(res.map(|locs| json!(locs.iter().take(limit).map(loc_json).collect::<Vec<_>>())));
    })
}

fn send_inlays(
    server: &mut Server,
    path: &Path,
    start_line: u32,
    limit: usize,
    reply: Sender<Result<Value>>,
) -> Result<tiny_lsp::RequestId> {
    let span = u32::try_from(limit).unwrap_or(500);
    let range = Range {
        start: Position {
            line: start_line,
            character: 0,
        },
        end: Position {
            line: start_line.saturating_add(span),
            character: u32::MAX,
        },
    };
    server.inlay_hints(path, range, move |res| {
        let _ = reply.send(res.map(|hints| {
            json!(
                hints
                    .into_iter()
                    .take(limit)
                    .map(|h| {
                        let kind = match h.kind {
                            InlayHintKind::Type => "type",
                            InlayHintKind::Parameter => "parameter",
                            InlayHintKind::Other => "other",
                        };
                        json!({
                            "line": h.position.line.saturating_add(1),
                            "column": h.position.character.saturating_add(1),
                            "label": h.label,
                            "kind": kind,
                        })
                    })
                    .collect::<Vec<_>>()
            )
        }));
    })
}

pub fn send_workspace_symbols(
    server: &mut Server,
    query: &LspQuery,
    tx: Sender<Result<Value>>,
) -> Result<tiny_lsp::RequestId> {
    let limit = query.limit;
    server.workspace_symbols(query.query.as_deref().unwrap_or(""), move |res| {
        let _ = tx.send(res.map(|items| {
            let arr: Vec<Value> = items
                .into_iter()
                .take(limit)
                .map(|s| {
                    json!({
                        "name": s.name, "kind": s.kind, "containerName": s.container_name,
                        "path": s.path.to_string_lossy(), "line": s.line, "column": s.column,
                    })
                })
                .collect();
            json!(arr)
        }));
    })
}

pub fn format_diagnostics_page<'a>(
    roots: &WorkspaceRoots,
    entries: impl Iterator<Item = (&'a Path, Option<i32>, &'a [Diagnostic])>,
    target: Option<&Path>,
    query: &DiagnosticsQuery,
    status: &str,
    running: &[String],
) -> Value {
    let mut items = Vec::new();
    for (path, version, list) in entries {
        if target.is_some_and(|only| path != only) {
            continue;
        }
        let Some(rel) = roots.relative_shown(path) else {
            continue;
        };
        for diag in list {
            let sev = match diag.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
                Severity::Information => "info",
                Severity::Hint => "hint",
            };
            if query.severity.as_deref().is_some_and(|f| sev != f) {
                continue;
            }
            items.push(json!({
                "path": rel, "line": diag.line, "column": diag.column,
                "endLine": diag.end_line, "endColumn": diag.end_column,
                "severity": sev, "message": diag.message, "version": version,
            }));
        }
    }
    let total = items.len();
    let start = query.offset.min(total);
    let end = start.saturating_add(query.limit).min(total);
    let page: Vec<Value> = items.into_iter().skip(start).take(end - start).collect();
    let mut out = json!({
        "diagnostics": page, "total": total, "serverStatus": status, "runningServers": running,
    });
    if end < total {
        out["nextOffset"] = json!(end);
    }
    out
}

fn loc_json(loc: &Location) -> Value {
    json!({ "path": loc.path.to_string_lossy(), "line": loc.line, "column": loc.column })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_diagnostics_page_preserves_schema_and_pagination() {
        let dir = tempfile::TempDir::new().unwrap();
        let roots = WorkspaceRoots::from_single(dir.path(), false).unwrap();
        let file = dir.path().join("src/lib.rs");
        let diags = vec![
            Diagnostic {
                line: 1,
                column: 2,
                end_line: 1,
                end_column: 5,
                severity: Severity::Error,
                message: "e1".into(),
            },
            Diagnostic {
                line: 2,
                column: 1,
                end_line: 2,
                end_column: 3,
                severity: Severity::Warning,
                message: "w1".into(),
            },
        ];
        let query = DiagnosticsQuery {
            path: None,
            severity: None,
            offset: 0,
            limit: 1,
            wait_for_diagnostics_ms: 0,
        };
        let running = vec!["rust-analyzer".to_owned()];
        let page = format_diagnostics_page(
            &roots,
            std::iter::once((file.as_path(), Some(3), diags.as_slice())),
            None,
            &query,
            "running",
            &running,
        );
        assert_eq!(page["total"], 2);
        assert_eq!(page["serverStatus"], "running");
        assert_eq!(page["runningServers"], json!(["rust-analyzer"]));
        assert_eq!(page["nextOffset"], 1);
        assert_eq!(page["diagnostics"].as_array().unwrap().len(), 1);
        assert_eq!(page["diagnostics"][0]["version"], 3);
        assert_eq!(page["diagnostics"][0]["severity"], "error");
    }
}
