---
name: create-plugin
description: "Load this skill first when asked to create, scaffold, port, Zod-validate, sign, or package a tinyeditor plugin (plugin.toml, WASM module, UI panels, footer dropdowns, local HTML forms, scoped data, events, network calls, or MCP agent tools). Scaffolds a Manifest v1 or legacy api = 4 package, validates schemas with Zod, signs with Ed25519, and verifies all limits."
---

# Create tinyeditor Plugin

Identify the plugin `id` (`^[a-z0-9][a-z0-9_-]{0,63}$`), target directory (defaults to `<workspace>/.octocode/tmp/create-plugin/<id>` during prototyping or `~/.tinyeditor/plugins/<id>` when installing locally), needed surfaces, and whether to target `manifest_version = 1` (default) or `legacy-v4`. Ask only when purpose or outbound `host_permissions` domains cannot be inferred.

## Workflow

1. **Select capabilities, data scope, UI slots, and event triggers.**
   - Read [manifest and permissions](references/manifest-and-permissions.md) for `plugin.toml` fields, permissions, `host_permissions`, and Zod rules (`assets/plugin-manifest-v1.schema.json`).
   - Read [data flow, UI surfaces, and event handling](references/data-ui-and-events.md) when wiring scoped `storage`, Right Panel / Rail / Footer dropdown menus / `pages/*.html` forms, `editor.apply_edit`, or `[[trigger]]` / `[[on]]` events.
2. **Scaffold with [plugin-tool.mjs](scripts/plugin-tool.mjs)** (prints JSON; exits `0` on success, `2` on Zod/input error):
   ```bash
   node <skill-folder>/scripts/plugin-tool.mjs init --dir <dir> --id <id> --name "<Title>" --template <panel|net|agent|full|data|legacy-v4>
   ```
   Pass `--permissions <csv>` and `--hosts <csv>` for custom capabilities (`--help` lists every subcommand and option).
3. **Implement WASM exports, UI views, forms, or MCP agent tools.**
   - For Rust WASM (`tiny_alloc`, `tiny_view`, `tiny_event`, `tiny.call` ops, `ViewNode` widgets, CSP HTML forms), read [WASM ABI, UI nodes, and local forms](references/wasm-and-abi.md).
   - For `[[agent.tool]]` MCP exposure, Ed25519 signing, or publishing to `https://github.com/bgauryy/tiny-editor/plugins`, read [agent MCP tools, signing, and publishing](references/agent-and-publishing.md).
4. **Build `plugin.wasm` (when `Cargo.toml` is present):**
   ```bash
   cargo build --manifest-path <dir>/Cargo.toml --release --target wasm32-unknown-unknown
   cp <dir>/target/wasm32-unknown-unknown/release/plugin_<id_underscored>.wasm <dir>/plugin.wasm
   ```
5. **Zod-validate, Ed25519-sign, and pack:**
   ```bash
   node <skill-folder>/scripts/plugin-tool.mjs validate --dir <dir>
   node <skill-folder>/scripts/plugin-tool.mjs sign --dir <dir> --key <publisher.key> --key-id <key-id>
   node <skill-folder>/scripts/plugin-tool.mjs validate --dir <dir> --strict
   ```
   Inspect `validator: "zod"`, `errors[]`, and `warnings[]`; resolve all errors before finishing. Copy into `~/.tinyeditor/plugins/` only with user approval.

Return the plugin path, capability & surface summary, Zod validation + Ed25519 signature status, and any skipped step. Done when `validate` exits `0` (`--strict` when built and signed).
