//! `wasmi` host import linker (`tiny.call`, `tiny.log`, and legacy `api = 2..4` imports).

use std::collections::VecDeque;

use anyhow::Result;
use serde_json::json;
use wasmi::{Caller, Engine, Linker, Module};

use crate::running::{HostState, wasm_error};
use crate::{Host, MAX_LOG_LINE_CHARS, MAX_LOG_LINES, MAX_OUTPUT_BYTES, Permission};

/// Allocates `bytes.len()` in plugin linear memory via `tiny_alloc` and returns `(ptr << 32) | len`.
pub(crate) fn give(caller: &mut Caller<'_, HostState>, bytes: Option<Vec<u8>>) -> i64 {
    let Some(bytes) = bytes.filter(|b| b.len() <= MAX_OUTPUT_BYTES) else {
        return -1;
    };
    let handed = (|| {
        let alloc_len = i32::try_from(bytes.len()).ok()?;
        let byte_count = u32::try_from(bytes.len()).ok()?;
        let memory = match caller.data().memory {
            Some(mem) => mem,
            None => caller.get_export("memory")?.into_memory()?,
        };
        let ptr = if let Some(alloc) = caller.data().alloc {
            alloc.call(&mut *caller, alloc_len).ok()?
        } else {
            let alloc = caller
                .get_export("tiny_alloc")?
                .into_func()?
                .typed::<i32, i32>(&*caller)
                .ok()?;
            alloc.call(&mut *caller, alloc_len).ok()?
        };
        let offset = usize::try_from(ptr.cast_unsigned()).ok()?;
        memory.write(&mut *caller, offset, &bytes).ok()?;
        let packed = (u64::from(ptr.cast_unsigned()) << 32) | u64::from(byte_count);
        Some(packed.cast_signed())
    })();
    handed.unwrap_or(-1)
}

fn take(caller: &Caller<'_, HostState>, ptr: i32, len: i32) -> Option<Vec<u8>> {
    let memory = match caller.data().memory {
        Some(mem) => mem,
        None => caller.get_export("memory")?.into_memory()?,
    };
    let len = usize::try_from(len.cast_unsigned()).ok()?;
    if len > MAX_OUTPUT_BYTES {
        return None;
    }
    let offset = usize::try_from(ptr.cast_unsigned()).ok()?;
    let mut buffer = vec![0u8; len];
    memory.read(caller, offset, &mut buffer).ok()?;
    Some(buffer)
}

fn take_text(caller: &Caller<'_, HostState>, ptr: i32, len: i32) -> Option<String> {
    String::from_utf8(take(caller, ptr, len)?).ok()
}

fn push_log_line(log: &mut VecDeque<String>, text: &str) {
    if log.len() == MAX_LOG_LINES {
        log.pop_front();
    }
    log.push_back(text.chars().take(MAX_LOG_LINE_CHARS).collect());
}

fn dispatch_tiny_call(caller: &mut Caller<'_, HostState>, op: &str, req_json: &str) -> String {
    let Some(allowed_any) = Permission::of_call_op(op) else {
        return json!({
            "ok": false,
            "error": {
                "code": "unknown_op",
                "message": format!("unknown host operation `{op}`")
            }
        })
        .to_string();
    };
    if !allowed_any.is_empty()
        && !allowed_any
            .iter()
            .any(|p| caller.data().permissions.contains(p))
    {
        let needed = allowed_any[0].name();
        return json!({
            "ok": false,
            "error": {
                "code": "permission_denied",
                "message": format!("operation `{op}` requires permission `{needed}`")
            }
        })
        .to_string();
    }
    if op == "log" {
        let msg = serde_json::from_str::<serde_json::Value>(req_json)
            .ok()
            .and_then(|v| {
                v.get("message")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| req_json.to_owned());
        push_log_line(&mut caller.data_mut().log, &msg);
        return r#"{"ok":true}"#.to_owned();
    }
    caller.data_mut().host.call(op, req_json)
}

pub(crate) fn linker(engine: &Engine) -> Result<Linker<HostState>> {
    let mut linker = Linker::<HostState>::new(engine);
    linker
        .func_wrap(
            "tiny",
            "log",
            |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| {
                if let Some(text) = take_text(&caller, ptr, len) {
                    push_log_line(&mut caller.data_mut().log, &text);
                }
            },
        )
        .map_err(wasm_error)?;
    linker
        .func_wrap(
            "tiny",
            "call",
            |mut caller: Caller<'_, HostState>,
             op_ptr: i32,
             op_len: i32,
             json_ptr: i32,
             json_len: i32|
             -> i64 {
                let (Some(op), Some(req)) = (
                    take_text(&caller, op_ptr, op_len),
                    take_text(&caller, json_ptr, json_len),
                ) else {
                    return -1;
                };
                let resp = dispatch_tiny_call(&mut caller, &op, &req);
                let bytes = if resp.len() > MAX_OUTPUT_BYTES {
                    json!({
                        "ok": false,
                        "error": {
                            "code": "too_large",
                            "message": format!(
                                "operation `{op}` response ({} bytes) exceeds {MAX_OUTPUT_BYTES} bytes",
                                resp.len()
                            )
                        }
                    })
                    .to_string()
                    .into_bytes()
                } else {
                    resp.into_bytes()
                };
                give(&mut caller, Some(bytes))
            },
        )
        .map_err(wasm_error)?;
    link_legacy_imports(&mut linker)?;
    Ok(linker)
}

fn link_legacy_imports(linker: &mut Linker<HostState>) -> Result<()> {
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

pub(crate) fn validate_wasm_imports(
    wasm: &[u8],
    permissions: &[Permission],
) -> Result<(Engine, Module)> {
    let mut config = wasmi::Config::default();
    config.consume_fuel(true);
    config.compilation_mode(wasmi::CompilationMode::LazyTranslation);
    let engine = Engine::new(&config);
    let module = Module::new(&engine, wasm).map_err(wasm_error)?;
    for import in module.imports() {
        if import.module() != "tiny" {
            anyhow::bail!(
                "the plugin imports `{}.{}`; only the `tiny` functions exist",
                import.module(),
                import.name()
            );
        }
        if let Some(needed) = Permission::of_import(import.name())
            && !permissions.contains(&needed)
        {
            anyhow::bail!(
                "the plugin imports `{}` without the `{}` permission",
                import.name(),
                needed.name()
            );
        }
    }
    Ok((engine, module))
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
