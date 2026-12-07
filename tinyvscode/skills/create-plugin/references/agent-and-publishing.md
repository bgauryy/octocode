Load when exposing plugin tools/skills to coding agents (`tinyeditor --mcp`), signing packages with Ed25519 (`plugin.sig`), or publishing to `https://github.com/bgauryy/tiny-editor/plugins`.

# Agent MCP Tools, Signing, and Publishing

## 1. Plugin-as-agent-support (`[[agent.tool]]` & `skills/`)

Add `"agent"` to `permissions` in `plugin.toml` to contribute tools and context to Claude, Cursor, Codex, or any MCP client connected through `tinyeditor --mcp`:

```toml
[[agent.tool]]
name = "list_issues"                    # exposed on MCP as plugin__<id_underscored>__list_issues
description = "List cached GitHub issues for the active repository with file anchors."
read_only = true                        # set false if the tool mutates buffers, storage, or remote state
input_schema = { type = "object", properties = { state = { type = "string" } }, additionalProperties = false }

[agent.context]
summary = "Provides repository issue tracking and PR checklist state."
```

- When an agent calls `plugin__<id>__<name>`, `PluginWorker` invokes `tiny_event("agent:tool", "{\"name\":\"list_issues\",\"arguments\":{...}}")` with a `500 ms` budget (`30 s` if `net:http` runs) and returns your JSON response as MCP tool output.
- Ship optional workflow instructions in `skills/SKILL.md`; `tiny-app` indexes enabled plugins' tools and skill paths in `~/.tinyeditor/plugins/.agent-tools.json` so `tools/list` works even before a window opens.
- Non-`read_only` tools are automatically refused in restricted (untrusted) folders.

## 2. Cryptographic signing (`plugin.sig` — `PACKAGE_SIG_V1`)

Every published plugin carries an Ed25519 `plugin.sig` over the deterministic `PACKAGE_SIG_V1` SHA-256 tree digest of its shipped files:

```bash
# One-time publisher key generation (writes <key-id>.key mode 0600 + <key-id>.pub; secret never printed)
node <skill-folder>/scripts/plugin-tool.mjs keygen --out-dir ~/.tinyeditor/keys --key-id publisher

# Sign after building plugin.wasm and editing plugin.toml / pages / skills
node <skill-folder>/scripts/plugin-tool.mjs sign --dir <dir> --key ~/.tinyeditor/keys/publisher.key --key-id author:<fingerprint>

# Build a deterministic .tinyplugin archive and verify strict compliance
node <skill-folder>/scripts/plugin-tool.mjs pack --dir <dir> --out <out-dir>/<id>.tinyplugin
```

- **Official plugins** in `https://github.com/bgauryy/tiny-editor/plugins` are counter-signed by the `tinyeditor` official registry key (`VerifiedOfficial`).
- **GitHub / third-party plugins** (`github:<owner>/<repo>[@<tag>]`) verify `plugin.sig` on install and pin `public_key` in `PLUGIN_GRANTS` (`VerifiedAuthor`), rejecting future updates if the key changes unexpectedly.
- **Local development** uses `tinyeditor --plugin install --dev <dir>` (or `--allow-unsigned` when testing archives locally).

## 3. Publishing to `https://github.com/bgauryy/tiny-editor/plugins`

1. Place source and assets under `plugins/<id>/` in `https://github.com/bgauryy/tiny-editor`.
2. Run `validate --strict` and `pack` via `scripts/plugin-tool.mjs`, then record `id`, `version`, `description`, `permissions`, `host_permissions`, `archive_sha256`, `package_sha256`, and `public_key` in `plugins/index.toml`.
