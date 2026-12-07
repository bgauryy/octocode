Load when choosing `plugin.toml` fields, permissions, `host_permissions`, UI placements, keyboard shortcuts, triggers, or `[[on]]` events.

# Manifest v1 and Permissions

Installed layout under `~/.tinyeditor/plugins/<id>/` (or `plugins/<id>/` in `https://github.com/bgauryy/tiny-editor/plugins`):
- `plugin.toml` (`<= 1 MiB`), optional `plugin.wasm` (`<= 64 MiB`), optional `icon.png` (`<= 512 KiB`, `<= 128x128`), optional `pages/*.html` (`<= 1 MiB` each), optional `skills/*.md`, and `plugin.sig` (Ed25519 signature). Host writes `.install.toml` on install.

## Required top-level keys (`manifest_version = 1`)

```toml
manifest_version = 1
id = "gh-issues"                        # ^[a-z0-9][a-z0-9_-]{0,63}$
name = "GitHub Issues"
version = "0.1.0"                       # semver
description = "Right-panel issue queue, footer badge, and MCP triage tool."
author = "Publisher"
homepage = "https://github.com/bgauryy/tiny-editor"
icon = "icon.png"                       # relative PNG or single glyph e.g. "🔎"
form = "pages/settings.html"            # optional CSP-locked local HTML form
permissions = ["read:workspace", "storage", "ui", "events", "net:http", "agent"]
host_permissions = ["https://api.github.com/*"]
```

## Capabilities (`permissions`)

| Permission | Unlocks | Constraint |
|---|---|---|
| `read:workspace` | `fs.read`, `fs.list`, `editor.active`, `editor.read`, `editor.selection`, `git.status`, `git.diff` | Confined to workspace root; `.git/` and outside symlinks blocked |
| `write:editor` | `editor.apply_edit`, `editor.open` | Checks `expected_revision`; recorded as one undo step |
| `diagnostics` | `editor.set_diagnostics`, `editor.clear_diagnostics` | Up to `1,000` ranges; cleared automatically on disable/uninstall |
| `storage` | `storage.get`, `storage.set`, `storage.delete`, `storage.list` | `1 MiB` per `(plugin_id, scope)` for `"global"` and `"workspace"` |
| `ui` | `ui.notify`, `ui.open_panel`, `ui.open_form`, `ui.refresh_view` | Namespaced keys `plugin/<id>/...` |
| `events` | `[[on]]` subscriptions | Coalesced 64-slot worker queue |
| `net:http` | `net.fetch` via host `curl` | Requires `host_permissions` (`https://` or loopback `http://127.0.0.1:<port>/*`); blocks SSRF/private IPs and unapproved redirects |
| `agent` | `[[agent.tool]]`, `[agent.context]`, `skills/` over `tinyeditor --mcp` | Exposed as `plugin__<id>__<tool>`; non-`read_only` tools blocked in restricted folders |
| `terminal` | `terminal.propose` | Prompts user with exact command line before running |

## Contributions

- `[[trigger]]`: `kind = "startup" | "language" | "file_glob" | "command" | "view" | "agent_tool"`, `values = [...]` (runs post-Frame-1).
- `[[view]]`: `id`, `title`, `icon`, `placement = "side" | "right" | "bottom" | "rail"` (at most `1` `"rail"` slot per plugin; `"right"` joins the tabbed Right Panel).
- `[[status]]` (max `2`): `id`, `align = "left" | "right"`, `priority`, `tooltip`, `click = { kind = "command" | "toggle_view" | "open_form" | "menu", ... }`.
- `[[menu]]`: `where = "file" | "folder" | "editor" | "tab" | "change" | "search" | "terminal" | "status" | "panel" | "plugin_row"`, `command`, optional `when`.
- `[[keybinding]]`: `command`, `key = "Cmd/Ctrl+Alt+K"`, `when = "editor" | "files" | "terminal" | "always"` (never overrides user `[keys]` or core shortcuts).
- `[[on]]`: `event` (`file:opened|saved|closed|created|renamed|deleted`, `editor:active-changed|selection-changed`, `git:status-changed|committed|branch-switched`, `action:invoked`, `ui:notification|view-action|form-submitted`, `agent:tool-called`), optional `extensions` / `glob`.
- Legacy compatibility: omit `manifest_version` and set `api = 4` (`--template legacy-v4`) only when targeting pre-v1 builds.
