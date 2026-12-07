Load when designing plugin data storage/settings, choosing UI slots (Left Rail, tabbed Right Panel, Footer dropdowns, Menus, Forms), editing buffers, or handling `[[trigger]]` and `[[on]]` events.

# Data Flow, UI Surfaces, and Event Handling

## 1. Data flow & isolation

- **Workspace vs Global KV (`state.redb` `PLUGIN_KV`):**
  - `tiny.call("storage.set", {"scope":"workspace","key":"k","value":...})` isolates state per repository (`folder_key(root)`), capped at `1 MiB` per `(plugin_id, scope)`.
  - `"scope":"global"` shares preferences across all open repositories (`1 MiB` cap).
- **User configuration (`~/.tinyeditor/config.toml`):**
  - Users edit `[plugins.<id>]` in `config.toml`; plugins read keys via `tiny.call("config.get", {"key":"..."})` (read-only).
- **Path confinement:** Every relative workspace path passes through `fileops::confined`—outside symlinks, `..`, and `.git/` internals return `permission_denied`.

## 2. UI surfaces & interaction routing

| Surface | Manifest declaration | How it renders & dispatches back |
|---|---|---|
| **Plugins Manager** | Automatic (`plugin.toml`) | Card in `SideView::Plugins`: icon, trust badge (`✓ Official` / `✓ Signed` / `⚠ Unsigned`), permissions, `host_permissions`, `[⚙ Form]`, `[Enable/Disable]`, `[Uninstall]` |
| **Left Rail** | `[[view]] placement = "rail"` (max `1`) | Adds plugin icon to the left activity rail; opens the plugin's custom side view |
| **Right Panel** | `[[view]] placement = "right"` | Joins the **tabbed** Right Panel header alongside Agent Activity; renders `ViewNode[]` JSON (`heading`, `markdown`, `row`, `button`, `toggle`, `input`, `select`, `badge`, `code`) |
| **Bottom Panel** | `[[view]] placement = "bottom"` | Tab in the bottom panel alongside Terminal and Problems |
| **Footer Bar** | `[[status]]` (max `2`, `left` or `right`) | Shows 1-line status text; clicking triggers `command`, `toggle_view`, `open_form`, or an anchored `Popup::menu` dropdown (`[[menu]] where = "status"`) |
| **Menus** | `[[menu]] where = "..."` | Injects entries into `file`, `folder`, `editor`, `tab`, `change`, `search`, `terminal`, `status`, `panel`, or `plugin_row` menus |
| **Local HTML Form** | `form = "pages/settings.html"` | Opens in `WebTab` with `default-src 'none'` CSP; `<form action="tinyplugin://submit">` sends `ui:form-submitted` JSON to `tiny_event` |

Validate `tiny_view` JSON payloads with Zod before shipping:
```bash
node <skill-folder>/scripts/plugin-tool.mjs validate-view --file <view.json>
```

## 3. Editor edits, diagnostics, and shortcuts

- **Safe edits:** Read `{ text, revision, dirty }` via `editor.read`, then pass `expected_revision` to `editor.apply_edit`. If the user typed concurrently, the host returns `"stale_revision"` instead of clobbering keystrokes; accepted edits group into **one** `Cmd/Ctrl+Z` undo step.
- **Diagnostics:** `editor.set_diagnostics` draws inline wavy underlines and updates status-bar problem counts; auto-cleared on disable or uninstall.
- **Shortcuts:** Precedence is **user `[keys]` in `config.toml` > built-in `COMMANDS` > plugin `[[keybinding]]`**.

## 4. Lazy triggers & coalesced event bus (`PluginWorker`)

- **Post-Frame-1 lazy start:** `plugin.wasm` stays uncompiled until a `[[trigger]]` (`startup`, `language`, `file_glob`, `command`, `view`, `agent_tool`) matches.
- **Per-plugin `PluginWorker` (`capacity = 64`):**
  - *Snapshot events* (`editor:active-changed`, `editor:selection-changed`, `git:status-changed`) coalesce in place so rapid cursor moves never backlog WASM.
  - *Lifecycle events* (`file:opened|saved|closed|created|renamed|deleted`, `git:committed|branch-switched`, `action:invoked`, `ui:notification|view-action|form-submitted`, `agent:tool-called`) filter against manifest `extensions`/`glob`/`commands` before waking the worker in FIFO order.
