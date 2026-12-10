Load when wiring plugin storage, settings, UI slots, buffer edits, diagnostics, or `[[trigger]]` / `[[on]]` events.

# Data flow, UI surfaces, and event handling

## Data isolation

- **`PLUGIN_KV` (`state.redb`):** `storage.set` with `"scope": "workspace"` isolates UTF-8 string values per repository (`<= 1 MiB`); `"scope": "global"` shares state across workspaces (`<= 1 MiB`).
- **Read-only settings (`config.toml`):** Users set keys under `[plugins.<id>]`; plugins read them with `config.get`.
- **Path confinement:** Relative workspace paths pass through `fileops::confined`; `..`, outside symlinks, and `.git/` return `confined_path`.

## UI surfaces

| Surface | Manifest key | Behavior |
|---|---|---|
| Plugins view | Automatic | Shows PNG or color-emoji/glyph icon, trust badge, permissions, settings button, enable switch, and uninstall action. |
| Left rail | `[[view]] placement = "rail"` (`<= 1`) | Adds a rail icon opening the plugin's sidebar view. |
| Side view | `[[view]] placement = "side"` | Adds a plugin side view. |
| Right panel | `[[view]] placement = "right"` | Adds a tab to the Right Panel rendering `ViewNode[]` JSON. |
| Bottom panel | `[[view]] placement = "bottom"` | Adds a tab beside Terminal and Problems. |
| Status footer | `[[status]]` (`<= 2`) | Aligns `left` or `right`; click runs `command`, `toggle_view`, `open_form`, or opens a `where = "status"` menu. |
| Menus | `[[menu]] where = "..."` | Adds actions to `file`, `folder`, `editor`, `tab`, `change`, `search`, `terminal`, `status`, `panel`, or `plugin_row`. |
| Local HTML form | `form = "pages/settings.html"` | Opens in `WebTab` with `default-src 'none'` CSP; submitting `tinyplugin://submit` sends `ui:form-submitted`. |

Validate rendered `ViewNode[]` payloads with:

```bash
node <skill-folder>/scripts/plugin-tool.mjs validate-view --file <view.json>
```

## Editor edits, diagnostics, and shortcuts

- **Revision-checked edits:** Open the target file (`editor.open`), read `{ text, revision, dirty }` (`editor.read`), then call `editor.apply_edit` with `expected_revision`, `start_char`, `end_char`, and `replacement`. Concurrent user edits return `"conflict"`; applied edits record one undo step.
- **Diagnostics:** `editor.set_diagnostics` requires `"diagnostics": [...]` and updates inline underlines and status counts; `editor.clear_diagnostics` clears them.
- **Shortcut precedence:** User `[keys]` in `config.toml` > built-in commands > plugin `[[keybinding]]`.

## Lazy triggers and event queue

- `plugin.wasm` compiles after Frame 1 only when a `[[trigger]]` matches.
- Snapshot events (`editor:active-changed`, `editor:selection-changed`, `git:status-changed`) and view renders coalesce in place.
- Lifecycle events (`file:opened|saved|closed|created|renamed|deleted`, `git:committed|branch-switched`, `action:invoked`, `ui:notification|view-action|form-submitted`, `agent:tool-called`) match manifest filters before entering the 64-slot FIFO queue; `git:committed` and `git:branch-switched` fire only after the Git command succeeds.

Icons: set top-level `icon` to a glyph/emoji or package-relative PNG; the default file is `icon.png`. Use at most 128×128 and 256 KiB (the toolkit accepts 512 KiB, but the GUI does not). `[[view]].icon` supplies a glyph. Forms allow inline CSS and data images, not scripts or remote dependencies. There is no image widget or API to replace built-in icons.

Widget callbacks are `ui:view-action` with `view`, `id`, `kind` and, for input/toggle/select, `value`. Update state, then call `ui.refresh_view`. Notification buttons emit `ui:notification`; forms emit `ui:form-submitted` with `{"form":"submit","values":{...}}`.
