# create-plugin

Agent Skill and standalone Zod + Ed25519 CLI toolkit for scaffolding, validating, signing, and packaging `tinyeditor` plugins (`manifest_version = 1` and `legacy-v4`).

## What it covers

- **Zod Schema Validation (`src/schema.mjs` → bundled `scripts/plugin-tool.mjs` + `assets/plugin-manifest-v1.schema.json`):** Validates `plugin.toml` (`ManifestV1Schema` & `LegacyManifestSchema` with strict unknown-key rejection and cross-field `superRefine` rules), `plugin.sig` (`PluginSigSchema`), `ViewNode[]` UI payloads (`ViewNodeSchema`), and `plugins/index.toml` (`RegistryIndexSchema`).
- **All UI, Data, Editor, Network, Event & Agent Surfaces:** Left Rail, tabbed Right Panel, Bottom Panel, clickable Footer `[[status]]` dropdown menus, context/panel menus, CSP-sandboxed `pages/*.html` forms, `global`/`workspace` scoped `state.redb` KV, revision-checked `editor.apply_edit`, inline diagnostics, `net:http` + `host_permissions`, `[[trigger]]` + `[[on]]` event bus, and `tinyeditor --mcp` agent tools.
- **Deterministic Ed25519 Signing (`PACKAGE_SIG_V1`):** Generates publisher keys, signs canonical file-tree SHA-256 digests into `plugin.sig`, and packs deterministic `.tinyplugin` archives for [`https://github.com/bgauryy/tiny-editor/plugins`](https://github.com/bgauryy/tiny-editor).

## Installation

```bash
ln -s /path/to/tinyvscode/skills/create-plugin ~/.cursor/skills/create-plugin
```

## Requirements

- **Node.js `>= 20`** (`zod` is pre-bundled into `scripts/plugin-tool.mjs`, so standalone installs need zero `node_modules`).
- **Rust + `wasm32-unknown-unknown`** (`rustup target add wasm32-unknown-unknown`) when compiling WASM plugins.

## Settings and paths

| Setting / Path | Default | Purpose |
|---|---|---|
| `~/.tinyeditor/plugins/<id>/` | `$TINYEDITOR_PLUGINS/<id>/` | Installed plugin folder |
| `~/.tinyeditor/keys/<key-id>.key` | Chosen via `--out-dir` | Ed25519 private seed (`0600`, never printed to stdout) |
| `[plugins]` / `[plugins.<id>]` | `~/.tinyeditor/config.toml` | `registry_url`, `trusted_keys`, and per-plugin user settings |
| `TINYEDITOR_PLUGIN_REGISTRY` | `https://raw.githubusercontent.com/bgauryy/tiny-editor/main/plugins/index.toml` | Default catalog index URL |

## CLI commands (`scripts/plugin-tool.mjs`)

```bash
node scripts/plugin-tool.mjs --help
node scripts/plugin-tool.mjs init --dir ./my-plugin --id my-plugin --name "My Plugin" --template full --hosts "https://api.github.com/*"
node scripts/plugin-tool.mjs validate --dir ./my-plugin
node scripts/plugin-tool.mjs validate-view --file ./view.json
node scripts/plugin-tool.mjs validate-index --file ./index.toml
node scripts/plugin-tool.mjs schema --out ./assets/plugin-manifest-v1.schema.json
node scripts/plugin-tool.mjs keygen --out-dir ~/.tinyeditor/keys --key-id publisher
node scripts/plugin-tool.mjs sign --dir ./my-plugin --key ~/.tinyeditor/keys/publisher.key --key-id publisher
node scripts/plugin-tool.mjs validate --dir ./my-plugin --strict
node scripts/plugin-tool.mjs pack --dir ./my-plugin --out ./dist/my-plugin.tinyplugin
```

Rebuild the standalone bundle after editing `src/*.mjs`:

```bash
npx esbuild src/plugin-tool.mjs --bundle --platform=node --format=esm --target=node20 --outfile=scripts/plugin-tool.mjs
node --test scripts/tests/plugin-tool.test.mjs
```

## Troubleshooting

- **Zod `Unrecognized key` error:** `ManifestV1Schema` uses `z.strictObject` (matching Rust `#[serde(deny_unknown_fields)]`) so typos in `plugin.toml` fail fast with exact field paths.
- **`host_permissions` error:** `net:http` requires explicit `https://<domain>/<path>*` or loopback `http://127.0.0.1:<port>/*` entries; private LAN and metadata IPs are blocked against SSRF.
- **`plugin.sig package_sha256 mismatch`:** Re-run `sign` after modifying any file in the plugin directory.

## Links

- Formal `tinyeditor` plugins catalog: [`https://github.com/bgauryy/tiny-editor/plugins`](https://github.com/bgauryy/tiny-editor)
- Agent Skills specification: [`https://agentskills.io/specification`](https://agentskills.io/specification)
