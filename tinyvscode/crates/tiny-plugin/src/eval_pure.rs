//! Pure zero-import `WebAssembly` compute sandbox (`eval_pure`).
//!
//! Executes untrusted `WebAssembly` modules with zero host imports, bounded memory (`64 MiB`),
//! bounded tables/instances, and a fixed `wasmi` fuel budget (`200M` instructions).

use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};

use anyhow::{Context, Result, anyhow, bail};
use sha2::{Digest as _, Sha256};
use wasmi::{
    CompilationMode, Engine, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder,
};

use crate::running::wasm_error;
use crate::{FUEL_PER_CALL, MAX_MEMORY_BYTES, MAX_OUTPUT_BYTES};

/// Maximum `WebAssembly` module size accepted by [`eval_pure`] (`2 MiB`).
pub const MAX_EVAL_WASM_BYTES: usize = 2 << 20;
const PURE_MODULE_CACHE_CAP: usize = 16;

const WASM_MAGIC: &[u8; 4] = b"\0asm";

type CachedPureModule = ([u8; 32], usize, Module);

struct PureRuntime {
    engine: Engine,
    linker: Linker<StoreLimits>,
    cache: Mutex<VecDeque<CachedPureModule>>,
}

fn pure_runtime() -> &'static PureRuntime {
    static RT: OnceLock<PureRuntime> = OnceLock::new();
    RT.get_or_init(|| {
        let mut config = wasmi::Config::default();
        config.consume_fuel(true);
        config.compilation_mode(CompilationMode::LazyTranslation);
        let engine = Engine::new(&config);
        let linker = Linker::<StoreLimits>::new(&engine);
        PureRuntime {
            engine,
            linker,
            cache: Mutex::new(VecDeque::with_capacity(PURE_MODULE_CACHE_CAP)),
        }
    })
}

