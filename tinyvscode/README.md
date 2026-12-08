# `tinyeditor`

Native single-binary code editor, line/hunk Git client, persistent multi-pane terminal, in-process `ripgrep` search, language-server client, WebAssembly plugin host, and MCP/ACP coding-agent bridge.

| Topic | Reference |
|---|---|
| Documentation index | [All user guides](docs/README.md) |
| Features, workspaces, Git, terminals, and `config.toml` | [Features and workflows](docs/FEATURES.md) · [Build and run](#build-and-run) · [Keys](#keys) · [Saving and undo](#saving-and-undo) |
| Architecture, roots, flows, and efficiency | [Architecture and efficiency](docs/ARCHITECTURE.md) |
| Coding agents (MCP, ACP, build QoS, and sandboxes) | [Coding agents guide](docs/AGENTS.md) · [Quick setup](#coding-agents-mcp-and-acp) |
| Plugins | [Plugin platform](docs/PLUGINS.md) · [`create-plugin` skill](skills/create-plugin/SKILL.md) · [CLI quick reference](#plugins) |
| Contributor and agent engineering rules | [Workspace engineering rules](AGENTS.md) |
| Install and publish | [Release tinyeditor](docs/RELEASING.md) |

## Build and run

Prerequisites: Rust 1.95 or newer and `git` on `PATH`.

```bash
./build.sh                                       # build release binary (target/release/tinyeditor)
./build.sh --dev                                 # build fast incremental debug binary
./build.sh --app                                 # build release + dist/Tinyeditor.app & DMG (macOS)

./start.sh                                       # start built release binary on current folder
./start.sh --welcome                             # open Welcome screen
./start.sh --trust /path/to/project              # open and trust a folder or .code-workspace
./start.sh -r /path/to/file.rs                   # open in active window
./start.sh -d --trust /path/to/project           # launch detached in background
./start.sh --dev --trust /path/to/project        # launch target/debug/tinyeditor
```

Direct binary modes (`cargo build --release`):

```bash
target/release/tinyeditor [--trust] [FOLDER]     # open editor window
target/release/tinyeditor --headless [FOLDER]    # headless workspace daemon (no GUI/OpenGL)
target/release/tinyeditor --welcome              # Welcome screen
target/release/tinyeditor -r [PATH]              # reuse open window
target/release/tinyeditor --mcp [FOLDER]         # stdio MCP server for coding agents
target/release/tinyeditor --pty-daemon           # background PTY persistence host
target/release/tinyeditor --plugin <subcommand>  # list | install | uninstall | keygen | sign | check
target/release/tinyeditor --sandbox <subcommand> # create [--name ID] | list | remove <ID>
target/release/tinyeditor --install <path>       # import color themes from VS Code folder or .vsix
```

## What it does

| Area | Capabilities |
|---|---|
| Source Control | Staged and working-tree changes; literal-path stage, unstage, and discard per file, hunk, or selected lines (`F7` / `Shift+F7`); commit, amend, branches, stash/pop, fast-forward pull, push, and recent commit diffs. |
| Terminals | Persistent PTY tabs (`--pty-daemon` + `state.redb` scrollback), splits, 256/true color, Unicode/RTL/CJK/emoji/IME, procedural box/Braille/Powerline glyphs, Kitty and iTerm2 inline images, `OSC 8` links, `OSC 133` prompt marks, `OSC 7501` status telemetry, and terminal search. |
| Search | Streaming in-process `ripgrep` search across workspace roots and unsaved open buffers (`5,000`-match cap with overflow disclosure); smart case, whole word, and regular expressions. |
| Editor and files | Table-driven syntax coloring (~30 built-in + plugin languages), `<= 16 MiB` `PieceBuffer` editable UTF-8 tabs, `<= 64 MiB` virtualized read-only viewer, one-click merge-conflict resolution, Markdown/HTML/SVG/image/PDF `WebTab` previews, and multi-root `.code-workspace` support. |
| Language servers | Diagnostics, go to definition (`F12`), find references (`Shift+F12`), hold-pointer documentation, completion, signature help, workspace/document symbols, quick fixes (`Cmd/Ctrl+.`), and guided server installation into `~/.tinyeditor/servers/`. |
| Plugins | Signed `manifest_version = 1` packages (and legacy `api = 2..4`) running on `wasmi` with explicit permission and `host_permissions` consent, declarative panels, status items, menus, CSP HTML forms, and MCP tools. |
| Sessions and trust | Per-workspace serialized session restore (tabs, splits, panels, terminals), stack profiles (`profiles/<name>/`), restricted mode for untrusted folders, and `7`-day / `1 GiB` undoable file trash. |

### Coding agents (MCP and ACP)

Open **File → Settings** to configure installed CLIs, API providers and models, MCP servers and credentials. Choose a profile in the right panel. **Open Chat as Editor** moves the conversation into an editor tab. [Connection setup and headless commands](docs/AGENTS.md#connect-from-settings)

Press `Cmd/Ctrl+L` (**Agent: Open**) to start or focus `[agent] command` (default `claude`):
- `protocol = "terminal"` (default): starts the agent in a PTY tab with `TINYEDITOR_SOCKET` set alongside the **Activity** panel and changeset revert controls.
- `protocol = "acp"`: connects over Agent Client Protocol v1 to the native **Agent** panel (streamed Markdown, tool calls, session resume, permission prompts, and non-PTY `ExecGovernor` command execution).

Register `tinyeditor --mcp` with any MCP client (for example, `claude mcp add tinyeditor -- tinyeditor --mcp`). It answers `initialize` and `tools/list` immediately and forwards calls over the window's `0700` socket (`3 s` connect budget):

| Tool | Behavior |
|---|---|
| `read` | Reads open unsaved buffers or streams closed disk files by line (`line`, `limit`), returning `totalLines` and a `<len>:<fnv1a64>` compare-and-swap `revision` token. |
| `search` | Searches disk files and unsaved tabs with pagination (`offset` / `nextOffset`) and carries `unreadBeyond` through the final page when capped at `5,000` hits. |
| `edit` | Replaces one exact occurrence through the editor or confined disk lock, checking optional `expectedRevision`. |
| `write` | Creates or replaces a confined workspace file, refusing to overwrite dirty tabs without matching `expectedRevision`. |
| `context` | Returns workspace roots, open/active tabs, selected Git change, restricted mode, and enabled plugin context/skills. |
| `diagnostics` | Reads live LSP and plugin diagnostics (`error`, `warning`, `info`, `hint`) with optional wait and paging. |
| `lsp` | Queries `symbols`, `definition`, `hover`, `references`, and `documentSymbols` without stealing focus. |
| `open` | Opens a file or diff at `line` in the background without taking keyboard focus. |
| `notify` | Displays an interactive toast with buttons and returns the chosen button `id` or `dismissed`. |
| `wasm_eval` | Runs a pure WebAssembly module (`wasmBase64` or `wasmPath`) in a fuel- and memory-bounded sandbox. |
| `plugin__<id>__<tool>` | Dispatches enabled plugin MCP tools (`read_only` enforced in restricted folders). |

## Trust

Untrusted folders open in **restricted mode**:
- Disables `core.fsmonitor`, Git hooks, `gpg.program`, text converters, commit, fetch, pull, and push; skips repositories that define Git content `filter` drivers.
- Blocks automatic shells, tasks, language servers, local HTML/SVG/PDF previews, plugin terminal proposals, non-`read_only` plugin MCP tools, and `net.fetch` when combined with `read:workspace`.
- Lift restricted mode with `--trust`, **Trust This Folder** in the Command Palette, or the sidebar prompt.

## Keys

Run `tinyeditor --keys` or press `Cmd/Ctrl+Shift+P` for the full Command Palette.

| Key | Action |
|---|---|
| Cmd/Ctrl+Shift+P | Show all commands |
| Cmd/Ctrl+P | Go to file (`app.rs:120` opens at line `120`) |
| Cmd/Ctrl+T | Go to symbol in workspace |
| Cmd/Ctrl+Alt+P | Switch project or `.code-workspace` in this window |
| Cmd/Ctrl+D | Select word or add next matching occurrence |
| Tab / Shift+Tab | Indent / outdent the selected lines (one level at the caret with no selection) |
| Cmd/Ctrl+] | Indent line |
| Cmd/Ctrl+[ | Outdent line |
| Cmd/Ctrl+/ | Toggle line comment |
| Alt+Shift+A | Toggle block comment |
| Alt+⏶ | Move line up |
| Alt+⏷ | Move line down |
| Alt+Shift+⏶ | Copy line up |
| Alt+Shift+⏷ | Copy line down |
| Cmd/Ctrl+Shift+K | Delete line |
| Alt+Shift+F | Format document through the language server (**Format Selection** in the palette) |
| Cmd/Ctrl+Alt+[ | Fold the region at the caret (**Fold All** in the palette) |
| Cmd/Ctrl+Alt+] | Unfold the region at the caret (**Unfold All** in the palette) |
| Alt+click | Add a cursor (click a cursor again to remove it) |
| Shift+F10 | Open the context menu of the focused row, tab or editor |
| Cmd/Ctrl+N | New file in the open folder |
| Cmd/Ctrl+Shift+N | Open a new `tinyeditor` window |
| Cmd/Ctrl+O | Open a file, folder, or `.code-workspace` |
| Cmd/Ctrl+Alt+O | Open a folder in this window |
| Cmd/Ctrl+Shift+F | Search in files |
| Cmd/Ctrl+Shift+H | Replace in files |
| Cmd/Ctrl+F | Find in active editor (or terminal while focused) |
| Cmd/Ctrl+Alt+F | Find and replace in active editor |
| Cmd/Ctrl+Shift+O | Go to symbol in active editor (`@` in Quick Open) |
| Ctrl+G | Go to `:line[:column]` in active editor |
| Cmd/Ctrl+Shift+B | Run task (`[tasks]`, `.vscode/tasks.json`, or auto-detected CLI tasks) |
| Cmd/Ctrl+Shift+T | Run active file or workspace tests |
| Cmd/Ctrl+Shift+V | Preview Markdown, HTML, or SVG |
| Cmd/Ctrl+S | Save active file |
| Cmd/Ctrl+Shift+S | Save active file as a new path |
| Cmd/Ctrl+Alt+S | Save all open files |
| Cmd/Ctrl+Z | Undo (editor text, or last file operation in Files view) |
| Cmd/Ctrl+Shift+Z | Redo in editor (`Cmd/Ctrl+Y` too) |
| Cmd/Ctrl+W | Close tab |
| Cmd/Ctrl+Shift+W | Close window |
| Ctrl+Tab | Next tab |
| Ctrl+Shift+Tab | Previous tab |
| Cmd/Ctrl+Alt+⏴ | Go back across files and workspaces |
| Cmd/Ctrl+Alt+⏵ | Go forward |
| F2 | Rename selected entry in Files view |
| F7 | Next diff hunk |
| Shift+F7 | Previous diff hunk |
| F12 | Go to definition |
| Shift+F12 | Find references |
| Cmd/Ctrl+. | Quick fixes and code actions |
| Alt+Z | Toggle soft word wrap |
| Cmd/Ctrl+Alt+\ | Split active editor side by side |
| Ctrl+Space | Trigger language-server completions |
| Cmd/Ctrl+Enter | Commit (in Source Control message box) |
| Ctrl+Shift+G | Show Source Control |
| Cmd/Ctrl+Shift+E | Show Files |
| Cmd/Ctrl+Shift+X | Show Plugins |
| Cmd/Ctrl+L | Open or focus coding agent |
| Cmd/Ctrl+B | Toggle sidebar |
| Ctrl+` | Toggle terminal |
| Ctrl+Shift+` | New terminal |
| Cmd/Ctrl+\ | Split active terminal side by side |
| Cmd/Ctrl+1 … 9 | Switch to terminal `1`–`9` |
| Cmd/Ctrl+, | Open `config.toml` |
| Cmd/Ctrl+= | Zoom in |
| Cmd/Ctrl+− | Zoom out |
| Cmd/Ctrl+0 | Reset zoom |

Palette file and tab commands without default shortcuts: `File: New Folder…`, `File: Open Workspace from File…`, `File: Add Folder to Workspace…`, `File: Save Workspace As…`, `File: Duplicate Workspace`, `File: Toggle Auto Save`, `File: Revert File`, `File: Undo File Operation`, `File: Restore Deleted…`, `File: Close Folder`, `File: Duplicate`, `File: Delete`, `File: Copy Path`, `File: Copy Relative Path`, `File: Reveal in Finder`, `View: Close Other Tabs`, and `View: Close All Tabs`.

## Saving and undo

- **Autosave and staged writes:** Edits save after `autosave_ms` (`1000` default; `0` disables autosave) and on focus/tab change. Saves stage to a sibling temp file and rename atomically while preserving mode bits; staged write or rename failures keep the original file intact and retain unsaved edits in the tab.
- **Save As:** Writes the destination once, then adopts the new path, disk stamp, built-in or plugin language highlighting, clean tab state, and LSP document sync in one transition.
- **External disk changes:** Clean tabs reload automatically; dirty tabs pause autosave and prompt **Keep mine** or **Reload from disk** (undoable).
- **Undo and trash:** Per-file undo (`<= 4 MiB`) stays in memory only. File operations in the Files view (`New`, `Rename`, `Duplicate`, `Delete`) undo safely with `Cmd/Ctrl+Z`, and deleted items stay recoverable for `7` days (`<= 1 GiB`) under `~/.tinyeditor/trash/` (**File: Restore Deleted...**).

## Home folder and configuration

State lives under `~/.tinyeditor` (override with `TINYEDITOR_HOME`; override theme with `TINYEDITOR_THEME` and plugins dir with `TINYEDITOR_PLUGINS`):

| Path | Purpose |
|---|---|
| `config.toml` | User settings (`theme`, `font_size`, `shell`, `scrollback`, `autosave_ms`, `[tasks]`, `[lsp]`, `[agent]`, `[plugins]`, `[keys]`); applies on save. |
| `state.redb` | Trusted folders, workspace sessions, terminal snapshots, server choices, `PLUGIN_GRANTS`, and scoped `PLUGIN_KV`. |
| `themes/` · `plugins/` · `profiles/` · `servers/` | Custom/imported themes, installed plugins + `.agent-tools.json`, isolated stack profiles, and installed LSP servers. |
| `timeline/` · `run/` · `trash/` | Local save history snapshots, `0700` window/PTY sockets (with hashed `/tmp` fallback for long paths), and undoable deleted items. |

## Plugins

See [`docs/PLUGINS.md`](docs/PLUGINS.md) for the full manifest, WebAssembly ABI, security rules, and host API reference, and [`skills/create-plugin/`](skills/create-plugin/SKILL.md) for scaffolding and Zod validation.

```bash
tinyeditor --plugin list
tinyeditor --plugin install ./examples/plugin-radar
tinyeditor --plugin install --dev ./my-plugin
tinyeditor --plugin uninstall --purge-data radar
tinyeditor --plugin keygen ./keys
tinyeditor --plugin sign ./my-plugin ./keys/publisher.key
tinyeditor --plugin check ./my-plugin
```

Bundled examples under [`examples/`](examples):
- [`plugin-polyglot`](examples/plugin-polyglot): Zero-WebAssembly language highlighting (`Justfile`, `Protobuf`, `Prisma`) and LSP server declarations (`protols`, `prisma-language-server`).
- [`plugin-radar`](examples/plugin-radar): Signed `manifest_version = 1` marker scanner with rail/right views, inline diagnostics, and `plugin__radar__scan_markers`.
- [`plugin-workbench`](examples/plugin-workbench): Signed `manifest_version = 1` full-surface plugin covering rail/right/bottom views, footer items, five menus, CSP HTML form, scoped KV, revision-checked edits, all 16 `[[on]]` events, and two MCP tools.
- [`plugin-panel`](examples/plugin-panel), [`plugin-todo`](examples/plugin-todo), [`plugin-summary`](examples/plugin-summary): Minimal legacy `api = 3..4` examples.

## Workspace crates

| Crate | Role |
|---|---|
| [`crates/tiny-app`](crates/tiny-app) | `tinyeditor` binary: `egui` UI, editor, diff, terminals, web tabs, and background workers. |
| [`crates/tiny-config`](crates/tiny-config) | `config.toml` parser, profiles, and `state.redb` store. |
| [`crates/tiny-git`](crates/tiny-git) | Literal-pathspec `git` runner, hunk/line patch staging, restricted mode, and CoW `AgentSandbox`. |
| [`crates/tiny-search`](crates/tiny-search) | Streaming in-process `ripgrep` search and file walk. |
| [`crates/tiny-lsp`](crates/tiny-lsp) | Language-server JSON-RPC client, catalog, and installer. |
| [`crates/tiny-plugin`](crates/tiny-plugin) | `wasmi` plugin host, Ed25519 signing, SSRF-guarded `net.fetch`, and staged installer. |
| [`crates/tiny-notify`](crates/tiny-notify) | Bounded notification queue, progress tracking, eviction resolution, and history. |
| [`crates/tiny-agent`](crates/tiny-agent) | MCP server/proxy (10 built-in tools + plugin tools), streaming file reader, ACP v1 client, and `ExecGovernor`. |
