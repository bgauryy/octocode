//! `wasmi` host import linker (`tiny.call`, `tiny.log`, and legacy `api = 2..4` imports).

mod legacy;

use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};

use anyhow::Result;
use serde_json::json;
use sha2::{Digest as _, Sha256};
use wasmi::{Caller, Engine, Linker, Module};

pub(crate) use self::legacy::default_host_call;
use self::legacy::link_legacy_imports;
use crate::running::{HostState, wasm_error};
use crate::{MAX_LOG_LINE_CHARS, MAX_LOG_LINES, MAX_OUTPUT_BYTES, Permission};

const PLUGIN_MODULE_CACHE_CAP: usize = 16;
const MAX_RETAINED_SCRATCH_BYTES: usize = 64 << 10;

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

fn borrow_guest_str<'a>(caller: &'a Caller<'_, HostState>, ptr: i32, len: i32) -> Option<&'a str> {
    let memory = match caller.data().memory {
        Some(mem) => mem,
        None => caller.get_export("memory")?.into_memory()?,
    };
    let len = usize::try_from(len.cast_unsigned()).ok()?;
    if len > MAX_OUTPUT_BYTES {
        return None;
    }
    let offset = usize::try_from(ptr.cast_unsigned()).ok()?;
    let end = offset.checked_add(len)?;
    let slice = memory.data(caller).get(offset..end)?;
    std::str::from_utf8(slice).ok()
}

pub(super) fn take(caller: &Caller<'_, HostState>, ptr: i32, len: i32) -> Option<Vec<u8>> {
    let memory = match caller.data().memory {
        Some(mem) => mem,
        None => caller.get_export("memory")?.into_memory()?,
    };
    let len = usize::try_from(len.cast_unsigned()).ok()?;
    if len > MAX_OUTPUT_BYTES {
        return None;
    }
    let offset = usize::try_from(ptr.cast_unsigned()).ok()?;
    let end = offset.checked_add(len)?;
    Some(memory.data(caller).get(offset..end)?.to_vec())
}

pub(super) fn take_text(caller: &Caller<'_, HostState>, ptr: i32, len: i32) -> Option<String> {
    borrow_guest_str(caller, ptr, len).map(str::to_owned)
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
                let line = borrow_guest_str(&caller, ptr, len)
                    .map(|text| text.chars().take(MAX_LOG_LINE_CHARS).collect::<String>());
                if let Some(truncated) = line {
                    let log = &mut caller.data_mut().log;
                    if log.len() == MAX_LOG_LINES {
                        log.pop_front();
                    }
                    log.push_back(truncated);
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
                let mut op = std::mem::take(&mut caller.data_mut().scratch_op);
                let mut req = std::mem::take(&mut caller.data_mut().scratch_req);
                op.clear();
                req.clear();
                let copied = (|| {
                    op.push_str(borrow_guest_str(&caller, op_ptr, op_len)?);
                    req.push_str(borrow_guest_str(&caller, json_ptr, json_len)?);
                    Some(())
                })();
                if copied.is_none() {
                    caller.data_mut().scratch_op = op;
                    caller.data_mut().scratch_req = req;
                    return -1;
                }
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
                if op.capacity() <= MAX_RETAINED_SCRATCH_BYTES {
                    caller.data_mut().scratch_op = op;
                }
                if req.capacity() <= MAX_RETAINED_SCRATCH_BYTES {
                    caller.data_mut().scratch_req = req;
                }
                give(&mut caller, Some(bytes))
            },
        )
        .map_err(wasm_error)?;
    link_legacy_imports(&mut linker)?;
    Ok(linker)
}

pub(crate) fn shared_engine_and_linker() -> Result<&'static (Engine, Linker<HostState>)> {
    static SHARED: OnceLock<Result<(Engine, Linker<HostState>), String>> = OnceLock::new();
    let init = SHARED.get_or_init(|| {
        let mut config = wasmi::Config::default();
        config.consume_fuel(true);
        config.compilation_mode(wasmi::CompilationMode::LazyTranslation);
        let engine = Engine::new(&config);
        let host_linker = linker(&engine).map_err(|e| e.to_string())?;
        Ok((engine, host_linker))
    });
    init.as_ref().map_err(|msg| anyhow::anyhow!("{msg}"))
}

type CachedModule = ([u8; 32], usize, Module);

fn compile_cached_module(engine: &Engine, wasm: &[u8]) -> Result<Module> {
    static CACHE: OnceLock<Mutex<VecDeque<CachedModule>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(VecDeque::with_capacity(PLUGIN_MODULE_CACHE_CAP)));
    let digest: [u8; 32] = Sha256::digest(wasm).into();
    let len = wasm.len();
    {
        let mut guard = cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(pos) = guard.iter().position(|(d, l, _)| *l == len && *d == digest)
            && let Some(entry) = guard.remove(pos)
        {
            let module = entry.2.clone();
            guard.push_back(entry);
            return Ok(module);
        }
    }
    let module = Module::new(engine, wasm).map_err(wasm_error)?;
    let mut guard = cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if guard.len() >= PLUGIN_MODULE_CACHE_CAP {
        guard.pop_front();
    }
    guard.push_back((digest, len, module.clone()));
    Ok(module)
}

pub(crate) fn validate_wasm_imports(wasm: &[u8], permissions: &[Permission]) -> Result<Module> {
    let (engine, _) = shared_engine_and_linker()?;
    let module = compile_cached_module(engine, wasm)?;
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
    Ok(module)
}