fn load_pure_module(rt: &PureRuntime, wasm_bytes: &[u8]) -> Result<Module> {
    let digest: [u8; 32] = Sha256::digest(wasm_bytes).into();
    let len = wasm_bytes.len();
    {
        let mut guard = rt
            .cache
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
    let module = Module::new(&rt.engine, wasm_bytes).map_err(wasm_error)?;
    if let Some(imp) = module.imports().next() {
        bail!(
            "wasm_eval rejects modules with imports (`{}.{}`); only pure zero-import modules are permitted",
            imp.module(),
            imp.name()
        );
    }
    let mut guard = rt
        .cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if guard.len() >= PURE_MODULE_CACHE_CAP {
        guard.pop_front();
    }
    guard.push_back((digest, len, module.clone()));
    Ok(module)
}

fn validate_inputs(wasm_bytes: &[u8], input_json: &str) -> Result<()> {
    if wasm_bytes.is_empty() {
        bail!("wasm_eval requires non-empty WebAssembly bytes");
    }
    if wasm_bytes.len() > MAX_EVAL_WASM_BYTES {
        bail!(
            "wasm_eval module is {} bytes; maximum is {MAX_EVAL_WASM_BYTES} bytes",
            wasm_bytes.len()
        );
    }
    if wasm_bytes.get(..4) != Some(WASM_MAGIC.as_slice()) {
        bail!("wasm_eval requires a binary WebAssembly module (missing `\\0asm` magic)");
    }
    if input_json.len() > MAX_OUTPUT_BYTES {
        bail!(
            "wasm_eval input is {} bytes; maximum is {MAX_OUTPUT_BYTES} bytes",
            input_json.len()
        );
    }
    Ok(())
}

fn unpack_output(memory: Memory, store: &Store<StoreLimits>, packed: i64) -> Result<String> {
    if packed == -1 {
        bail!("wasm_eval module returned an error sentinel (-1)");
    }
    let packed_u64 = packed.cast_unsigned();
    let out_ptr = usize::try_from(packed_u64 >> 32)
        .map_err(|_| anyhow!("wasm_eval output pointer out of range"))?;
    let out_len = usize::try_from(packed_u64 & 0xffff_ffff)
        .map_err(|_| anyhow!("wasm_eval output length out of range"))?;
    if out_len > MAX_OUTPUT_BYTES {
        bail!("wasm_eval output is {out_len} bytes; maximum is {MAX_OUTPUT_BYTES} bytes");
    }
    let out_end = out_ptr
        .checked_add(out_len)
        .ok_or_else(|| anyhow!("wasm_eval output range overflow"))?;
    let mem = memory.data(store);
    let slice = mem.get(out_ptr..out_end).ok_or_else(|| {
        anyhow!(
            "wasm_eval output {out_ptr}..{out_end} is outside linear memory ({} bytes)",
            mem.len()
        )
    })?;
    let text = std::str::from_utf8(slice).context("wasm_eval output is not valid UTF-8")?;
    Ok(text.to_owned())
}

/// Evaluates a pure zero-import `WebAssembly` module against `input_json`.
///
/// The module must have zero imports and export:
/// - `memory`: linear memory
/// - `alloc: (i32) -> i32`
/// - `eval: (i32, i32) -> i64` returning `((out_ptr as u64) << 32) | (out_len as u64)` as `i64`
pub fn eval_pure(wasm_bytes: &[u8], input_json: &str) -> Result<String> {
    validate_inputs(wasm_bytes, input_json)?;
    let rt = pure_runtime();
    let module = load_pure_module(rt, wasm_bytes)?;

    let limits = StoreLimitsBuilder::new()
        .memory_size(MAX_MEMORY_BYTES)
        .memories(1)
        .tables(2)
        .instances(1)
        .build();
    let mut store = Store::new(&rt.engine, limits);
    store.limiter(|state| state);
    store.set_fuel(FUEL_PER_CALL).map_err(wasm_error)?;

    let instance = rt
        .linker
        .instantiate_and_start(&mut store, &module)
        .map_err(wasm_error)?;

    let memory = instance
        .get_export(&store, "memory")
        .and_then(wasmi::Extern::into_memory)
        .context("wasm_eval module must export linear `memory`")?;
    let alloc = instance
        .get_typed_func::<i32, i32>(&store, "alloc")
        .map_err(|_| anyhow!("wasm_eval module must export `alloc: (i32) -> i32`"))?;
    let eval_fn = instance
        .get_typed_func::<(i32, i32), i64>(&store, "eval")
        .map_err(|_| anyhow!("wasm_eval module must export `eval: (i32, i32) -> i64`"))?;

    let input_bytes = input_json.as_bytes();
    let in_len =
        i32::try_from(input_bytes.len()).context("wasm_eval input length exceeds i32::MAX")?;
    let in_ptr = alloc
        .call(&mut store, in_len)
        .map_err(|err| anyhow!("wasm_eval `alloc` failed: {err}"))?;
    let in_offset = usize::try_from(in_ptr.cast_unsigned())
        .map_err(|_| anyhow!("wasm_eval `alloc` returned an out-of-range pointer"))?;
    let in_end = in_offset
        .checked_add(input_bytes.len())
        .ok_or_else(|| anyhow!("wasm_eval `alloc` pointer arithmetic overflow"))?;
    let mem_len = memory.data(&store).len();
    if in_end > mem_len {
        bail!(
            "wasm_eval `alloc` returned buffer {in_offset}..{in_end} outside linear memory ({mem_len} bytes)"
        );
    }
    memory
        .write(&mut store, in_offset, input_bytes)
        .map_err(|_| anyhow!("wasm_eval failed to write input into linear memory"))?;

    let packed = eval_fn
        .call(&mut store, (in_ptr, in_len))
        .map_err(|err| anyhow!("wasm_eval `eval` failed: {err}"))?;
    unpack_output(memory, &store, packed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wasm_hook_example_returns_a_valid_denial() {
        let wasm =
            wat::parse_str(include_str!("../../../examples/agent-hooks/deny-write.wat")).unwrap();
        let output = eval_pure(
            &wasm,
            r#"{"version":1,"event":"before-tool","tool":{"name":"write"}}"#,
        )
        .unwrap();
        let reply: serde_json::Value = serde_json::from_str(&output).unwrap();
        assert_eq!(reply["decision"], "deny");
        assert!(reply["message"].as_str().unwrap().contains("Writes"));
    }

    /// Pure zero-import module: copies input bytes to a fresh allocation, uppercasing ASCII `a..=z`.
    const PURE_UPPER_WAT: &str = r#"
        (module
          (memory (export "memory") 1)
          (global $heap (mut i32) (i32.const 1024))
          (func $alloc (export "alloc") (param $len i32) (result i32)
            (local $ptr i32)
            (local.set $ptr (global.get $heap))
            (global.set $heap (i32.add (global.get $heap) (local.get $len)))
            (local.get $ptr))
          (func (export "eval") (param $ptr i32) (param $len i32) (result i64)
            (local $out i32)
            (local $i i32)
            (local $ch i32)
            (local.set $out (call $alloc (local.get $len)))
            (block $done
              (loop $next
                (br_if $done (i32.ge_u (local.get $i) (local.get $len)))
                (local.set $ch (i32.load8_u (i32.add (local.get $ptr) (local.get $i))))
                (if (i32.and
                      (i32.ge_u (local.get $ch) (i32.const 97))
                      (i32.le_u (local.get $ch) (i32.const 122)))
                  (then (local.set $ch (i32.sub (local.get $ch) (i32.const 32)))))
                (i32.store8 (i32.add (local.get $out) (local.get $i)) (local.get $ch))
                (local.set $i (i32.add (local.get $i) (i32.const 1)))
                (br $next)))
            (i64.or
              (i64.shl (i64.extend_i32_u (local.get $out)) (i64.const 32))
              (i64.extend_i32_u (local.get $len)))))
    "#;

    #[test]
    fn v10_pure_module_transforms_input_deterministically() {
        let wasm = wat::parse_str(PURE_UPPER_WAT).unwrap();
        let input = r#"{"msg":"hello pure wasm","count":42}"#;
        let first = eval_pure(&wasm, input).unwrap();
        let second = eval_pure(&wasm, input).unwrap();
        assert_eq!(first, r#"{"MSG":"HELLO PURE WASM","COUNT":42}"#);
        assert_eq!(first, second);
    }

    #[test]
    fn v10_rejects_tiny_log_import_before_execution() {
        let wasm = wat::parse_str(
            r#"
            (module
              (import "tiny" "log" (func $log (param i32 i32)))
              (memory (export "memory") 1)
              (func (export "alloc") (param i32) (result i32) (i32.const 64))
              (func (export "eval") (param i32 i32) (result i64)
                (call $log (i32.const 0) (i32.const 0))
                (i64.const 0)))
            "#,
        )
        .unwrap();
        let err = eval_pure(&wasm, "{}").unwrap_err().to_string();
        assert!(err.contains("tiny.log"), "{err}");
        assert!(err.contains("zero-import"), "{err}");
    }

    #[test]
    fn v10_rejects_wasi_fd_write_import_before_execution() {
        let wasm = wat::parse_str(
            r#"
            (module
              (import "wasi_snapshot_preview1" "fd_write"
                (func $fd_write (param i32 i32 i32 i32) (result i32)))
              (memory (export "memory") 1)
              (func (export "alloc") (param i32) (result i32) (i32.const 64))
              (func (export "eval") (param i32 i32) (result i64)
                (drop (call $fd_write (i32.const 1) (i32.const 0) (i32.const 0) (i32.const 0)))
                (i64.const 0)))
            "#,
        )
        .unwrap();
        let err = eval_pure(&wasm, "{}").unwrap_err().to_string();
        assert!(err.contains("wasi_snapshot_preview1.fd_write"), "{err}");
        assert!(err.contains("zero-import"), "{err}");
    }

    #[test]
    fn v10_infinite_loop_fails_cleanly_on_fuel_exhaustion() {
        let wasm = wat::parse_str(
            r#"
            (module
              (memory (export "memory") 1)
              (func (export "alloc") (param i32) (result i32) (i32.const 64))
              (func (export "eval") (param i32 i32) (result i64)
                (loop (br 0))
                (i64.const 0)))
            "#,
        )
        .unwrap();
        let err = eval_pure(&wasm, "{}").unwrap_err().to_string();
        assert!(
            err.to_ascii_lowercase().contains("fuel"),
            "expected fuel exhaustion error, got: {err}"
        );
    }

    #[test]
    fn v10_rejects_oversized_empty_and_invalid_inputs() {
        let mut oversized = vec![0u8; MAX_EVAL_WASM_BYTES + 1];
        oversized[..4].copy_from_slice(WASM_MAGIC);
        let err = eval_pure(&oversized, "{}").unwrap_err().to_string();
        assert!(err.contains("maximum"), "{err}");

        assert!(eval_pure(&[], "{}").is_err());
        assert!(eval_pure(b"not-wasm-bytes", "{}").is_err());

        let valid_wasm = wat::parse_str(PURE_UPPER_WAT).unwrap();
        let huge_input = "a".repeat(MAX_OUTPUT_BYTES + 1);
        assert!(eval_pure(&valid_wasm, &huge_input).is_err());
    }

    #[test]
    fn v10_rejects_out_of_bounds_alloc_and_invalid_utf8_output() {
        let bad_alloc = wat::parse_str(
            r#"
            (module
              (memory (export "memory") 1)
              (func (export "alloc") (param i32) (result i32) (i32.const 65530))
              (func (export "eval") (param i32 i32) (result i64) (i64.const 0)))
            "#,
        )
        .unwrap();
        assert!(eval_pure(&bad_alloc, "0123456789").is_err());

        let bad_utf8 = wat::parse_str(
            r#"
            (module
              (memory (export "memory") 1)
              (data (i32.const 0) "\ff\fe")
              (func (export "alloc") (param i32) (result i32) (i32.const 64))
              (func (export "eval") (param i32 i32) (result i64)
                (i64.or (i64.shl (i64.const 0) (i64.const 32)) (i64.const 2))))
            "#,
        )
        .unwrap();
        let err = eval_pure(&bad_utf8, "{}").unwrap_err().to_string();
        assert!(err.contains("UTF-8"), "{err}");
    }
}
