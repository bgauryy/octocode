# Agent MCP tools, signing, and publishing

## MCP tools (`[[agent.tool]]` and `skills/`)

Add `"agent"` to `permissions` in `plugin.toml` to expose tools on `tinyeditor --mcp`:

```toml
[[agent.tool]]
name = "list_issues"                    # exposed as plugin__<id>__list_issues (preserve hyphens)
description = "List cached issues for the active repository."
read_only = true
input_schema = { type = "object", properties = { state = { type = "string" } }, additionalProperties = false }

[agent.context]
summary = "Tracks repository issues and checklist items."
```

- `tinyeditor --mcp` validates `input_schema`, routes calls to `tiny_event("agent:tool", "{\"name\":\"list_issues\",\"arguments\":{...}}")`, and returns the JSON output.
- Enabled tool metadata syncs to `.agent-tools.json` on window and CLI lifecycle changes. Bundled skill paths do not activate or register skills.
- Non-`read_only` tools are refused by restricted hosts. Restricted Tiny Agent chats omit plugin tools entirely; trusted chats register the attached host's tools.

## Ed25519 signing (`PACKAGE_SIG_V1`)

```bash
# Generate publisher keypair (mode 0600; refuses overwrite without --force)
node <skill-folder>/scripts/plugin-tool.mjs keygen --out-dir ~/.tinyeditor/keys --key-id publisher
# Or with the editor CLI (writes publisher.key and publisher.pub):
tinyeditor --plugin keygen [--force] ~/.tinyeditor/keys

# Sign after building plugin.wasm and editing manifest/assets
node <skill-folder>/scripts/plugin-tool.mjs sign --dir <dir> --key ~/.tinyeditor/keys/publisher.key --key-id author:<fingerprint>
# Or with the editor CLI:
tinyeditor --plugin sign <dir> ~/.tinyeditor/keys/publisher.key

# Verify and pack .tinyplugin archive
tinyeditor --plugin check <dir>
node <skill-folder>/scripts/plugin-tool.mjs pack --dir <dir> --out <out-dir>/<id>.tinyplugin
```

- **Catalog installs (`<id>`):** Require an official `VerifiedOfficial` signature.
- **GitHub installs (`github:<owner>/<repo>[@<tag>]`):** Verify `plugin.sig` (`VerifiedAuthor`) and pin `signer_pubkey` in `PLUGIN_GRANTS`.
- **Local testing:** Install local folders or archives directly with `tinyeditor --plugin install [--dev] [--yes] <dir-or-archive>`.

## Catalog entry (`plugins/index.toml`)

1. Place plugin files under `plugins/<id>/` in `https://github.com/bgauryy/tiny-editor`.
2. Run `validate --strict` and `pack` with `scripts/plugin-tool.mjs`, then record `id`, `version`, `description`, `permissions`, `host_permissions`, `archive_sha256`, `package_sha256`, and `public_key` in `plugins/index.toml` (`validate-index --file plugins/index.toml`).

For tool-only packages omit UI contributions and `ui`; add an `agent_tool` trigger naming the tools. Start `tinyeditor --headless --trust /absolute/workspace`, then connect an MCP client to `tinyeditor --mcp /absolute/workspace`. Installing alone does not start a host. Call `tools/list`, then `tools/call` with the exact listed name and schema-valid arguments; verify returned JSON and persistent state.
