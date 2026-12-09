# `create-plugin`

CLI toolkit and Agent Skill for scaffolding, validating, signing, and packing `tinyeditor` plugins (`manifest_version = 1`).

## Features

- **Schema & binary validation:** Checks `plugin.toml`, `plugin.wasm` exports, `plugin.sig`, `ViewNode[]` UI trees, and `plugins/index.toml` catalogs, rejecting unknown keys and unsafe host patterns.
- **Full UI & agent surface:** Scaffolds left rail, right panel, bottom panel, status footer items, context menus, CSP-locked `pages/*.html` forms, scoped `PLUGIN_KV` storage, revision-checked edits, `[[language]]` / `[[server]]` data packs, `net:http` + `host_permissions`, and MCP agent tools.
- **Ed25519 signing:** Generates `0600` publisher keys, signs file-tree digests into `plugin.sig`, and packs `.tinyplugin` archives.

## Prerequisites

- Node.js `20` or newer (zero `npm install` needed at runtime).
- Rust with the `wasm32-unknown-unknown` target (`rustup target add wasm32-unknown-unknown`) for WebAssembly plugins.

```bash
ln -s /path/to/tinyvscode/skills/create-plugin ~/.cursor/skills/create-plugin
```

## Commands

```bash
node scripts/plugin-tool.mjs --help
node scripts/plugin-tool.mjs init --dir ./my-plugin --id my-plugin --name "My Plugin" --template full
node scripts/plugin-tool.mjs validate --dir ./my-plugin --strict
node scripts/plugin-tool.mjs keygen --out-dir ~/.tinyeditor/keys --key-id publisher
node scripts/plugin-tool.mjs sign --dir ./my-plugin --key ~/.tinyeditor/keys/publisher.key --key-id publisher
node scripts/plugin-tool.mjs pack --dir ./my-plugin --out ./dist/my-plugin.tinyplugin
```
