# tinyeditor Plugin Platform (`manifest_version = 1`)

`tinyeditor` plugins follow a Chrome-Extension-inspired package model: one self-contained folder per plugin under `~/.tinyeditor/plugins/<id>/`, governed by a strict `plugin.toml` manifest (`manifest_version = 1`), Ed25519 package signatures (`plugin.sig`), explicit install-time capability & network host consent (`PLUGIN_GRANTS`), a single extensible JSON-envelope WASM ABI (`tiny.call` / `tiny_event`), composable UI containers, and native MCP agent-tool exposure (`tinyeditor --mcp`).

For AI-assisted scaffolding, Zod validation, Ed25519 signing, and `.tinyplugin` packaging, load the bundled [`create-plugin`](../skills/create-plugin/SKILL.md) skill (`tinyvscode/skills/create-plugin/`).

---

## 1. Architecture & Crate Separation

```mermaid
flowchart TB
  zod["create-plugin (Zod v4 + Ed25519 CLI): scaffolds, validates plugin.toml/ViewNode/index.toml, signs plugin.sig"]
  cfg["tiny-config: PLUGIN_GRANTS, global & workspace PLUGIN_KV (state.redb), [plugins.<id>], [keys]"]
  plg["tiny-plugin: Manifest v1 + legacy api 2..4, Ed25519 sig.rs, package.rs installer, ViewNode, wasmi sandbox"]
  agt["tiny-agent: reads .agent-tools.json, exposes plugin__<id>__<tool> over stdio MCP + Unix socket"]
  app["tiny-app: PluginWorker queue, AppHost (fileops::confined + curl net.fetch), Rail/Right/Footer/Menu/WebTab UI"]

  zod -. "builds & verifies" .-> plg
  app --> plg
  app --> cfg
  app --> agt
```

Each crate owns one responsibility with zero circular dependencies:
- **`tiny-plugin`** parses and validates `plugin.toml` (`manifest_version = 1` + legacy `api = 2..4`), verifies `PACKAGE_SIG_V1` Ed25519 signatures, enforces `host_permissions` URL/SSRF rules, stages installs, and runs WASM under `200,000,000` fuel and `64 MiB` memory caps.
- **`tiny-config`** persists user consent (`PLUGIN_GRANTS`) and scoped plugin data (`PLUGIN_KV` in `state.redb`) plus read-only `[plugins]` / `[plugins.<id>]` / `[keys]` settings from `~/.tinyeditor/config.toml`.
- **`tiny-agent`** reads `~/.tinyeditor/plugins/.agent-tools.json` so `tinyeditor --mcp` serves `tools/list` in `< 0.2 ms` even when no window is open, without linking `wasmi`, `toml`, or `redb`.
- **`tiny-app`** runs one serialized `PluginWorker` per active plugin, bridges UI/editor operations via bounded `Ticket` replies, renders declarative UI slots, and mediates `net.fetch` via OS `curl --config -`.

---

## 2. Package Layout & Zod Manifest Contract

Every installed plugin lives in `~/.tinyeditor/plugins/<id>/` (override via `$TINYEDITOR_PLUGINS`):

```text
~/.tinyeditor/plugins/<id>/
├── plugin.toml          # Required: manifest_version = 1 (validated by Zod & Rust serde)
├── plugin.sig           # Ed25519 signature over PACKAGE_SIG_V1 SHA-256 tree digest
├── plugin.wasm          # Optional: wasm32-unknown-unknown module (<= 64 MiB; omitted for data-only plugins)
├── icon.png             # Optional: <= 128x128 PNG logo (<= 512 KiB) or Unicode glyph in plugin.toml
├── pages/               # Optional: CSP-sandboxed local HTML forms (<= 1 MiB per page)
│   └── settings.html
├── skills/              # Optional: SKILL.md guides surfaced to MCP coding agents
│   └── SKILL.md
└── .install.toml        # Host-written provenance receipt (source, sha256, signer_pubkey, trust_tier)
```

### Dual Validation: Zod (`create-plugin`) + Rust (`tiny-plugin`)

Authoring, CI, and registry PRs validate `plugin.toml`, `plugin.sig`, `ViewNode[]` JSON, and `plugins/index.toml` through **Zod v4** (`tinyvscode/skills/create-plugin/src/schema.mjs`, exported as JSON Schema at `tinyvscode/skills/create-plugin/assets/plugin-manifest-v1.schema.json`):

```bash
node tinyvscode/skills/create-plugin/scripts/plugin-tool.mjs validate --dir ./my-plugin --strict
node tinyvscode/skills/create-plugin/scripts/plugin-tool.mjs schema --out ./plugin-manifest-v1.schema.json
```

