# `tinyeditor` plugin platform (`manifest_version = 1`)

Each `tinyeditor` plugin installs as one folder under `~/.tinyeditor/plugins/<id>/` (or `$TINYEDITOR_PLUGINS/<id>/`), governed by `plugin.toml`, an Ed25519 signature (`plugin.sig`), install-time consent (`PLUGIN_GRANTS`), a single JSON-envelope WebAssembly ABI (`tiny.call` / `tiny_event`), declarative UI slots, and MCP tool exposure (`tinyeditor --mcp`).

Use the [`create-plugin`](../skills/create-plugin/SKILL.md) skill (`skills/create-plugin/scripts/plugin-tool.mjs`) to scaffold, validate, sign, and pack plugins.

## Architecture

```mermaid
flowchart TB
  tool["create-plugin CLI: scaffolds, validates plugin.toml / ViewNode / index.toml, signs plugin.sig"]
  cfg["tiny-config: PLUGIN_GRANTS, global & workspace PLUGIN_KV (state.redb), [plugins.<id>], [keys]"]
  plg["tiny-plugin: Manifest v1 + legacy api 2..4, Ed25519 sig, staged installer, ViewNode, wasmi sandbox"]
  agt["tiny-agent: reads .agent-tools.json, serves plugin__<id>__<tool> over stdio MCP"]
  core["tiny-core::plugin_host: PluginWorker queue, AppHost (confined fs/git/storage/net.fetch), PluginUiPort, --headless host"]
  app["tiny-app: GuiPluginPort + Rail/Right/Bottom/Footer/Menu/WebTab UI"]

  tool -. "builds & checks" .-> plg
  core --> plg & cfg & agt
  app --> core
```

| Crate | Responsibility |
|---|---|
| `tiny-plugin` | Parses `plugin.toml` (`manifest_version = 1` and legacy `api = 2..4`), checks `PACKAGE_SIG_V1` Ed25519 signatures over streamed `SHA-256` file digests, validates WebAssembly exports, enforces `host_permissions` and hop-by-hop DNS-pinned SSRF rules, stages atomic installs, and runs `wasmi` (`200M` fuel, `64 MiB` memory) with a shared `LazyTranslation` `Engine`/`Linker` and `16`-entry `Module` LRU cache. |
| `tiny-config` | Stores user approval (`PLUGIN_GRANTS`) and scoped plugin key-value state (`PLUGIN_KV` in `state.redb`), plus read-only `[plugins]`, `[plugins.<id>]`, and `[keys]` settings from `config.toml`. |
| `tiny-agent` | Reads `~/.tinyeditor/plugins/.agent-tools.json` and exposes `plugin__<id>__<tool>` tools over `tinyeditor --mcp`. |
| `tiny-core` | Runs `PluginWorker` (`64`-slot queue + coalesced snapshots), `AppHost` (`fs.*`, `git.*`, `storage.*`, `config.get`, `net.fetch`), `--plugin` CLI, and `HeadlessPluginHost` so consented `v1` plugins execute identically in `--headless` and GUI windows. |
| `tiny-app` | Implements `GuiPluginPort` for live editor/webview/toast calls, rebinds `AppHost` on workspace switches, and renders `ViewNode` UI slots. |

## Package layout and validation

```text
~/.tinyeditor/plugins/<id>/
├── plugin.toml      # Required: manifest_version = 1 (or legacy api = 2..4)
├── plugin.sig       # Ed25519 signature over PACKAGE_SIG_V1 tree digest
├── plugin.wasm      # Optional: wasm32-unknown-unknown module (<= 64 MiB; omit for data packs)
├── icon.png         # Optional: <= 128x128 PNG (<= 512 KiB), or set a glyph/emoji in plugin.toml
├── pages/*.html     # Optional: CSP-locked local HTML forms (<= 4 MiB per page)
├── skills/*.md      # Optional: agent guides surfaced through MCP context
└── .install.toml    # Host-written install receipt
```

Validate manifests, WebAssembly exports, `ViewNode` trees, and catalog indexes with the standalone tool:

```bash
node skills/create-plugin/scripts/plugin-tool.mjs validate --dir ./my-plugin --strict
node skills/create-plugin/scripts/plugin-tool.mjs schema --out ./plugin-manifest-v1.schema.json
```

Key manifest rules (enforced in both Zod and Rust):
- Rejects unknown keys (`z.strictObject` and `#[serde(deny_unknown_fields)]`).
- Requires `id` matching `^[a-z0-9][a-z0-9_-]{0,63}$`, valid SemVer `version`, and `https://` `homepage`.
- Requires non-empty `host_permissions` (`https://<domain>/<path>*` or `http://127.0.0.1:<port>/*`) whenever `"net:http"` is requested; rejects private LAN, link-local, CGNAT, ULA, and cloud metadata IPs.
- Requires every `[[keybinding]]` and `[[menu]]` to reference a declared `[[command]]`.
- Requires `"events"` for `[[on]]`, `"agent"` for `[agent]` / `[[agent.tool]]`, and `"write:editor"` with `where = "editor"` for `result = "replace"`.
- Caps each plugin at one `placement = "rail"` view and two `[[status]]` items.
- Data-only plugins omit `plugin.wasm` and declare `[[language]]` highlighting rules, `[[snippet]]` completion templates (`extensions`, `prefix`, `body`, optional `description`), `[[server]]` entries (`runtime` plus at least one `[[server.install]]` recipe), or external `[[adapter]]` declarations.
- Runtime plugins must export `memory`, `tiny_alloc: (i32) -> i32`, `tiny_view: (i32, i32) -> i64` when `[[view]]` or `[[status]]` is declared, and `tiny_event` (or `tiny_run` / `tiny_agent_tool`) with `(i32, i32, i32, i32) -> i64`.

