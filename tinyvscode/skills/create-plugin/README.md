# `create-plugin`

Standalone Zod v4 and Ed25519 CLI toolkit plus Agent Skill for scaffolding, validating, signing, and packing `tinyeditor` plugins (`manifest_version = 1` and `legacy-v4`).

## Capabilities

- **Validation (`src/schema.mjs` -> `scripts/plugin-tool.mjs` + `assets/plugin-manifest-v1.schema.json`):** Validates `plugin.toml`, `plugin.wasm` exports, `plugin.sig`, `ViewNode[]` JSON, and `plugins/index.toml` with strict unknown-key rejection.
- **Surfaces:** Left rail, right panel, bottom panel, footer status items and menus, context menus, CSP-locked `pages/*.html` forms, `global`/`workspace` `PLUGIN_KV` storage, revision-checked `editor.apply_edit`, inline diagnostics, `[[language]]` and `[[server]]` data packs, `net:http` + `host_permissions`, `[[trigger]]` + `[[on]]` events, and `tinyeditor --mcp` tools.
- **Signing (`PACKAGE_SIG_V1`):** Generates `0600` Ed25519 publisher keys (refusing overwrite without `--force`), signs canonical file-tree `SHA-256` digests into `plugin.sig`, and packs `.tinyplugin` archives.

## Install and prerequisites

- Node.js `>= 20` (`zod` is bundled into `scripts/plugin-tool.mjs`; no `node_modules` required at runtime).
- Rust with `wasm32-unknown-unknown` (`rustup target add wasm32-unknown-unknown`) for WebAssembly plugins.

```bash
ln -s /path/to/tinyvscode/skills/create-plugin ~/.cursor/skills/create-plugin
```

## Paths and configuration

| Setting or path | Default | Purpose |
|---|---|---|
| `~/.tinyeditor/plugins/<id>/` | `$TINYEDITOR_PLUGINS/<id>/` | Installed plugin directory |
| `~/.tinyeditor/keys/<key-id>.key` | Set with `--out-dir` | Ed25519 private seed (`0600`) |
| `[plugins]` / `[plugins.<id>]` | `~/.tinyeditor/config.toml` | `registry_url`, `trusted_keys`, and per-plugin user settings |
| `TINYEDITOR_PLUGIN_REGISTRY` | `https://raw.githubusercontent.com/bgauryy/tiny-editor/main/plugins/index.toml` | Default catalog index URL |

## CLI commands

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

Rebuild the bundle and run tests after editing `src/*.mjs`:

```bash
npx esbuild src/plugin-tool.mjs --bundle --platform=node --format=esm --target=node20 --outfile=scripts/plugin-tool.mjs
node --test scripts/tests/plugin-tool.test.mjs
```
