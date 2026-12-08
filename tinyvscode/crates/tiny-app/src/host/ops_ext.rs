//! Storage, scoped config, `net.fetch`, UI form/panel, and terminal `tiny.call` operations.

use std::path::{Component, Path};

use serde_json::{Value, json};
use tiny_config::PluginScope;
use tiny_plugin::Permission;
use tiny_plugin::net::{NetRequest, fetch_checked_in};

use super::AppHost;
use super::forms::wrap_plugin_form_html;
use super::ops::{err_resp, ok_data, ok_empty};
use crate::app::Msg;

pub(super) fn op_storage(host: &AppHost, op: &str, req: &Value) -> String {
    let Some(store) = host.store.as_deref() else {
        return err_resp("unavailable", "state store is unavailable");
    };
    let scope = match req.get("scope").and_then(Value::as_str).unwrap_or("global") {
        "workspace" => PluginScope::Workspace(&host.root),
        "global" => PluginScope::Global,
        other => return err_resp("invalid_args", format!("unknown storage scope `{other}`")),
    };
    match op {
        "storage.get" => {
            let Some(key) = req.get("key").and_then(Value::as_str) else {
                return err_resp("invalid_args", "`storage.get` requires `key`");
            };
            match store.plugin_get_scoped(&host.plugin, scope, key) {
                Ok(Some(bytes)) => {
                    let val = String::from_utf8_lossy(&bytes).into_owned();
                    ok_data(json!({ "value": val }))
                }
                Ok(None) => ok_data(json!({ "value": Value::Null })),
                Err(err) => err_resp("storage_error", err),
            }
        }
        "storage.set" => {
            let (Some(key), Some(val)) = (
                req.get("key").and_then(Value::as_str),
                req.get("value").and_then(Value::as_str),
            ) else {
                return err_resp(
                    "invalid_args",
                    "`storage.set` requires `key` and string `value`",
                );
            };
            match store.plugin_set_scoped(&host.plugin, scope, key, val.as_bytes()) {
                Ok(()) => ok_empty(),
                Err(err) => err_resp("quota_exceeded", err),
            }
        }
        "storage.delete" => {
            let Some(key) = req.get("key").and_then(Value::as_str) else {
                return err_resp("invalid_args", "`storage.delete` requires `key`");
            };
            match store.plugin_delete_scoped(&host.plugin, scope, key) {
                Ok(deleted) => ok_data(json!({ "deleted": deleted })),
                Err(err) => err_resp("storage_error", err),
            }
        }
        _ => {
            let prefix = req.get("prefix").and_then(Value::as_str).unwrap_or("");
            match store.plugin_list_scoped(&host.plugin, scope, prefix) {
                Ok(keys) => ok_data(json!({ "keys": keys })),
                Err(err) => err_resp("storage_error", err),
            }
        }
    }
}

pub(super) fn op_config_get(host: &AppHost, req: &Value) -> String {
    let Some(key) = req.get("key").and_then(Value::as_str) else {
        return err_resp("invalid_args", "`config.get` requires `key`");
    };
    let Ok(cfg) = host.config.read() else {
        return ok_data(json!({ "value": Value::Null }));
    };
    if let Some(val) = cfg.plugins.plugin_setting(&host.plugin, key) {
        return ok_data(json!({ "value": val }));
    }
    let scoped_secret = format!("{}.{key}", host.plugin);
    if let Some(secret) = cfg.keys.get(&scoped_secret) {
        return ok_data(json!({ "value": secret }));
    }
    ok_data(json!({ "value": Value::Null }))
}

pub(super) fn op_net_fetch(host: &AppHost, req_json: &str) -> String {
    let net_req: NetRequest = match serde_json::from_str(req_json) {
        Ok(r) => r,
        Err(err) => return err_resp("invalid_args", err),
    };
    let block_exfiltration =
        host.restricted && host.permissions.contains(&Permission::ReadWorkspace);
    match fetch_checked_in(
        &net_req,
        &host.host_permissions,
        block_exfiltration,
        Some(&host.scratch_dir),
        Some(&host.cancel),
    ) {
        Ok(resp) => ok_data(serde_json::to_value(resp).unwrap_or_else(|_| json!({}))),
        Err(err) => err_resp("net_error", err),
    }
}

pub(super) fn op_ui_open_form(host: &AppHost, req: &Value) -> String {
    let Some(rel) = req.get("path").and_then(Value::as_str) else {
        return err_resp("invalid_args", "`ui.open_form` requires `path`");
    };
    let Some(dir) = &host.dir else {
        return err_resp("unavailable", "plugin has no package directory");
    };
    let rel_path = Path::new(rel);
    if !rel_path
        .components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return err_resp(
            "confined_path",
            "form path must stay inside plugin directory",
        );
    }
    let Ok(real_dir) = dir.canonicalize() else {
        return err_resp("io_error", "could not resolve plugin directory");
    };
    let Ok(full) = dir.join(rel_path).canonicalize() else {
        return err_resp("not_found", format!("form `{rel}` not found"));
    };
    if !full.starts_with(&real_dir) {
        return err_resp("confined_path", "form symlink escapes plugin directory");
    }
    let Ok(raw_html) = std::fs::read_to_string(&full) else {
        return err_resp("io_error", format!("could not read `{rel}`"));
    };
    let title = req
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or(&host.plugin)
        .to_owned();
    let html = wrap_plugin_form_html(&raw_html);
    if host
        .tx
        .send(Msg::PluginOpenForm {
            plugin: host.plugin.clone(),
            title,
            html,
        })
        .is_ok()
    {
        host.ctx.request_repaint();
    }
    ok_empty()
}

pub(super) fn op_ui_open_panel(host: &AppHost, req: &Value) -> String {
    let view = req
        .get("view")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    if host
        .tx
        .send(Msg::PluginShowPanel {
            plugin: host.plugin.clone(),
            view,
        })
        .is_ok()
    {
        host.ctx.request_repaint();
    }
    ok_empty()
}

pub(super) fn op_ui_refresh_view(host: &AppHost, req: &Value) -> String {
    let view = req
        .get("view")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    if host
        .tx
        .send(Msg::PluginRefreshView {
            plugin: host.plugin.clone(),
            view,
        })
        .is_ok()
    {
        host.ctx.request_repaint();
    }
    ok_empty()
}

pub(super) fn op_terminal_propose(host: &mut AppHost, req: &Value) -> String {
    let Some(command) = req.get("command").and_then(Value::as_str) else {
        return err_resp("invalid_args", "`terminal.propose` requires `command`");
    };
    tiny_plugin::Host::run_in_terminal(host, command);
    ok_empty()
}
