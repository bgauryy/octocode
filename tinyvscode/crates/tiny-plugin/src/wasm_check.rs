//! Ahead-of-time `WebAssembly` import, memory, allocator, and entrypoint signature checks.

use anyhow::{Result, bail};
use wasmi::{ExternType, Module, ValType};

use crate::linker::validate_wasm_imports;
use crate::manifest::PluginManifest;

fn has_func_sig(module: &Module, name: &str, params: &[ValType], results: &[ValType]) -> bool {
    module.exports().any(|exp| {
        exp.name() == name
            && matches!(
                exp.ty(),
                ExternType::Func(ft) if ft.params() == params && ft.results() == results
            )
    })
}

/// Validates imports, exported linear `"memory"`, `"tiny_alloc"`, and every entrypoint required
/// by the contributions declared in `manifest` (used by `--plugin check` and `stage_install`).
pub(crate) fn validate_wasm_contract(wasm: &[u8], manifest: &PluginManifest) -> Result<()> {
    let (_engine, module) = validate_wasm_imports(wasm, &manifest.permissions)?;
    let has_memory = module
        .exports()
        .any(|e| e.name() == "memory" && matches!(e.ty(), ExternType::Memory(_)));
    if !has_memory {
        bail!("`plugin.wasm` does not export linear `memory`");
    }

    let needs_runtime = !manifest.module_entries().is_empty();
    let uses_packed_imports = module.imports().any(|imp| {
        matches!(
            imp.name(),
            "call" | "changes" | "read_file" | "diff" | "selection" | "storage_get"
        )
    });
    if (needs_runtime || uses_packed_imports)
        && !has_func_sig(&module, "tiny_alloc", &[ValType::I32], &[ValType::I32])
    {
        bail!("`plugin.wasm` must export `tiny_alloc: (i32) -> i32`");
    }

    let is_v1 = manifest.manifest_version.is_some();
    let i32x4 = [ValType::I32, ValType::I32, ValType::I32, ValType::I32];
    let has_run = has_func_sig(&module, "tiny_run", &i32x4, &[ValType::I64]);
    let has_event = has_func_sig(&module, "tiny_event", &i32x4, &[ValType::I64]);
    let has_on = has_func_sig(&module, "tiny_on", &i32x4, &[ValType::I64]);
    let has_view = has_func_sig(
        &module,
        "tiny_view",
        &[ValType::I32, ValType::I32],
        &[ValType::I64],
    );
    let has_agent_tool = has_func_sig(&module, "tiny_agent_tool", &i32x4, &[ValType::I64]);

    let needs_commands = !manifest.commands.is_empty() || !manifest.menus.is_empty();
    let supports_commands = has_run || (is_v1 && has_event);
    if needs_commands && !supports_commands {
        bail!(
            "`plugin.wasm` declares commands/menus (`[[command]]` / `[[menu]]`) without exporting \
             `tiny_run` or `tiny_event: (i32, i32, i32, i32) -> i64`"
        );
    }
    if (!manifest.views.is_empty() || !manifest.status.is_empty()) && !has_view {
        bail!(
            "`plugin.wasm` declares views/status (`[[view]]` / `[[status]]`) without exporting \
             `tiny_view: (i32, i32) -> i64`"
        );
    }
    let supports_events = has_event || (!is_v1 && has_on);
    if !manifest.subscriptions.is_empty() && !supports_events {
        bail!(
            "`plugin.wasm` declares `[[on]]` events without exporting `{}`: `(i32, i32, i32, i32) -> i64`",
            if is_v1 { "tiny_event" } else { "tiny_on" }
        );
    }
    let supports_agent_tools = has_agent_tool || has_event;
    if !manifest.agent.tool.is_empty() && !supports_agent_tools {
        bail!(
            "`plugin.wasm` declares `[[agent.tool]]` without exporting `tiny_agent_tool` or \
             `tiny_event: (i32, i32, i32, i32) -> i64`"
        );
    }
    Ok(())
}
