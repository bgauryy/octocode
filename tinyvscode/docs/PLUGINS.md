# `tinyeditor` plugin platform (`manifest_version = 1`)

Plugins add declarative UI, sandboxed Wasm logic, agent tools or language data. Start with the capability table, then build and install a package. Skills, external MCP servers, hooks and themes have separate activation steps.

Use the [`create-plugin`](../skills/create-plugin/SKILL.md) skill (`skills/create-plugin/scripts/plugin-tool.mjs`) to scaffold, validate, sign, and pack plugins.

## Manage installed plugins

Open **Plugins** with `Cmd/Ctrl+Shift+X`. Inspect the package's signature, requested permissions and settings before approval. Use its enable switch to stop or resume activation without uninstalling the package. Plugin settings belong to `[plugins.<id>]`; permission grants and enabled state belong to the selected stack profile's state store.

Install/update work runs off the UI thread, with changes to the same plugin queued in order. The old instance retires while its files change, then discovery loads the resulting package; replies from retired instances cannot update the current view. Uninstall revokes the grant and can optionally purge stored plugin data. See the install commands below for local packages and signature checks.

To investigate a reproducible plugin problem, run **Help: Start Extension Bisect** with at least two plugins enabled. Reproduce the problem after each step and report whether it remains. Bisect temporarily tests halves of the enabled set; cancel restores the original set. When one candidate remains, it is disabled and the others are restored. This identifies a candidate from your observations, not proof that every plugin interaction was tested.

## Choose an extension point

