//! Legacy `api = 2..4` host imports and fallback `default_host_call` for [`super`].

use anyhow::Result;
use serde_json::json;
use wasmi::{Caller, Linker};

use super::{give, take, take_text};
use crate::Host;
use crate::running::{HostState, wasm_error};

pub(super) fn link_legacy_imports(linker: &mut Linker<HostState>) -> Result<()> {
    linker
        .func_wrap("tiny", "changes", |mut caller: Caller<'_, HostState>| {
            let changes = caller.data_mut().host.changes();
            give(&mut caller, Some(changes.into_bytes()))
        })
        .map_err(wasm_error)?;
    linker
        .func_wrap(
            "tiny",
            "read_file",
            |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| {
                let bytes = take_text(&caller, ptr, len)
                    .and_then(|path| caller.data_mut().host.read_file(&path));
                give(&mut caller, bytes)
            },
        )
        .map_err(wasm_error)?;
    linker
        .func_wrap(
            "tiny",
            "diff",
            |mut caller: Caller<'_, HostState>, ptr: i32, len: i32, staged: i32| {
                let diff = take_text(&caller, ptr, len)
                    .and_then(|path| caller.data_mut().host.diff(&path, staged != 0));
                give(&mut caller, diff.map(String::into_bytes))
            },
        )
        .map_err(wasm_error)?;
    linker
        .func_wrap("tiny", "selection", |mut caller: Caller<'_, HostState>| {
            let selected = caller.data().selection.clone();
            give(&mut caller, selected.map(String::into_bytes))
        })
        .map_err(wasm_error)?;
    linker
        .func_wrap(
            "tiny",
            "storage_get",
            |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| {
                let value = take_text(&caller, ptr, len)
                    .and_then(|key| caller.data_mut().host.storage_get(&key));
                give(&mut caller, value)
            },
        )
        .map_err(wasm_error)?;
    linker
        .func_wrap(
            "tiny",
            "storage_set",
            |mut caller: Caller<'_, HostState>, kptr: i32, klen: i32, vptr: i32, vlen: i32| {
                let stored = match (take_text(&caller, kptr, klen), take(&caller, vptr, vlen)) {
                    (Some(key), Some(value)) => caller.data_mut().host.storage_set(&key, &value),
                    _ => false,
                };
                i32::from(stored)
            },
        )
        .map_err(wasm_error)?;
    linker
        .func_wrap(
            "tiny",
            "run_in_terminal",
            |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| {
                if let Some(command) = take_text(&caller, ptr, len) {
                    caller.data_mut().host.run_in_terminal(&command);
                }
            },
        )
        .map_err(wasm_error)?;
    linker
        .func_wrap(
            "tiny",
            "notify",
            |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| -> i64 {
                let posted = take_text(&caller, ptr, len)
                    .is_some_and(|json| caller.data_mut().host.notify(&json));
                if posted { 1 } else { -1 }
            },
        )
        .map_err(wasm_error)?;
    Ok(())
}

pub(crate) fn default_host_call(
    host: &mut (impl Host + ?Sized),
    op: &str,
    req_json: &str,
) -> String {
    let parsed: serde_json::Value = serde_json::from_str(req_json).unwrap_or_default();
    match op {
        "fs.read" => {
            let path = parsed
                .get("path")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            match host.read_file(path) {
                Some(bytes) => {
                    json!({ "ok": true, "text": String::from_utf8_lossy(&bytes) }).to_string()
                }
                None => r#"{"ok":false,"code":"not_found"}"#.to_owned(),
            }
        }
        "git.diff" => {
            let rel_path = parsed
                .get("path")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            let staged = parsed
                .get("staged")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            match host.diff(rel_path, staged) {
                Some(diff_text) => json!({ "ok": true, "patch": diff_text }).to_string(),
                None => r#"{"ok":false,"code":"not_found"}"#.to_owned(),
            }
        }
        "storage.get" => {
            let key = parsed
                .get("key")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            let value = host
                .storage_get(key)
                .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
            json!({ "ok": true, "value": value }).to_string()
        }
        "storage.set" => {
            let key = parsed
                .get("key")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            let val_bytes = serde_json::to_vec(&parsed.get("value").cloned().unwrap_or_default())
                .unwrap_or_default();
            json!({ "ok": host.storage_set(key, &val_bytes) }).to_string()
        }
        "ui.notify" => json!({ "ok": host.notify(req_json) }).to_string(),
        "terminal.propose" => {
            if let Some(cmd) = parsed.get("command").and_then(serde_json::Value::as_str) {
                host.run_in_terminal(cmd);
                r#"{"ok":true,"queued":true}"#.to_owned()
            } else {
                r#"{"ok":false,"code":"invalid_request"}"#.to_owned()
            }
        }
        _ => json!({ "ok": false, "code": "unsupported", "op": op }).to_string(),
    }
}
