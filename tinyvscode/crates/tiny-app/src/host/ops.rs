//! Unified `tiny.call(op, req_json)` dispatcher for `manifest_version = 1` plugins.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::ops_ext::{
    op_config_get, op_net_fetch, op_storage, op_terminal_propose, op_ui_open_form,
    op_ui_open_panel, op_ui_refresh_view,
};
use super::ops_ui::{HostUiCall, RawPluginDiagnostic, ask_ui};
use super::{AppHost, inside};
use crate::app::Msg;

pub(super) fn ok_data(data: Value) -> String {
    let mut map = serde_json::Map::with_capacity(2);
    map.insert("ok".to_owned(), Value::Bool(true));
    map.insert("data".to_owned(), data);
    Value::Object(map).to_string()
}

pub(super) fn ok_empty() -> String {
    r#"{"ok":true}"#.to_owned()
}

pub(super) fn err_resp(code: &str, message: impl std::fmt::Display) -> String {
    json!({ "ok": false, "error": { "code": code, "message": message.to_string() } }).to_string()
}

/// Dispatches a capability-checked `tiny.call(op, req_json)` against `host`.
pub fn dispatch_call(host: &mut AppHost, op: &str, req_json: &str) -> String {
    let req: Value = if req_json.trim().is_empty() {
        json!({})
    } else {
        match serde_json::from_str(req_json) {
            Ok(v) => v,
            Err(err) => return err_resp("invalid_json", err),
        }
    };
    match op {
        "fs.read" => op_fs_read(host, &req),
        "fs.list" => op_fs_list(host, &req),
        "editor.active" | "editor.selection" => op_editor_active(host),
        "editor.read" => op_editor_read(host, &req),
        "editor.apply_edit" => op_editor_apply_edit(host, &req),
        "editor.open" => op_editor_open(host, &req),
        "editor.set_diagnostics" => op_set_diagnostics(host, &req),
        "editor.clear_diagnostics" => op_clear_diagnostics(host, &req),
        "git.status" => op_git_status(host),
        "git.diff" => op_git_diff(host, &req),
        "storage.get" | "storage.set" | "storage.delete" | "storage.list" => {
            op_storage(host, op, &req)
        }
        "config.get" => op_config_get(host, &req),
        "net.fetch" => op_net_fetch(host, req_json),
        "ui.notify" => {
            if tiny_plugin::Host::notify(host, req_json) {
                ok_empty()
            } else {
                err_resp("invalid_notification", "notification rejected by host")
            }
        }
        "ui.open_form" => op_ui_open_form(host, &req),
        "ui.open_panel" => op_ui_open_panel(host, &req),
        "ui.refresh_view" => op_ui_refresh_view(host, &req),
        "terminal.propose" => op_terminal_propose(host, &req),
        _ => err_resp("unknown_op", format!("unsupported operation `{op}`")),
    }
}

fn op_fs_read(host: &AppHost, req: &Value) -> String {
    let Some(path) = req.get("path").and_then(Value::as_str) else {
        return err_resp("invalid_args", "`fs.read` requires `path`");
    };
    let Some(full) = inside(&host.root, path) else {
        return err_resp(
            "confined_path",
            format!("`{path}` is missing or outside the workspace"),
        );
    };
    let Ok(meta) = std::fs::metadata(&full) else {
        return err_resp("io_error", format!("could not stat `{path}`"));
    };
    if meta.len() > tiny_plugin::MAX_OUTPUT_BYTES as u64 {
        return err_resp("too_large", format!("`{path}` exceeds 4 MiB"));
    }
    match std::fs::read_to_string(&full) {
        Ok(text) => ok_data(json!({ "path": path, "text": text })),
        Err(err) => err_resp("io_error", err),
    }
}

