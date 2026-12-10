Load when choosing `plugin.toml` fields, permissions, `host_permissions`, UI placements, shortcuts, triggers, `[[on]]` events, or declarative `[[language]]` / `[[server]]` entries.

# Manifest v1 and permissions

Installed packages live under `$TINYEDITOR_HOME/plugins/<id>/` (default `~/.tinyeditor/plugins/<id>/`):
- `plugin.toml` (`<= 1 MiB`), `plugin.sig` (Ed25519 signature), optional `plugin.wasm` (`<= 64 MiB`), optional `icon.png` (`<= 256 KiB` for GUI loading, `<= 128x128`), optional `pages/*.html` (`<= 1 MiB` each), and optional skill bundles, hook modules and theme assets (separate activation).

## Top-level keys (`manifest_version = 1`)

```toml
manifest_version = 1
id = "gh-issues"                        # ^[a-z0-9][a-z0-9_-]{0,63}$
name = "GitHub Issues"
version = "0.1.0"                       # SemVer
description = "Right-panel issue queue, footer status, and MCP triage tool."
author = "Publisher"
homepage = "https://github.com/bgauryy/tiny-editor"
icon = "icon.png"                       # relative PNG or single glyph/emoji such as "🔎"
form = "pages/settings.html"            # optional CSP-locked HTML form
permissions = ["read:workspace", "storage", "ui", "events", "net:http", "agent"]
host_permissions = ["https://api.github.com/*"]
```

## Permissions

| Permission | Unlocks | Limits |
|---|---|---|
| `read:workspace` | `fs.read`, `fs.list`, `editor.active`, `editor.read`, `editor.selection`, `git.status`, `git.diff` | Confined to workspace root; blocks `.git/` and escaping symlinks; `4 MiB` read cap |
| `write:editor` | `editor.apply_edit`, `editor.open` | Checks `expected_revision`; records one undo step |
| `diagnostics` | `editor.set_diagnostics`, `editor.clear_diagnostics` | Up to `1,000` ranges; cleared on disable or uninstall |
| `storage` | `storage.get`, `storage.set`, `storage.delete`, `storage.list` | `1 MiB` per `(plugin_id, scope)` for `"global"` and `"workspace"` |
| `ui` | `ui.notify`, `ui.open_panel`, `ui.open_form`, `ui.refresh_view` | Keys namespaced under `plugin/<id>/...` |
| `events` | `[[on]]` subscriptions | Bounded 64-slot worker queue + coalesced snapshots |
| `net:http` | `net.fetch` (`curl`) | Requires `host_permissions` (`https://` or `http://127.0.0.1:<port>/*`); blocks SSRF IPs and unapproved redirects |
| `agent` | `[[agent.tool]]`, `[agent.context]` | Exposed on `tinyeditor --mcp` as `plugin__<id>__<tool>`; non-`read_only` tools blocked in restricted folders |
| `terminal` | `terminal.propose` | User confirms exact command before execution |

## Contributions

- `[[trigger]]`: `kind = "startup" | "language" | "file_glob" | "command" | "view" | "agent_tool"`, optional `values = [...]`.
- `[[view]]`: `id`, `title`, optional `icon`, `placement = "side" | "right" | "bottom" | "rail"` (at most one `"rail"` view per plugin).
- `[[status]]` (at most two): `id`, `align = "left" | "right"`, `priority`, optional `tooltip`, `click = { kind = "command" | "toggle_view" | "open_form" | "menu", ... }`.
- `[[menu]]`: `where = "file" | "folder" | "editor" | "tab" | "change" | "search" | "terminal" | "status" | "panel" | "plugin_row"`, `command`, optional `when`.
- `[[keybinding]]`: `command`, `key = "Cmd/Ctrl+Alt+K"`, `when = "editor" | "files" | "terminal" | "always"`.
- `[[on]]`: `event` (`file:opened|saved|closed|created|renamed|deleted`, `editor:active-changed|selection-changed`, `git:status-changed|committed|branch-switched`, `action:invoked`, `ui:notification|view-action|form-submitted`, `agent:tool-called`), optional `extensions` / `glob` / `commands`.
- Data packs (`--template data`, no `plugin.wasm`): declare `[[language]]` lexical highlighting rules and `[[server]]` LSP entries (`id`, `name`, `languages`, `extensions`, `program`, `args`, `runtime = "system" | "node" | "python" | "dotnet"`, plus at least one `[[server.install]]` recipe).

- `[[command]]` declares `id` and `title`. Menus reference it and choose `result = "tab" | "copy" | "notice" | "replace"`; replacement requires `where = "editor"` and `write:editor`.
- `[[snippet]]`: `extensions`, `prefix`, `body`, optional `description`; `[[adapter]]`: `name`, `languages`, `command` for an installed external debugger. No Wasm is needed for either. Unknown manifest fields are rejected.