## Structural languages and debug adapters

A `[[language]]` can set `brackets = [["(", ")"], ["[", "]"], ["{", "}"]]`.
Each delimiter is one Unicode character; delimiters must be distinct and cannot be whitespace or controls. Omit the field for those default pairs, or use `[]` to disable language-defined pairs. Folding and structural navigation skip strings and comments using that language's lexical rules.

A data-only manifest can declare an installed external debugger:

```toml
[[adapter]]
name = "debugpy"
languages = ["py"]
command = "python3 -m debugpy.adapter"
```

The enabled plugin's adapter appears in **Debug: Open Debugger**. Commands use the same quoted-word parsing as language servers, with no shell evaluation. The user starts the process explicitly in a trusted workspace. Adapters and native grammar libraries never execute through the Wasm plugin ABI.

## Install, signing, consent, and lifecycle CLI

```bash
tinyeditor --plugin list
tinyeditor --plugin install [--dev] [--yes] <id | github:owner/repo[@ref] | path>
tinyeditor --plugin uninstall [--purge-data] <id>
tinyeditor --plugin keygen [--force] [out-dir]
tinyeditor --plugin sign <plugin-dir> <publisher.key>
tinyeditor --plugin check <plugin-dir>
```

| Source | Behavior |
|---|---|
| Catalog `<id>` (`registry:<id>`) | Downloads from `plugins/index.toml` (`TINYEDITOR_PLUGIN_REGISTRY` or `[plugins] registry_url`); requires an official `VerifiedOfficial` signature. |
| `github:<owner>/<repo>[@<tag>]` or GitHub URL | Normalizes release, tag, and tree URLs, sniffs `.tinyplugin` / `.tar.gz` / `.zip` headers, checks symlink containment and `plugin.sig` (`VerifiedAuthor`), and pins `signer_pubkey` in `PLUGIN_GRANTS`. |
| Local folder or archive (`--dev` optional) | Stages into `plugins/<id>/` (or links in `--dev` mode; badged `Unsigned` when unsigned). |

Lifecycle guarantees:
- **Atomic swap and crash recovery:** Staging verifies the candidate in `.partial/` under `.<id>.lock`, builds `.<id>.new`, renames `<id>` to `.<id>.old` and `.<id>.new` to `<id>`, and restores `.<id>.old` on failure or next startup.
- **Consent and escalation guard:** Approval persists in `PLUGIN_GRANTS` (`state.redb`). Any added permission, widened `host_permissions` pattern, or changed signer key pauses the plugin in `NeedsApproval` until approved (`--yes` approves on CLI install).
- **Key protection:** `--plugin keygen` writes `publisher.key` (`0600`) and `publisher.pub`, and refuses to overwrite existing keys without `--force`.
- **Live window and MCP sync:** CLI `install` and `uninstall` update `<plugins_dir>/.lifecycle` and `.agent-tools.json` on every exit path. Open windows reconcile changes on background ticks and synchronously before MCP `context` or `plugin__*` calls.
- **Clean uninstall and retry:** `uninstall` stops `PluginWorker`, stops in-flight `net.fetch` process groups, clears views/diagnostics/shortcuts/index entries, moves files to `trash/`, and with `--purge-data` wipes `PLUGIN_KV` and trashed copies even if retried after folder removal.

## Host operations, storage, and confinement

```mermaid
sequenceDiagram
  participant W as WebAssembly Plugin
  participant PW as PluginWorker
  participant H as AppHost
  participant UI as UI Thread / Store

  W->>PW: tiny.call(op, req_json)
  PW->>H: check Grant + confined path
  H->>UI: Store tx or bounded Ticket
  UI-->>W: {"ok":true,"data":{...}} | {"ok":true} | {"ok":false,"error":{...}}
```

