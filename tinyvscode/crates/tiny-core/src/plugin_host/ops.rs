//! Unified `tiny.call(op, req_json)` dispatcher for `manifest_version = 1` plugins.

use std::borrow::Cow;
use std::path::Path;

use serde_json::{Value, json};
use tiny_git::Repo;
use tiny_plugin::{Host, MAX_OUTPUT_BYTES};
use tiny_search::files_filtered;

use super::app_host::{AppHost, inside};
use super::ops_ext::{
    op_config_get, op_net_fetch, op_storage, op_terminal_propose, op_ui_open_form,
    op_ui_open_panel, op_ui_refresh_view,
};
use super::ui_port::RawPluginDiagnostic;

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
            if Host::notify(host, req_json) {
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
    if meta.len() > MAX_OUTPUT_BYTES as u64 {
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
    let files_res = host
        .repo
        .as_ref()
        .map_or_else(|| files_filtered(&host.root, &excludes), Repo::files);
    match files_res {
        Ok(paths) => {
            let mut total_matched = 0usize;
            let mut candidates = Vec::new();
            for p in paths {
                let cow = p.to_string_lossy();
                let norm: Cow<'_, str> = if cow.contains('\\') {
                    Cow::Owned(cow.replace('\\', "/"))
                } else {
                    cow
                };
                if !prefix.is_empty() && !norm.starts_with(prefix) {
                    continue;
                }
                total_matched += 1;
                if after.is_some_and(|cursor| norm.as_ref() <= cursor) {
                    continue;
                }
                candidates.push(norm.into_owned());
            }
            let truncated = candidates.len() > limit;
            if truncated {
                candidates.select_nth_unstable(limit);
                candidates.truncate(limit);
            }
            candidates.sort_unstable();
            let next_after = truncated.then(|| candidates.last().cloned()).flatten();
            ok_data(json!({
                "files": candidates,
                "truncated": truncated,
                "next_after": next_after,
                "total_matched": total_matched,
            }))
        }
        Err(err) => err_resp("io_error", err),
    }
}

fn op_editor_active(host: &AppHost) -> String {
    match host.ui.editor_active() {
        Ok(data) => ok_data(data),
        Err((code, msg)) => err_resp(code, msg),
    }
}

fn op_editor_read(host: &AppHost, req: &Value) -> String {
    let Some(path) = req.get("path").and_then(Value::as_str) else {
        return err_resp("invalid_args", "`editor.read` requires `path`");
    };
    if crate::fs::confined(&host.root, Path::new(path)).is_err() {
        return err_resp(
            "confined_path",
            format!("`{path}` is outside the workspace"),
        );
    }
    let start_line = req
        .get("start_line")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok());
    let max_lines = req
        .get("max_lines")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok());
    match host.ui.editor_read(Some(path), start_line, max_lines) {
        Ok(val) if !val.is_null() => return ok_data(val),
        Ok(_) | Err(("unavailable" | "not_open" | "timeout", _)) => {}
        Err((code, msg)) => return err_resp(code, msg),
    }
    let Some(full) = inside(&host.root, path) else {
        return err_resp("not_found", format!("`{path}` was not found"));
    };
    let max_bytes = u64::try_from(MAX_OUTPUT_BYTES - 1024).unwrap_or(u64::MAX);
    match std::fs::metadata(&full) {
        Ok(meta) if meta.len() > max_bytes => {
            return err_resp(
                "too_large",
                format!(
                    "`{path}` is {} bytes; `editor.read` supports at most {MAX_OUTPUT_BYTES} bytes",
                    meta.len(),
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
    if req
        .get("replacement")
        .or_else(|| req.get("text"))
        .and_then(Value::as_str)
        .is_none()
    {
        return err_resp(
            "invalid_args",
            "`editor.apply_edit` requires `replacement` or `text`",
        );
    }
    if crate::fs::confined(&host.root, Path::new(path)).is_err() {
        return err_resp(
            "confined_path",
            format!("`{path}` is outside the workspace"),
        );
    }
    match host.ui.editor_apply_edit(req) {
        Ok(data) => ok_data(data),
        Err((code, msg)) => err_resp(code, msg),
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
    match host.ui.open_file(full, line) {
        Ok(()) => ok_empty(),
        Err(msg) => err_resp("unavailable", msg),
    }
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
    match host.ui.set_diagnostics(&host.plugin, full, raw_items) {
        Ok(()) => ok_empty(),
        Err(msg) => err_resp("unavailable", msg),
    }
}

fn op_clear_diagnostics(host: &AppHost, req: &Value) -> String {
    let path = match req.get("path").and_then(Value::as_str) {
        Some(rel) => inside(&host.root, rel),
        None => None,
    };
    match host.ui.clear_diagnostics(&host.plugin, path) {
        Ok(()) => ok_empty(),
        Err(msg) => err_resp("unavailable", msg),
    }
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
    let diff_patch = Host::diff(host, path, staged);
    if let Some(patch) = &diff_patch
        && patch.len() > MAX_OUTPUT_BYTES - 1024
    {
        return err_resp("too_large", format!("diff for `{path}` exceeds 4 MiB"));
    }
    ok_data(json!({ "path": path, "staged": staged, "patch": diff_patch }))
}