Both Zod (`z.strictObject` + `superRefine`) and Rust (`#[serde(deny_unknown_fields)]` + `PluginManifest::parse`) enforce identical invariants:
- `id` matches `^[a-z0-9][a-z0-9_-]{0,63}$`; `version` is valid SemVer; `homepage` uses `https://`.
- Unknown fields are rejected immediately so manifest typos never fail silently.
- `"net:http"` requires non-empty `host_permissions` (`https://<domain>/<path>*` or loopback `http://127.0.0.1:<port>/*`), rejecting private LAN and cloud metadata IPs (`169.254.*`, `10.*`, `192.168.*`, `172.16-31.*`).
- Every `[[keybinding]]` and `[[menu]]` references a declared `[[command]]` of the same plugin.
- `[[on]]` requires `"events"` permission; `[agent]` / `[[agent.tool]]` requires `"agent"` permission; `result = "replace"` requires `"write:editor"` and `where = "editor"`.
- At most `1` `placement = "rail"` view and at most `2` `[[status]]` footer items per plugin.

---

## 3. Installation, Ed25519 Signing, Consent & Uninstall

### Sources
1. **Official Formal Catalog (`https://github.com/bgauryy/tiny-editor/plugins`):**
   - `tinyeditor --plugin install <id>` (or `registry:<id>` in the Plugins sidebar) fetches `plugins/index.toml` from `https://raw.githubusercontent.com/bgauryy/tiny-editor/main/plugins/index.toml` (override via `TINYEDITOR_PLUGIN_REGISTRY` or `[plugins] registry_url`).
   - Requires a `VerifiedOfficial` Ed25519 signature matching `TINYEDITOR_OFFICIAL_PUBKEYS`.
2. **GitHub Repositories (`github:<owner>/<repo>[@<tag>]` or `https://github.com/...`):**
   - Downloads release `.tinyplugin` / `.tar.gz` / `.zip` into `.partial/<nonce>/`, verifies symlink containment (`verify_contained_tree`), checks `plugin.sig` (`VerifiedAuthor`), and pins `signer_pubkey` in `PLUGIN_GRANTS` (TOFU key continuity: future updates signed by a different key are rejected).
3. **Local Folder or Archive (`/path/to/plugin` or `--dev /path/to/plugin`):**
   - Copies/unpacks into `~/.tinyeditor/plugins/<id>/` (or links in `--dev` mode, badged `⚠ Unsigned` if unsigned).

### Upgrades never leave a plugin half-installed
- Staging (`<plugins_dir>/.partial/`) verifies the whole candidate before anything installed changes.
- A commit holds the plugin's update lock (`<plugins_dir>/.<id>.lock`, an OS file lock released if the process dies), so updates and uninstalls of one plugin run one at a time.
- It builds the complete replacement, `.install.toml` receipt included, as `.<id>.new` on the same filesystem, then swaps by rename: `<id>` → `.<id>.old`, `.<id>.new` → `<id>`, then removes `.<id>.old`. If a step fails, `.<id>.old` is moved back and the previous version keeps working.
- After a crash, the next discovery (window start or any `--plugin` command) recovers: `.<id>.old` without `<id>` is restored, `.<id>.old` beside `<id>` is removed, and a leftover `.<id>.new` is deleted.

### Pre-Activation Consent & Escalation Guard
Before enabling an installed or updated plugin, `tinyeditor` displays its **Trust Tier**, **Permissions**, **`host_permissions` domains**, and **UI/Menu/Key/Agent Contributions**. Approval is stored in `PLUGIN_GRANTS` (`state.redb`). If an update adds any unapproved permission or `host_permissions` domain, the plugin pauses in `NeedsApproval` until the user reviews the diff.

### Enable / Disable / Uninstall
- Toggle `[On/Off]` or click `[🗑 Uninstall]` in `SideView::Plugins`, or run:
  ```bash
  tinyeditor --plugin list
  tinyeditor --plugin install <source>
  tinyeditor --plugin uninstall <id> [--purge-data]
  tinyeditor --plugin check <dir>
  ```
- Uninstalling stops `PluginWorker`, kills any in-flight `net.fetch` process group, clears UI views, shortcuts, inline diagnostics, and `.agent-tools.json` entries, moves the package to `~/.tinyeditor/trash/`, and wipes `PLUGIN_KV` when `--purge-data` (or "Also delete saved plugin data") is selected.

---

## 4. Data Flow & Scoped Storage