- **Envelopes:** Payload ops (`config.get`, `fs.read`, `fs.list`, `editor.active`, `editor.selection`, `editor.read`, `editor.apply_edit`, `git.status`, `git.diff`, `storage.get`, `storage.delete`, `storage.list`, `net.fetch`) return `{"ok":true,"data":{...}}`. Action ops (`log`, `editor.open`, `editor.set_diagnostics`, `editor.clear_diagnostics`, `storage.set`, `ui.notify`, `ui.open_form`, `ui.open_panel`, `ui.refresh_view`, `terminal.propose`) return `{"ok":true}`. Errors return `{"ok":false,"error":{"code":"...","message":"..."}}`.
- **Bounds and pagination:** `fs.read`, `editor.read`, `git.diff`, and `pages/*.html` reject inputs or outputs above `4 MiB` (`too_large`); `editor.apply_edit` rejects edits that grow an open buffer past `16 MiB` (`MAX_EDITOR_BYTES`); `ViewNode[]` trees cap at `1,000` nodes; and `plugin_context` caps `open_files` at `1,000` paths and `selection` at `256 KiB`. `fs.list` returns sorted `{ files, truncated, next_after, total_matched }` (`<= 5,000` per page) and resumes from `"after": next_after`. `editor.set_diagnostics` requires an explicit `"diagnostics"` array.
- **Scoped storage (`PLUGIN_KV`):** `"scope": "global"` and `"scope": "workspace"` each enforce a `1 MiB` UTF-8 quota per plugin. Read-only user settings live under `[plugins.<id>]` in `config.toml` (`config.get`).
- **Confinement:** Every relative path passes through `fileops::confined`, blocking `..`, outside symlinks, and `.git/` internals.

## UI slots, events, and execution

| Surface | Manifest key | Behavior |
|---|---|---|
| Plugins view | Automatic | Shows PNG or color-emoji/glyph icon, trust badge, permissions, settings form button, enable switch, and uninstall action. |
| Left rail / side / right / bottom | `[[view]] placement = "rail" \| "side" \| "right" \| "bottom"` | Renders `ViewNode[]` JSON (`heading`, `markdown`, `row`, `button`, `toggle`, `input`, `select`, `badge`, `code`); widget actions emit `ui:view-action`. |
| Status footer | `[[status]]` (`<= 2`) | Aligns `left` or `right`; click runs `command`, `toggle_view`, `open_form`, or opens a `where = "status"` menu. |
| Menus | `[[menu]]` | Injects commands into `file`, `folder`, `editor`, `tab`, `change`, `search`, `terminal`, `status`, `panel`, or `plugin_row`. |
| Local HTML forms | `form = "pages/..."` | Opens in `WebTab` under `default-src 'none'; style-src 'unsafe-inline'; img-src data:; form-action tinyplugin:`; submitting `tinyplugin://submit` sends `ui:form-submitted`. |

Worker, buffer, and event rules:
- **Lazy post-Frame-1 activation:** Modules compile off the UI thread when a `[[trigger]]` (`startup`, `language`, `file_glob`, `command`, `view`, `agent_tool`) matches. Each instance carries a generation; disable, reload, update, uninstall, workspace switch, or fault retires stale replies, and switching workspaces re-activates startup plugins against the new workspace's `AppHost`.
- **Buffer contract:** Host allocates call inputs with `tiny_alloc(len)`; the guest frees inputs and returns `(ptr << 32) | len` (`-1` marks failure) pointing to a reusable guest reply buffer (`<= 4 MiB`).
- **Queue (`64` slots) and coalescing:** Snapshot events (`editor:active-changed`, `editor:selection-changed`, `git:status-changed`) and view renders coalesce in place without consuming slots. Discrete events (`file:opened|saved|closed|created|renamed|deleted`, `git:committed|branch-switched`, `action:invoked`, `ui:notification|view-action|form-submitted`, `agent:tool-called`) run FIFO; `git:committed` and `git:branch-switched` fire only after the Git operation succeeds.
- **Extension Bisect (`Help: Start Extension Bisect`):** Toggles candidate plugins in memory during trials and persists `Disabled` only when a single culprit is confirmed.

## Scoped network and MCP tools

- **`net.fetch` (`net:http` + `host_permissions`):** Runs OS `curl --proto '=https,http' --max-redirs 0 --max-filesize 4194304 --connect-timeout 5 --config -` in its own process group. URL and headers pass over `stdin`; DNS resolves in Rust, rejects SSRF IP ranges, pins `connect-to`, and re-validates up to five `3xx` hops. Blocked in restricted folders when the plugin also holds `read:workspace`.
- **MCP tools (`agent` permission):** `[[agent.tool]]` entries export to `.agent-tools.json` as `plugin__<id_underscored>__<name>`. `tinyeditor --mcp` validates `input_schema`, forwards calls over the window socket (`15 s` cap) with distinct failure states (*busy*, *cancelled before start*, *timed out after start*, *plugin stopped*), blocks non-`read_only` tools in restricted folders, and includes `[agent.context]` and `skills/*.md` in `context`.

## Reference examples

- [`examples/plugin-polyglot`](../examples/plugin-polyglot): Zero-WebAssembly data pack (`Justfile`, `Protobuf`, `Prisma` highlighting + `protols` and `prisma-language-server` catalog entries).
- [`examples/plugin-radar`](../examples/plugin-radar): Workspace marker scanner, rail/right views, inline diagnostics, and `plugin__radar__scan_markers`.
- [`examples/plugin-workbench`](../examples/plugin-workbench): Full-surface showcase covering rail/right/bottom views, footer items, five menus, CSP HTML form, scoped KV, revision-checked edits, all 16 `[[on]]` events, and two MCP tools.