fn op_fs_list(host: &AppHost, req: &Value) -> String {
    const MAX_LIST_PAGE: usize = 5000;
    let prefix = req.get("prefix").and_then(Value::as_str).unwrap_or("");
    let after = req.get("after").and_then(Value::as_str);
    let limit = req
        .get("limit")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .map_or(MAX_LIST_PAGE, |n| n.clamp(1, MAX_LIST_PAGE));
    let excludes = host
        .config
        .read()
        .map(|c| c.exclude_globs.clone())
        .unwrap_or_default();
    let files_res = host.repo.as_ref().map_or_else(
        || tiny_search::files_filtered(&host.root, &excludes),
        tiny_git::Repo::files,
    );
    match files_res {
        Ok(paths) => {
            let mut matched: Vec<String> = paths
                .into_iter()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .filter(|p| prefix.is_empty() || p.starts_with(prefix))
                .collect();
            matched.sort();
            matched.dedup();
            let total_matched = matched.len();
            let slice = match after {
                Some(cursor) => {
                    let start = matched.partition_point(|item| item.as_str() <= cursor);
                    &matched[start..]
                }
                None => matched.as_slice(),
            };
            let truncated = slice.len() > limit;
            let list: Vec<String> = slice.iter().take(limit).cloned().collect();
            let next_after = truncated.then(|| list.last().cloned()).flatten();
            ok_data(json!({
                "files": list,
                "truncated": truncated,
                "next_after": next_after,
                "total_matched": total_matched,
            }))
        }
        Err(err) => err_resp("io_error", err),
    }
}

fn op_editor_active(host: &AppHost) -> String {
    match ask_ui(&host.tx, &host.ctx, |reply| HostUiCall::ActiveEditor {
        reply,
    }) {
        Some(Some(snap)) => ok_data(json!({
            "path": snap.path,
            "language": snap.language,
            "dirty": snap.dirty,
            "revision": snap.revision,
            "cursor": snap.cursor_char,
        })),
        Some(None) => ok_data(json!({ "path": Value::Null })),
        None => err_resp("timeout", "window did not answer in time"),
    }
}

fn op_editor_read(host: &AppHost, req: &Value) -> String {
    let Some(path) = req.get("path").and_then(Value::as_str) else {
        return err_resp("invalid_args", "`editor.read` requires `path`");
    };
    if crate::editor::fileops::confined(&host.root, Path::new(path)).is_err() {
        return err_resp(
            "confined_path",
            format!("`{path}` is outside the workspace"),
        );
    }
    if let Some(open_res) = ask_ui(&host.tx, &host.ctx, |reply| HostUiCall::ReadEditor {
        relative: PathBuf::from(path),
        reply,
    }) {
        match open_res {
            Ok(Some(snap)) => {
                return ok_data(json!({
                    "path": path,
                    "text": snap.text,
                    "dirty": snap.dirty,
                    "revision": snap.revision,
                }));
            }
            Ok(None) => {}
            Err((code, msg)) => return err_resp(code, msg),
        }
    }
    let Some(full) = inside(&host.root, path) else {
        return err_resp("not_found", format!("`{path}` was not found"));
    };
    let max_bytes = u64::try_from(tiny_plugin::MAX_OUTPUT_BYTES - 1024).unwrap_or(u64::MAX);
    match std::fs::metadata(&full) {
        Ok(meta) if meta.len() > max_bytes => {
            return err_resp(
                "too_large",
                format!(
                    "`{path}` is {} bytes; `editor.read` supports at most {} bytes",
                    meta.len(),
                    tiny_plugin::MAX_OUTPUT_BYTES
                ),
            );
        }
        Ok(_) => {}
        Err(err) => return err_resp("io_error", err),
    }
    match std::fs::read_to_string(&full) {
        Ok(text) => ok_data(json!({
            "path": path,
            "text": text,
            "dirty": false,
            "revision": 0,
        })),
        Err(err) => err_resp("io_error", err),
    }
}

fn op_editor_apply_edit(host: &AppHost, req: &Value) -> String {
    let Some(path) = req.get("path").and_then(Value::as_str) else {
        return err_resp("invalid_args", "`editor.apply_edit` requires `path`");
    };
    let Some(replacement) = req
        .get("replacement")
        .or_else(|| req.get("text"))
        .and_then(Value::as_str)
    else {
        return err_resp(
            "invalid_args",
            "`editor.apply_edit` requires `replacement` or `text`",
        );
    };
    if crate::editor::fileops::confined(&host.root, Path::new(path)).is_err() {
        return err_resp(
            "confined_path",
            format!("`{path}` is outside the workspace"),
        );
    }
    let expected_revision = req.get("expected_revision").and_then(Value::as_u64);
    let start_char = req
        .get("start_char")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok());
    let end_char = req
        .get("end_char")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok());
    let asked = ask_ui(&host.tx, &host.ctx, |reply| HostUiCall::ApplyEdit {
        relative: PathBuf::from(path),
        expected_revision,
        start_char,
        end_char,
        replacement: replacement.to_owned(),
        reply,
    });
    match asked {
        Some(Ok(rev)) => ok_data(json!({ "revision": rev })),
        Some(Err((code, msg))) => err_resp(code, msg),
        None => err_resp("timeout", "window did not answer in time"),
    }
}