| Add | Public extension surface | Start here |
|---|---|---|
| Panel, activity icon, footer, menu, shortcut | Manifest contributions + `tiny_view` + `tiny_event` | [UI authoring](#add-panels-icons-and-controls) |
| Logic reacting to files, Git or UI | Wasm guest + `tiny.call` + `[[on]]` | [Host API](#complete-host-call-reference), [events](#ui-slots-events-and-execution) |
| Theme colors | TOML/JSON color file + theme loader | [Theme setup](#ship-a-theme) |
| Headless tool | Wasm agent tool + headless workspace host | [Headless flow](#run-without-a-window) |
| A callable agent tool | `[[agent.tool]]`, `agent` permission, Wasm handler | [Tiny Agent](#extend-tiny-agent) |
| An external MCP service | Personal Settings or workspace MCP configuration | [Agent setup](AGENTS.md), [MCP authoring](../crates/tiny-agent/TINY_AGENT.md#add-an-mcp-server) |
| Instructions and reusable workflows | Skill bundles discovered by Tiny Agent, or MCP skill resources | [Skill authoring](../crates/tiny-agent/TINY_AGENT.md#add-a-skill) |
| Before/after tool decisions | Pure Wasm module explicitly enabled in a Tiny Agent profile | [Hooks](AGENT_HOOKS.md) |
| Highlighting, brackets, snippets, LSP, debugger | `[[language]]`, `[[snippet]]`, `[[server]]`, `[[adapter]]` | [Data declarations](../crates/tiny-plugin/src/data.rs), [Polyglot](../examples/plugin-polyglot/plugin.toml) |

Plugins contribute to defined slots. There is no public API for replacing the native chat renderer, injecting arbitrary egui widgets, registering model providers, or changing Tiny Agent's dispatch implementation. VS Code JavaScript extensions do not run. Local HTML forms have no script permission. `[[server]]` means **language server**, not MCP server; the plugin manifest has no MCP-server or hook-registration field.

## Build your first plugin

Run from `tinyvscode/`. Use Node 20+ and Rust with `wasm32-unknown-unknown` installed. The toolkit ships bundled dependencies. Choose `panel`, `full`, `agent`, `net`, or `data`; `legacy-v4` is only for compatibility examples.

```bash
node skills/create-plugin/scripts/plugin-tool.mjs init --dir ./my-plugin --id my-plugin --name "My Plugin" --template panel
```

The scaffold writes `Cargo.toml` and `src/lib.rs`. When creating it inside this Cargo workspace, add an empty `[workspace]` table to the generated `Cargo.toml` so Cargo treats it as an independent guest package. Build and copy the guest, then validate and install locally:

```bash
OCTOCODE_LANE=plugin-author node ../packages/octocode-native/scripts/build-slot.cjs -- cargo build --manifest-path ./my-plugin/Cargo.toml --target wasm32-unknown-unknown --release
cp ./my-plugin/target/wasm32-unknown-unknown/release/plugin_my_plugin.wasm ./my-plugin/plugin.wasm
```

```bash
node skills/create-plugin/scripts/plugin-tool.mjs validate --dir ./my-plugin
tinyeditor --plugin install --dev ./my-plugin
```

Approve the declared permissions, open the plugin's view, and exercise its controls. In this monorepo, run Cargo through the [build-slot wrapper](../AGENTS.md#commands-and-release-gates), including guest builds. A data pack needs no guest build. `validate --strict` additionally requires a signature and, for executable contributions, a compiled guest: use it after signing, not immediately after scaffolding. Follow the [toolkit commands](../skills/create-plugin/README.md#commands) to sign and pack a release. Never distribute the publisher's private key.

## Architecture

`create-plugin` scaffolds and validates packages. `tiny-plugin` owns the manifest, signature, Wasm sandbox and installer; `tiny-core` runs workers and host APIs; `tiny-app` renders UI; `tiny-agent` exposes tools over MCP. Grants and scoped storage live in `tiny-config`. See [architecture](ARCHITECTURE.md) for runtime internals.

## Package layout and validation

```text
~/.tinyeditor/plugins/<id>/
├── plugin.toml      # Required: manifest_version = 1 (or legacy api = 2..4)
├── plugin.sig       # Ed25519 signature over PACKAGE_SIG_V1 tree digest
├── plugin.wasm      # Optional: wasm32-unknown-unknown module (<= 64 MiB; omit for data packs)
├── icon.png         # Optional: <= 128x128 PNG; keep <= 256 KiB for the GUI renderer
├── pages/*.html     # Optional: CSP-locked local HTML forms (toolkit cap: 1 MiB per page)
├── skills/<name>/SKILL.md  # Optional: skill bundle; separate discovery/activation
├── hooks/*.wasm     # Optional: pure hook modules; enable in an API profile
├── themes/*.toml    # Optional: copy to the theme directory, then select
└── .install.toml    # Host-written install receipt
```

From `tinyvscode/`, validate a signed release or export the complete manifest schema:

```bash
node skills/create-plugin/scripts/plugin-tool.mjs validate --dir ./my-plugin --strict
node skills/create-plugin/scripts/plugin-tool.mjs schema --out ./plugin-manifest-v1.schema.json
```

Key manifest rules (enforced in both Zod and Rust):
- Rejects unknown keys (`z.strictObject` and `#[serde(deny_unknown_fields)]`).
- Requires `id` matching `^[a-z0-9][a-z0-9_-]{0,63}$`, a three-component numeric `version` (use standard SemVer), and an optional `homepage` beginning with `https://`.
- Requires non-empty `host_permissions` (`https://<domain>/<path>*` or `http://127.0.0.1:<port>/*`) whenever `"net:http"` is requested; rejects private LAN, link-local, CGNAT, ULA, and cloud metadata IPs.
- Requires every `[[keybinding]]` and `[[menu]]` to reference a declared `[[command]]`.
- Requires `"events"` for `[[on]]`, `"agent"` for `[agent]` / `[[agent.tool]]`, and `"write:editor"` with `where = "editor"` for `result = "replace"`.
- Caps each plugin at one `placement = "rail"` view and two `[[status]]` items.
- Data-only plugins omit `plugin.wasm` and declare `[[language]]` highlighting rules, `[[snippet]]` completion templates (`extensions`, `prefix`, `body`, optional `description`), `[[server]]` entries (`runtime` plus at least one `[[server.install]]` recipe), or external `[[adapter]]` declarations.
- Runtime guests export `memory` and `tiny_alloc: (i32) -> i32`. Views/status require `tiny_view: (i32, i32) -> i64`; commands require `tiny_run` or `tiny_event`; subscriptions require `tiny_event`; agent tools require `tiny_agent_tool` or `tiny_event`. These pair-of-string exports take `(i32, i32, i32, i32) -> i64`. A view-only guest does not need an event handler unless it subscribes to widget events.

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

Updates stage and verify before an atomic swap; failed or interrupted swaps restore the previous install. Added permissions, broader host access or a changed signer require renewed approval. `--yes` approves the requested capabilities.

Install/uninstall refresh live catalogs and retire stale workers. Uninstall clears contributions and grants but retains scoped data; `--purge-data` also removes it. Signing keys are created with mode `0600` and are not overwritten without `--force`.

## Host operations, storage, and confinement

Calls return `{"ok":true,"data":{...}}` for payloads, `{"ok":true}` for actions, or `{"ok":false,"error":{"code":"...","message":"..."}}`. Check the envelope before reading results; [the host-call table](#complete-host-call-reference) covers every operation.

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

`[[on]]` supports optional `extensions`, `glob`, and `commands` filters. Supplied filters must all match; a missing path or command cannot satisfy its filter. `[[trigger]] values` selects language extensions, file patterns, command IDs, view IDs, or agent tool names according to `kind`. A trigger loads the guest; an event subscription routes notifications after activation. See [matching rules](../crates/tiny-plugin/src/manifest/types.rs) and [activation dispatch](../crates/tiny-core/src/plugin_host/triggers.rs).

In GUI mode, matching triggers compile the guest off the UI thread after the first frame. Disable, reload, update, uninstall or workspace switch retires stale replies. The 64-slot queue coalesces view renders and snapshot events (`editor:active-changed`, `editor:selection-changed`, `git:status-changed`). Other events run FIFO: `file:opened|saved|closed|created|renamed|deleted`, `git:committed|branch-switched`, `action:invoked`, `ui:notification|view-action|form-submitted`, `agent:tool-called`. Git events follow successful operations.

The host allocates inputs with `tiny_alloc`; the guest frees them and returns `(pointer << 32) | length` into a reusable reply buffer (up to 4 MiB, valid until the next export). Only `-1` marks failure.

## Scoped network and MCP tools

`net.fetch` requires `net:http` plus an allowed host. The host validates DNS and every redirect against SSRF rules; it blocks networking in restricted folders when the plugin also holds `read:workspace`. See [requests and limits](#complete-host-call-reference).

Agent tools use `agent` permission and schema-validated calls through the live workspace host. Calls can fail as busy, cancelled, timed out or stopped. See [tool declarations, trust and headless setup](#extend-tiny-agent).

## Reference examples

Use [Feature Lab](../examples/plugin-all-features/README.md) for executable coverage of UI, images, all host calls/events, MCP, skills, hooks, themes and language contributions. Its [tool-only variant](../examples/plugin-all-features/headless/plugin.toml) runs without a window. More examples and tests are [listed below](#examples-and-verification-coverage).

## Tiny Agent hooks use the pure evaluator

Hooks use a separate zero-import ABI and explicit profile setup. See [hook authoring](#change-tool-behavior-with-hooks) and [Configuration](CONFIGURATION.md) for personal settings and profiles.

## Add panels, icons and controls

Add declarations to your scaffold's manifest (merge permissions into its existing array):

```toml
permissions = ["ui", "events"]
icon = "🧭"

[[trigger]]
kind = "view"
values = ["my-plugin.panel"]

[[view]]
id = "my-plugin.panel"
title = "My Panel"
placement = "right"
icon = "🧭"

[[on]]
event = "ui:view-action"
```

Implement `tiny_view` for `my-plugin.panel` to return UTF-8 JSON such as:

```json
[
  {"kind":"heading","text":"My Panel"},
  {"kind":"input","id":"note","placeholder":"Add a note","value":""},
  {"kind":"button","id":"save","label":"Save","primary":true},
  {"kind":"badge","label":"Ready","tone":"ok"}
]
```

The button sends `tiny_event("ui:view-action", {"view":"my-plugin.panel","id":"save","kind":"button"})`. Toggle, input and select events also carry `value`. Handle them in the guest, persist with `storage.set` if you declared `storage`, and request `ui.refresh_view` with `{"view":"my-plugin.panel"}`. `ui.open_panel` focuses a declared view. See [widget event construction](../crates/tiny-app/src/shell/panels/plugin_widgets.rs) and [Workbench handlers](../examples/plugin-workbench/src/handlers.rs).

Every supported node is listed below; this is a flat array, not an arbitrary nested layout tree. Fields in parentheses are optional.

| `kind` | Fields |
|---|---|
| `heading`, `markdown` | `text` |
| `row` | `label`, (`detail`, `badge`, `action`); action is `{"command":"id"}` or `{"open":"path","line":1}` (line optional) |
| `button` | `id`, `label`, (`primary`, default false) |
| `toggle` | `id`, `label`, boolean `value` |
| `input` | `id`, (`placeholder`, `value`) |
| `select` | `id`, string-array `options`, `value` |
| `badge` | `label`, (`tone`: `neutral`, `info`, `ok`, `warn`, `error`) |
| `code` | `text`, (`language`) |

Validate the JSON with `plugin-tool.mjs validate-view --file <view.json>`. The [runtime node type](../crates/tiny-plugin/src/view.rs) caps rendering at 1,000 nodes and falls back to legacy text on malformed JSON; validate before shipping to catch mistakes.

**Icons:** top-level `icon` accepts a glyph/emoji or relative PNG path; absent it, the GUI tries `icon.png`. `[[view]].icon` supplies a view glyph and an emoji fallback. These are plugin-owned icons, not an API to replace built-in file/provider icons. Use a PNG no larger than 128×128 and 256 KiB: the toolkit accepts up to 512 KiB, but the [GUI decoder](../crates/tiny-app/src/app/plugins/mod.rs) loads only up to 256 KiB. Emoji rendering depends on the system font. Keep a readable title as well.

**Commands and menus:** declare `[[command]] id/title`, reference it from `[[keybinding]] command/key/when` (`editor`, `files`, `terminal`, `always`) and `[[menu]]`. Menus support `extensions`, `selection`, `target`, and `result` (`tab`, `copy`, `notice`, or `replace`); replacement requires an editor menu and `write:editor`. Footer items use `id/title/align/priority/tooltip/click`; their display comes from `tiny_view(status_id)`. See [manifest contribution fields](../crates/tiny-plugin/src/manifest/types.rs) and [Workbench manifest](../examples/plugin-workbench/plugin.toml) for every click variant.

**Forms:** package an HTML form using `action="tinyplugin://submit"`. The submitted fields reach `ui:form-submitted`; the guest owns validation and storage. Inline CSS and data images are allowed by CSP, JavaScript and remote page dependencies are not. The toolkit limits each HTML page to 1 MiB while the host reader allows up to 4 MiB; target the smaller packaging limit. See [working settings form](../examples/plugin-workbench/pages/settings.html).

## Complete host-call reference

Import `tiny.call(op_ptr, op_len, json_ptr, json_len) -> i64`; both arguments are UTF-8 strings in guest memory. Decode the packed pointer/length response using the same ownership rules as the [Workbench ABI helper](../examples/plugin-workbench/src/lib.rs). Every call uses the success/error envelope described above. This table lists all 23 operations in the [permission map](../crates/tiny-plugin/src/lib.rs); request/response implementation lives in [core operations](../crates/tiny-core/src/plugin_host/ops.rs) and [extended operations](../crates/tiny-core/src/plugin_host/ops_ext.rs).

| Operation | v1 permission | Request fields → result |
|---|---|---|
| `log` | None | `message` → action success; bounded plugin log |
| `config.get` | None | `key` → `value` from `[plugins.<id>]`, then plugin-prefixed `[keys]`, or null |
| `fs.read` | `read:workspace` | `path` → `path`, UTF-8 `text` from disk |
| `fs.list` | `read:workspace` | Optional `prefix`, `after`, `limit` → `files`, `truncated`, `next_after`, `total_matched` |
| `editor.active`, `editor.selection` | `read:workspace` | `{}` → active editor snapshot; both use the same handler |
| `editor.read` | `read:workspace` | `path` → editor text/revision/dirty state, falling back to disk; `start_line`/`max_lines` are accepted but current GUI reads do not slice |
| `editor.apply_edit` | `write:editor` | `path`, `replacement` (or `text`), optional `expected_revision`, paired `start_char`/`end_char` → new `revision` |
| `editor.open` | `write:editor` | `path`, optional `line` → action success |
| `editor.set_diagnostics` | `diagnostics` | `path`, `diagnostics` array → action success |
| `editor.clear_diagnostics` | `diagnostics` | Optional `path` → clear plugin-owned diagnostics |
| `git.status` | `read:workspace` | `{}` → `branch`, `staged`, `changed`; repository results also include `ahead`, `behind` |
| `git.diff` | `read:workspace` | `path`, optional `staged` → `path`, `staged`, nullable `patch` |
| `storage.get` | `storage` | `key`, optional `scope` → string/null `value` |
| `storage.set` | `storage` | `key`, string `value`, optional `scope` → action success |
| `storage.delete` | `storage` | `key`, optional `scope` → boolean `deleted` |
| `storage.list` | `storage` | Optional `prefix`, `scope` → `keys` |
| `net.fetch` | `net:http` | `url`, optional `method`, `headers`, `body` or `body_base64`, `timeout_ms` → HTTP `ok`, `status`, `headers`, `body`, optional `body_base64` inside `data` |
| `ui.notify` | `ui` | `title`, optional `key`, `body`, `level`, `buttons` → action success; [payload parser](../crates/tiny-core/src/plugin_host/app_host.rs) |
| `ui.open_form` | `ui` | Package-relative `path`, optional `title` → action success |
| `ui.open_panel`, `ui.refresh_view` | `ui` | Optional `view` → focus/refresh request |
| `terminal.propose` | `terminal` | `command` → proposal for user confirmation; does not grant silent execution |

`events` authorizes subscriptions and `agent` authorizes agent contributions; neither adds a host-call operation. There is no `fs.write`, arbitrary process-spawn API, or configuration setter. `storage` scope defaults to `global`; use `workspace` explicitly for project state.

Use the revision returned by `editor.read` as `expected_revision` when applying edits. Character offsets are not UTF-8 byte offsets; supply both range ends, or omit both for the host's whole-buffer edit. A successful edit changes the editor buffer; it is not a disk-save API. Diagnostic positions are 1-based, with `line`, `message`, optional `column`, `end_line`, `end_column`, and `severity` (`error`, `warning`, `hint`, otherwise information); see [diagnostic schema](../crates/tiny-core/src/plugin_host/ui_port.rs).

Notifications accept `info`, `success`, `warning`, or `error` levels; buttons contain `id` and `label`. Button clicks return through `ui:notification`. A repeated notification `key` is scoped to the plugin.

Check both envelope `ok` and HTTP `data.ok` for network calls. Request bodies cap at 1 MiB, responses at 4 MiB; timeout defaults to 10 s and clamps to 100–30,000 ms. Allowed methods are GET, POST, PUT, PATCH, DELETE and HEAD. See [network types](../crates/tiny-plugin/src/net/mod.rs).

Headless execution supports workspace/Git/storage/config/network logic. UI-dependent calls return unavailable/refusal; `terminal.propose` acknowledges but the no-UI port performs no action. Do not interpret that acknowledgment as command execution. See [headless port](../crates/tiny-core/src/plugin_host/ui_port.rs).

## Extend Tiny Agent

### Add logic as an MCP tool

Declare `agent` plus the permissions required by the handler. Give each `[[agent.tool]]` a `name`, `description`, `read_only` and `input_schema`; the name must match `^[a-z][a-z0-9_]{0,47}$`. Add an `agent_tool` trigger for lazy activation. Implement `tiny_agent_tool(name, arguments_json)` or the `tiny_event` fallback (`agent:tool`). The event fallback receives `{"name":"tool_name","arguments":{...}}`. Commands use `tiny_run(command, context)` or `tiny_event` (`command:run`, with `{"command":"id","context":"..."}`); these dispatch names differ from observable `[[on]]` events.

Workbench provides `inspect_workspace` (read-only) and `record_note` (mutating). After approved installation, MCP lists `plugin__workbench__inspect_workspace` and `plugin__workbench__record_note`. In a trusted Tiny Agent chat these are tools of the `tinyeditor` MCP server. Wire names preserve plugin-ID hyphens; inspect `tools/list` rather than assuming hyphens become underscores. Read-only metadata does not grant permissions; mark mutations false. Use [MCP client setup](AGENTS.md#connect-external-mcp-clients-tinyeditor---mcp) and [tool routing](../crates/tiny-agent/TINY_AGENT.md#add-a-webassembly-plugin-tool).

### Run without a window

The [tool-only Feature Lab package](../examples/plugin-all-features/headless/plugin.toml) is a runnable example. A headless plugin needs `plugin.toml`, `plugin.wasm`, the `agent` permission and `[[agent.tool]]` declarations. Omit views, statuses, menus and the `ui` permission when no GUI is needed. Use an `agent_tool` trigger for lazy loading; implement the same ABI as a GUI plugin. The supplied `agent` scaffold also includes a view, so remove those UI contributions for a tool-only package.

```sh
tinyeditor --plugin install --yes /absolute/my-plugin
tinyeditor --headless --trust /absolute/workspace
# In another terminal, connect an MCP client to this stdio command:
tinyeditor --mcp /absolute/workspace
```

`--yes` approves the package's declared capabilities; `--trust` trusts this workspace. The MCP process proxies requests to the running host. Installing alone does not start a workspace host. Headless workers start on agent-tool calls; GUI startup/editor/Git event subscriptions do not provide a background daemon scheduler. UI calls have the limitations in the [host API table](#complete-host-call-reference).

Tiny Agent registers the live host's plugin tools when its attached workspace is trusted. Restricted Tiny Agent sessions omit plugin tools; direct MCP clients can still use a restricted host's read-only plugin tools. The host rejects mutating tool calls there. An external MCP process follows the separate server configuration and permission flow below.

CLI install/update/uninstall reconciles live catalogs. Both GUI and headless hosts compare the verified **package digest**, so a changed Wasm module or asset retires the previous instance even when the manifest is unchanged. An ordinary uninstall retains scoped data; `--plugin uninstall --purge-data <id>` removes it. Test this with [Feature Lab's live lifecycle check](../examples/plugin-all-features/testing/check_live.py).

### Add instructions or an external server

`[agent.context] summary` contributes a summary to GUI workspace context. A file such as [Workbench's bundled guide](../examples/plugin-workbench/skills/SKILL.md) is a package asset, not an automatically activated skill. For a discoverable skill, create `<name>/SKILL.md` with YAML `name` and `description` under one of the [supported skill roots](../crates/tiny-agent/TINY_AGENT.md#add-a-skill); supporting resources remain inside that bundle. Activation requires consent. For remote sharing use `tinyeditor --share-skills /absolute/skills`.

An external MCP server is configured separately in **Settings → MCP Servers** and selected in a profile's `mcp_servers`, or declared in workspace `mcp.json`/`.agent/mcp.json`. See [personal and workspace server APIs](../crates/tiny-agent/TINY_AGENT.md#add-an-mcp-server). Installing a plugin does not install or authorize an external MCP server.

### Ship a theme

Theme assets are independent of Wasm and do not run logic. There is no theme-registration manifest field. Copy a `.toml`, `.json` or `.jsonc` theme directly into `$TINYEDITOR_HOME/themes/` (default `~/.tinyeditor/themes/`), then select its name in the theme picker or set `theme = "Feature Lab"` in personal `config.toml`. Plugin installation does not copy or select it. A headless process has no UI to recolor.

[Feature Lab's theme](../examples/plugin-all-features/themes/feature-lab.toml) demonstrates window, agent, Git and terminal colors. [The TOML parser](../crates/tiny-app/src/app/themes/toml_file.rs) defines all keys; [the loader](../crates/tiny-app/src/app/themes/mod.rs) accepts files up to 4 MiB; [the catalog](../crates/tiny-app/src/app/themes/catalog.rs) owns name resolution. `tinyeditor --install /absolute/theme-extension.vsix` or an unpacked VS Code extension folder imports theme colors through the [theme importer](../crates/tiny-app/src/app/themes/install.rs); it does not execute extension JavaScript.

### Change tool behavior with hooks

Package pure modules under `hooks/`, then explicitly select the installed plugin and module in a personal Tiny Agent API profile. Before-hooks can deny; after-hooks report and cannot undo an operation. These modules export `memory`, `alloc`, `eval` and import nothing. They cannot call plugin host operations or mutate tool arguments. Follow the [complete hook contract and example](AGENT_HOOKS.md), including filter routing, failure behavior, swarm inheritance and profile reconnection. CLI/ACP providers use their own hook systems.

## Examples and verification coverage

| Example | What to exercise | Existing automated evidence |
|---|---|---|
| [Polyglot](../examples/plugin-polyglot/plugin.toml) | Highlighting and LSP catalog without Wasm | [manifest and showcase tests](../crates/tiny-plugin/src/tests/audit_contract.rs) |
| [Radar](../examples/plugin-radar/src/lib.rs) | Scan markers, paired views, diagnostics, filter form, MCP | [Executable example tests](../crates/tiny-plugin/src/tests/examples.rs) |
| [Workbench](../examples/plugin-workbench/src/lib.rs) | Panels, all nine node kinds, two footer entries, menus, form, storage, edits, all 16 event subscriptions, two tools | [Host tests](../crates/tiny-app/src/host/tests.rs), [headless MCP tests](../crates/tiny-core/src/headless/tests/plugins.rs), [lifecycle tests](../crates/tiny-app/src/app/plugins/tests/audit_flows.rs) |
| [Agent hooks](../examples/agent-hooks/deny-write.wat) | Deny writes before execution; package and explicitly enable the module | [Evaluator](../crates/tiny-plugin/src/eval_pure.rs), [hook dispatch tests](../crates/tiny-agent/src/agent/tools/hooks/tests.rs) |
| [Panel](../examples/plugin-panel/src/lib.rs), [Todo](../examples/plugin-todo/src/lib.rs), [Summary](../examples/plugin-summary/src/lib.rs) | Legacy notifications, commands and reports | [Compatibility example tests](../crates/tiny-plugin/src/tests/examples.rs) |

Run from `tinyvscode/`:

```bash
slot() { OCTOCODE_LANE=plugin-check node ../packages/octocode-native/scripts/build-slot.cjs -- "$@"; }
node --test skills/create-plugin/scripts/tests/plugin-tool.test.mjs
slot cargo test -p tiny-plugin -p tiny-core -p tiny-agent -p tiny-app --no-fail-fast
```

The toolkit tests all six scaffold templates, schemas, signing/tampering, key protection, packing and view validation. Rust tests cover sandbox bounds, permissions, lifecycle, events, MCP routing and hook behavior. Passing these tests does not prove native window rendering or every external LSP/network service works on every platform.

For a GUI acceptance pass, install Workbench in an isolated test home, approve it, open rail/right/bottom views, use every widget, both footer items and context menus, submit preferences, inspect its event panel after file/Git changes, and call both MCP tools. Check light/dark themes, narrow windows, icon rendering, keyboard navigation, disable/re-enable, uninstall, restricted mode, stale revision refusal, and hook deny/allow paths. Use [behavioral testing](TESTING.md) for the broader suite.

## API and documentation index

| Contract | Authoritative reference |
|---|---|
| Manifest keys, defaults, validation | [Rust parser](../crates/tiny-plugin/src/manifest/mod.rs), [contribution types](../crates/tiny-plugin/src/manifest/types.rs), [toolkit schema](../skills/create-plugin/src/schema.mjs), [JSON Schema](../skills/create-plugin/assets/plugin-manifest-v1.schema.json) |
| Guest exports, host imports, memory ownership | [Export validator](../crates/tiny-plugin/src/wasm_check.rs), [linker](../crates/tiny-plugin/src/linker.rs), [runtime](../crates/tiny-plugin/src/runtime.rs), [working guest](../examples/plugin-workbench/src/lib.rs) |
| UI payloads and rendering | [ViewNode](../crates/tiny-plugin/src/view.rs), [renderer](../crates/tiny-app/src/shell/panels/plugin_widgets.rs), [UI operations](../crates/tiny-app/src/app/plugins/ui_ops/mod.rs) |
| Permissions and host requests | [Permission map](../crates/tiny-plugin/src/lib.rs), [host dispatcher](../crates/tiny-core/src/plugin_host/ops.rs), [storage/config/network/UI](../crates/tiny-core/src/plugin_host/ops_ext.rs) |
| Activation, events and lifecycle | [Triggers](../crates/tiny-core/src/plugin_host/triggers.rs), [worker](../crates/tiny-core/src/plugin_host/worker/mod.rs), [GUI events](../crates/tiny-app/src/app/plugins/events.rs) |
| Installation and signatures | [CLI](../crates/tiny-core/src/plugin_host/cli.rs), [package installer](../crates/tiny-plugin/src/package/mod.rs), [signature contract](../crates/tiny-plugin/src/sig.rs), [toolkit](../skills/create-plugin/README.md) |
| Agent tools, skills, external MCP | [Tiny Agent extension APIs](../crates/tiny-agent/TINY_AGENT.md), [plugin tool index](../crates/tiny-agent/src/mcp/plugin_tools.rs), [user setup](AGENTS.md) |
| Pure hooks and isolation | [Hooks](AGENT_HOOKS.md), [isolation](isolation.md), [hook module loader](../crates/tiny-plugin/src/hook_module.rs) |
| Language data and debug adapters | [Data types](../crates/tiny-plugin/src/data.rs), [Polyglot manifest](../examples/plugin-polyglot/plugin.toml) |