```mermaid
sequenceDiagram
  participant W as WASM Plugin (wasmi)
  participant PW as PluginWorker Thread
  participant H as AppHost (host.rs)
  participant S as Store (state.redb)
  participant UI as App UI Thread

  W->>PW: tiny.call("storage.set", {"scope":"workspace","key":"state","value":{...}})
  PW->>H: check Grant("storage")
  H->>S: plugin_set_scoped(id, Workspace(root), "state", bytes) [<= 1 MiB]
  S-->>W: {"ok":true}

  W->>PW: tiny.call("editor.apply_edit", {"path":"src/lib.rs","expected_revision":12,"edits":[...]})
  PW->>H: check Grant("write:editor") + fileops::confined("src/lib.rs")
  H->>UI: Msg::PluginHost(Ticket, ApplyEdit)
  UI->>UI: verify Editor.revision == 12 -> apply 1 History undo step
  UI-->>W: {"ok":true,"revision":13} (or {"ok":false,"code":"stale_revision"})
```

- **Global vs Workspace `PLUGIN_KV`:**
  - `scope = "global"` keys as `g\0<plugin_id>\0<key>` (`1 MiB` quota).
  - `scope = "workspace"` keys as `w\0<plugin_id>\0<folder_key>\0<key>` (`1 MiB` quota per repo).
- **Read-Only User Config:** Users place settings under `[plugins.<id>]` in `~/.tinyeditor/config.toml`; plugins read them via `tiny.call("config.get", {"key":"..."})`.
- **Workspace Confinement:** All `fs.*` and `editor.*` paths resolve through `fileops::confined(root, rel_path)`—blocking `..`, escaping symlinks, and `.git/` internals uniformly.

---

## 5. UI Building Blocks

1. **Extension Manager (`SideView::Plugins`):** Search/install bar, pending consent banner, installed plugin cards with PNG/glyph icon, version, trust badge, permissions summary, `[⚙]` form button, enable toggle, and uninstall button.
2. **Left Activity Rail (`placement = "rail"`, max `1` per plugin):** Adds an icon button to the left rail opening the plugin's dedicated sidebar view.
3. **Tabbed Right Panel (`placement = "right"`):** Shared tab bar alongside Agent Activity (`[Activity] [🔎 Review] ⋯ ×`), persisted in `Session`, with a `⋯` panel menu (`MenuPlace::Panel`).
4. **Declarative `ViewNode` Controls:** `tiny_view` returns a JSON array of `heading`, `markdown` (rendered natively via `md_view.rs`), `row`, `button`, `toggle`, `input`, `select`, `badge`, and `code` nodes. User interactions emit `ui:view-action` (`{ view, id, value }`) to `tiny_event` and refresh the view.
5. **Interactive Footer (`[[status]]`, max `2`) & Dropdown Menus:** Left- or right-aligned status items sorted by `priority`. Clicking triggers `command`, `toggle_view`, `open_form`, or opens an anchored `Popup::menu` dropdown populated from `[[menu]] where = "status"`.
6. **Context & Action Menus (`[[menu]]`):** Supports `file`, `folder`, `editor`, `tab`, `change`, `search`, `terminal`, `status`, `panel`, and `plugin_row`.
7. **Sandboxed Local HTML Forms (`form = "pages/..."`):** Rendered in `WebTab` via `wry::WebViewBuilder::with_html` under `Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; img-src data:; form-action tinyplugin:`. All `http:`/`https:`/`file:` navigations are blocked; `<form action="tinyplugin://submit">` decodes fields into JSON and dispatches `ui:form-submitted` to `tiny_event`.

---

## 6. Event Handling & Lazy Activation (`PluginWorker`)

- **Zero Pre-Frame-1 Work:** Window startup paints Frame 1 before scanning manifests; WASM compiles lazily only when a `[[trigger]]` (`startup`, `language`, `file_glob`, `command`, `view`, `agent_tool`) matches.
- **One activation path, one instance at a time:** the first command, event, view, startup trigger or MCP tool call starts one background activation (manifest read and module preparation never run on the UI thread); work that arrives meanwhile waits in a bounded per-plugin list (`64` discrete jobs, plus the newest snapshot of each kind and each view to render). Each instance has a generation. Disable, reload, uninstall, upgrade and faults retire it: its worker stops at its next job, and an activation result, worker reply or host message tagged with a retired generation is dropped. Reloading one plugin rediscovers the list but keeps every other plugin's running instance; work queued for the reloaded plugin moves to its new instance.
- **Installs and uninstalls run off the UI thread,** one at a time per plugin (a second change of the same plugin waits for the first); the plugin's instance is retired while its files change. A grant that cannot be saved or removed is reported.
- **Guest buffer ownership:** one worker calls a plugin's exports one at a time on one instance, which lives until that instance is retired.
  - *Inputs:* before an export runs, the host allocates each argument with the plugin's `tiny_alloc(len)` (exactly `len` bytes), copies it in and passes `(ptr, len)`. The export owns those buffers and frees them (`Box::from_raw`), used or not. The host looks the export up first, so a missing export allocates nothing. A buffer a host import returns packed is also allocated by `tiny_alloc` and owned by the plugin.
  - *Reply:* an export returns `(ptr << 32) | len` pointing at a guest-owned reply buffer that is valid until the next export call. The host copies the bytes as soon as the call returns (at most `4 MiB`). Plugins keep one reusable reply buffer and must not leak one per call; the bundled examples and the `create-plugin` scaffolds do this, and `tiny-plugin` tests assert committed guest pages stay flat across 1,000 repeated calls after warm-up.