fn op_editor_open(host: &AppHost, req: &Value) -> String {
    let Some(path) = req.get("path").and_then(Value::as_str) else {
        return err_resp("invalid_args", "`editor.open` requires `path`");
    };
    let Some(full) = inside(&host.root, path) else {
        return err_resp(
            "confined_path",
            format!("`{path}` is missing or outside the workspace"),
        );
    };
    let line = req
        .get("line")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok());
    if host
        .tx
        .send(Msg::PluginOpenFile { path: full, line })
        .is_ok()
    {
        host.ctx.request_repaint();
    }
    ok_empty()
}

fn op_set_diagnostics(host: &AppHost, req: &Value) -> String {
    let Some(path) = req.get("path").and_then(Value::as_str) else {
        return err_resp("invalid_args", "`editor.set_diagnostics` requires `path`");
    };
    let Some(full) = inside(&host.root, path) else {
        return err_resp(
            "confined_path",
            format!("`{path}` is missing or outside the workspace"),
        );
    };
    let Some(raw_val) = req.get("diagnostics") else {
        return err_resp(
            "invalid_args",
            "`editor.set_diagnostics` requires a `diagnostics` array (use `editor.clear_diagnostics` to clear)",
        );
    };
    let raw_items = match serde_json::from_value::<Vec<RawPluginDiagnostic>>(raw_val.clone()) {
        Ok(list) => list,
        Err(err) => return err_resp("invalid_args", err),
    };
    let diagnostics = raw_items
        .into_iter()
        .map(RawPluginDiagnostic::into_lsp)
        .collect();
    if host
        .tx
        .send(Msg::PluginDiagnostics {
            plugin: host.plugin.clone(),
            path: Some(full),
            diagnostics,
        })
        .is_ok()
    {
        host.ctx.request_repaint();
    }
    ok_empty()
}

fn op_clear_diagnostics(host: &AppHost, req: &Value) -> String {
    let path = match req.get("path").and_then(Value::as_str) {
        Some(rel) => inside(&host.root, rel),
        None => None,
    };
    if host
        .tx
        .send(Msg::PluginDiagnostics {
            plugin: host.plugin.clone(),
            path,
            diagnostics: Vec::new(),
        })
        .is_ok()
    {
        host.ctx.request_repaint();
    }
    ok_empty()
}

fn op_git_status(host: &AppHost) -> String {
    let Some(status) = host.repo.as_ref().and_then(|r| r.status().ok()) else {
        return ok_data(json!({ "branch": Value::Null, "staged": [], "changed": [] }));
    };
    let staged: Vec<Value> = status
        .staged()
        .map(|c| json!({ "path": c.path.to_string_lossy(), "status": c.letter(true).to_string() }))
        .collect();
    let changed: Vec<Value> = status
        .unstaged()
        .map(|c| json!({ "path": c.path.to_string_lossy(), "status": c.letter(false).to_string() }))
        .collect();
    ok_data(json!({
        "branch": status.branch,
        "ahead": status.ahead,
        "behind": status.behind,
        "staged": staged,
        "changed": changed,
    }))
}

fn op_git_diff(host: &mut AppHost, req: &Value) -> String {
    let Some(path) = req.get("path").and_then(Value::as_str) else {
        return err_resp("invalid_args", "`git.diff` requires `path`");
    };
    let staged = req.get("staged").and_then(Value::as_bool).unwrap_or(false);
    let diff_patch = tiny_plugin::Host::diff(host, path, staged);
    ok_data(json!({ "path": path, "staged": staged, "patch": diff_patch }))
}
