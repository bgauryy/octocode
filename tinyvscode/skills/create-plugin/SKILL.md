---
name: create-plugin
description: "Load this skill first when asked to create, scaffold, port, Zod-validate, sign, or package a tinyeditor plugin (plugin.toml, WASM module, UI panels, footer dropdowns, local HTML forms, scoped data, events, network calls, or MCP agent tools). Scaffolds a Manifest v1 or legacy api = 4 package, validates schemas with Zod, signs with Ed25519, and verifies all limits."
---

# Create `tinyeditor` plugin

Identify the plugin `id` (`^[a-z0-9][a-z0-9_-]{0,63}$`), target directory (`<workspace>/.octocode/tmp/create-plugin/<id>` while prototyping or `~/.tinyeditor/plugins/<id>` when installing locally), required surfaces, and manifest format (`manifest_version = 1` by default, or `legacy-v4`). Ask only when purpose or `host_permissions` domains cannot be inferred.

## Workflow

1. **Choose capabilities, storage scope, UI slots, and events.**
   - Read [manifest and permissions](references/manifest-and-permissions.md) for `plugin.toml` fields, permissions, `host_permissions`, and data-pack schemas (`assets/plugin-manifest-v1.schema.json`).
   - Read [data flow, UI surfaces, and event handling](references/data-ui-and-events.md) for `storage`, panels, footer menus, `pages/*.html` forms, `editor.apply_edit`, and `[[trigger]]` / `[[on]]` events.
2. **Scaffold with [plugin-tool.mjs](scripts/plugin-tool.mjs)** (prints JSON; exits `0` on success, `2` on validation error):
   ```bash
   node <skill-folder>/scripts/plugin-tool.mjs init --dir <dir> --id <id> --name "<Title>" --template <panel|net|agent|full|data|legacy-v4>
   ```
   Pass `--permissions <csv>` and `--hosts <csv>` for custom capabilities.
3. **Implement WebAssembly exports, views, forms, or MCP tools.**
   - Read [WebAssembly ABI, UI nodes, and local forms](references/wasm-and-abi.md) for `tiny_alloc`, `tiny_view`, `tiny_event`, `tiny.call`, `ViewNode`, and CSP HTML forms.
   - Read [agent MCP tools, signing, and publishing](references/agent-and-publishing.md) for `[[agent.tool]]`, Ed25519 signing, and catalog publishing.
4. **Build `plugin.wasm` (when `Cargo.toml` is present):**
   ```bash
   cargo build --manifest-path <dir>/Cargo.toml --release --target wasm32-unknown-unknown
   cp <dir>/target/wasm32-unknown-unknown/release/plugin_<id_underscored>.wasm <dir>/plugin.wasm
   ```
5. **Validate, sign, and pack:**
   ```bash
   node <skill-folder>/scripts/plugin-tool.mjs validate --dir <dir>
   node <skill-folder>/scripts/plugin-tool.mjs sign --dir <dir> --key <publisher.key> --key-id <key-id>
   node <skill-folder>/scripts/plugin-tool.mjs validate --dir <dir> --strict
   ```
   Resolve all `errors[]` before finishing. Install into `~/.tinyeditor/plugins/` only when requested.