- **Bounded Per-Plugin Queue (`64` slots):** a command, menu entry, notification click or event that finds the queue full is refused, never dropped silently: the user sees one notice per plugin, replaced in place, with the refused count (an MCP call gets a "busy" error).
  - **Coalesced Snapshots and views:** `editor:active-changed`, `editor:selection-changed`, `git:status-changed` and view refreshes need no queue slot: the newest snapshot of each kind (and one render per view) is kept and delivered after the job the worker is running, so the last snapshot arrives even when input stops while the queue is full.
  - **FIFO Lifecycle Events:** `file:opened`, `file:saved`, `file:closed`, `file:created`, `file:renamed`, `file:deleted`, `git:committed`, `git:branch-switched`, `action:invoked`, `ui:notification`, `ui:view-action`, `ui:form-submitted`, and `agent:tool-called` match manifest `extensions`/`glob`/`commands` filters before waking `PluginWorker`.

---

## 7. Scoped Network (`net:http` + `host_permissions`)

- Declared in `plugin.toml` via `permissions = ["net:http"]` and `host_permissions = ["https://api.github.com/*"]`.
- Invoked via `tiny.call("net.fetch", {"url":"...","method":"GET","headers":{...},"body":"...","timeout_ms":10000})`.
- Executed on `PluginWorker` via OS `curl --proto '=https,http' --max-redirs 0 --max-filesize 4194304 --connect-timeout 5 --config -`:
  - Passing URL and headers via `stdin` (`--config -`) keeps API tokens invisible to `ps`; request bodies stream from `0600` files inside `<home>/run/net` (`0700`) and are removed by an RAII guard on every exit path.
  - Every hop resolves DNS in Rust, rejects loopback/private/link-local/CGNAT/ULA/IPv4-mapped SSRF addresses (`is_blocked_ssrf_ip`), and pins `curl` to the verified IP via `connect-to = "<host>:<port>:<ip>:<port>"` so DNS rebinding between check and connect cannot escape `host_permissions`.
  - `curl` runs in a dedicated process group (`own_group`); timeouts, plugin retirement, or uninstall terminate the entire group immediately.
  - Every `3xx` redirect (`<= 5` hops) is re-checked in Rust against `host_permissions` and SSRF IP denylists before following.
  - In **restricted** (untrusted) workspace folders, `net.fetch` is blocked for plugins that also hold `read:workspace`.

---

## 8. Plugin as Agent-Support (`tinyeditor --mcp`)

Plugins with `"agent"` permission declare MCP tools and context in `plugin.toml`:

```toml
[[agent.tool]]
name = "list_findings"
description = "Return open review findings for the active repository."
read_only = true
input_schema = { type = "object", properties = { path = { type = "string" } }, additionalProperties = false }

[agent.context]
summary = "Tracks inline review findings and checklist items."
```

- The window and `tinyeditor --plugin install|uninstall` rewrite `~/.tinyeditor/plugins/.agent-tools.json` from the enabled plugins (one builder, `host::tool_index::agent_tool_specs`) whenever plugins load, toggle, install or uninstall; the CLI and the window report a failed index write, and a plugin fault also removes its tools. Each entry records its `plugin_dir`, and a proxy never lists a tool whose `<plugin_dir>/plugin.toml` is gone.
- `tinyeditor --mcp` merges those specs into `tools/list` as `plugin__<id_underscored>__<tool_name>`, validates arguments against `input_schema`, forwards calls over the window's Unix socket to `PluginWorker` (`tiny_event("agent:tool", ...)`) and waits up to `15 s`. A call that could not run says so distinctly, so a retry of a state-changing tool is informed: *busy* (refused, did not run), *cancelled before it started* (withdrawn at dequeue, did not run), *started, outcome unknown* (timed out while running) or *plugin stopped* (with whether it had started). It refuses non-`read_only` tools in restricted folders, and includes `[agent.context]` + `skills/*.md` paths in `context`.
