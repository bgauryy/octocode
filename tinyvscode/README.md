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
| Benchmarks (`tinyeditor` vs VS Code) | [Candlestick overview](#benchmarks-vs-visual-studio-code) · [Benchmark hub](benchmark/README.md) · [2026-12-08 results](benchmark/VSCODE_COMPARISSON_RESULTS_2026-12-08.md) · [Methodology](benchmark/VSCODE_COMPARISSON.md) |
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
target/release/tinyeditor --agents <subcommand>  # list | use | save-profile | save-server | set-key | import-pi
target/release/tinyeditor --agent-api <ID>       # run named Tiny Agent / Codex profile over ACP stdio
target/release/tinyeditor --agent-mcp <ID>       # expose named profile chat tools over MCP stdio
target/release/tinyeditor --share-skills <DIR>   # serve local skill bundles as MCP skill:// resources
target/release/tinyeditor --pty-daemon           # background PTY persistence host
target/release/tinyeditor --plugin <subcommand>  # list | install | uninstall | keygen | sign | check
target/release/tinyeditor --sandbox <subcommand> # create [--name ID] | list | remove <ID>
target/release/tinyeditor --install <path>       # import color themes from VS Code folder or .vsix
```

## Benchmarks vs Visual Studio Code

Measured on Apple silicon (`Darwin 25.6.0`, 14 CPUs, isolated profiles and clean `ZDOTDIR`, `0` swap activity) comparing `tinyeditor` (`aa4b6f6e`, `9.52 MiB` single binary) against Visual Studio Code `1.149.0` (`fd90a6de`, `1.54 GiB` `.app` bundle, `--disable-extensions`). Candlesticks plot observed `min–max` wicks, spread/state bodies, and medians across repeated rounds:

![tinyeditor vs Visual Studio Code 1.149.0 all-workload candlestick benchmark](./benchmark/assets/vscode-comparison-candles.svg)

| Workload | `tinyeditor` (`aa4b6f6e`) | VS Code `1.149.0` (`fd90a6de`) | Measured advantage |
|---|---:|---:|---|
| **Release size on disk** | **`9.52 MiB`** (`9,984,640 B`, `1` binary) | `1,580.85 MiB` (`1.54 GiB` bundle) | **`166.0×` smaller** |
| **Headless MCP workspace daemon (`--headless`)** | **`2.59 MiB`** (`2.58–2.64` footprint · `12.06 MiB` RSS) | Not supported without GUI / tunnel host | **`265 KiB` live `malloc` heap** |
| **Settled GUI + 1 PTY (`176 ms` median Frame 1)** | **`129.39 MiB`** (`129.38–151.44` footprint · `137.67 MiB` RSS) | `821.02 MiB` AI-off / `1,019.66 MiB` default AI | **`6.35×` (AI off) to `7.88×` (default) lower RAM** |
| **Application heap (`vmmap --summary`)** | **`15.0 MiB`** live / `17.1 MiB` dirty Rust `malloc` | `177.7 MiB` V8 + `133.6 MiB` PartitionAlloc (`Renderer` alone) | **`20.8×` smaller runtime heap** |
| **Cold CLI (`--agents list` / `--keys` vs `code --version`)** | **`17.94 ms`** (`17.69–28.10`) / **`27.19 ms`** · **`5 ms` CPU** | `96.57 ms` (`91.28–121.84`) · `74 ms` CPU | **`3.60×–5.38×` faster · `15×` lower CPU** |
| **`100,000`-file search (`50k` tracked + `50k` `venv/`)** | **`786.23 ms`** (`736.65–872.46`, `50/50` hits over `--mcp`) | `1,018.23 ms` (`895.66–1,077.61`, standalone `rg`) | **`1.30×` faster (`exceedsSpread`)** |
| **Tail-line edit scaling (`1k → 100k` lines)** | **`41.49 → 47.72 ms`** (`exponent = 0.03`, `r2 = 0.963`) | — | **Constant-time `O(1)` (`PieceBuffer` + checkpoints)** |
| **`2,000`-file rewrite storm (`8.2 s` window)** | **`50 ms`** tree CPU (`+0.72 MiB` RSS) | `230 ms` tree CPU (`+25.78 MiB` RSS, AI off) | **`4.60×` lower file-watcher/Git CPU** |
| **`1 → 20` live interactive `/bin/zsh` PTYs** | **`136.98 → 196.61 MiB`** RSS (`297.28 MiB` fp, `0.0%` CPU) | `1,534.66 → 1,780.13 MiB` RSS (`1,414.66 MiB` fp, `12.2%` CPU) | **`9.05×` lower RSS (`4.76×` lower footprint) at 20 PTYs** |
| **`8 × 100k`-line (`81.64 MiB`) 24-bit ANSI RGB flood** | **`2,177.5 ms`** (`367,394` lines/s · **`+23.95 MiB`** RSS) | `2,850.3 ms` (`280,672` lines/s · `+1,243.45 MiB` RSS) | **`1.31×` faster · `51.9×` less flood RAM retained** |
| **`64` concurrent ticking child workers (`8` PTYs)** | **`439.27 MiB`** footprint · `123` threads · **`2.0%` CPU** | `1,428.39 MiB` footprint · `264` threads · `63.4%` CPU | **`3.25×` lower footprint · `31.7×` lower CPU** |
| **`1,600` rapid subprocess spawns (`8 × 200`)** | **`2,250.1 ms`** (`711/s`) · **`560 ms` CPU** · `0` zombies | `2,418.2 ms` (`662/s`) · `1,810 ms` CPU · `0` zombies | **`3.23×` lower editor+PTY CPU · `0/5` grandchild leaks** |
| **Typing under `51,496`-chunk PTY flood (`50` keys)** | **`5.35 ms` median · `13.60 ms` p95 · `14.18 ms` max** | — | **100% of frames inside `16.67 ms` (`60 Hz`) budget** |

Full benchmark suite and reproduction guides:
- **[Benchmark hub](benchmark/README.md)** — quick summary, charts, and reproduction commands.
- **[2026-12-08 head-to-head results](benchmark/VSCODE_COMPARISSON_RESULTS_2026-12-08.md)** — per-round raw measurements, `vmmap` tables, 24-cycle retention, and live workbench captures.
- **[Comparison methodology and fairness controls](benchmark/VSCODE_COMPARISSON.md)** — isolated `ZDOTDIR`, AI-off vs default AI controls, and automated multi-PTY harness steps.
- **[Release budget history](docs/PERFORMANCE_RUNS.md)** · **[Resource design](docs/RESOURCE_DESIGN.md)** · **[Release gate script](scripts/budget.sh)**.

## What it does

| Area | Capabilities |
|---|---|
| Source Control | Staged and working-tree changes; literal-path stage, unstage, and discard per file, hunk, or selected lines (`Alt+F5` / `Alt+Shift+F5`); commit, amend, branches, stash/pop, fast-forward pull, push, and recent commit diffs. |
| Terminals | Persistent PTY tabs (`--pty-daemon` + `state.redb` scrollback), splits, 256/true color, Unicode/RTL/CJK/emoji/IME, procedural box/Braille/Powerline glyphs, Kitty and iTerm2 inline images, `OSC 8` links, `OSC 133` prompt marks, `OSC 7501` status telemetry, and terminal search. |
| Search | Streaming in-process `ripgrep` search across workspace roots and unsaved open buffers (`5,000`-match cap with overflow disclosure); smart case, whole word, and regular expressions. |
| Editor and files | Table-driven syntax coloring (~30 built-in + plugin languages), `<= 16 MiB` `PieceBuffer` editable UTF-8 tabs, `<= 64 MiB` virtualized read-only viewer, one-click merge-conflict resolution, Markdown/HTML/SVG/image/PDF `WebTab` previews, and multi-root `.code-workspace` support. |
| Language servers | Diagnostics, go to definition (`F12`), find references (`Shift+F12`), hold-pointer documentation, completion, signature help, workspace/document symbols, quick fixes (`Cmd/Ctrl+.`), and guided server installation into `~/.tinyeditor/servers/`. |
| Plugins | Signed `manifest_version = 1` packages (and legacy `api = 2..4`) running on `wasmi` with explicit permission and `host_permissions` consent, declarative panels, status items, menus, CSP HTML forms, and MCP tools. |
| Sessions and trust | Per-workspace serialized session restore (tabs, splits, panels, terminals), stack profiles (`profiles/<name>/`), restricted mode for untrusted folders, and `7`-day / `1 GiB` undoable file trash. |

### Coding agents (MCP and ACP)

Open **File → Settings** to configure installed CLIs, API providers and models, MCP servers and credentials. Choose a profile in the right panel. **Open Chat as Editor** moves the conversation into an editor tab. [Connection setup and headless commands](docs/AGENTS.md#connect-from-settings)

Run **Agent: Open** (`Ctrl+Cmd+I` on macOS, `Ctrl+Alt+I` elsewhere) to start or focus `[agent] command` (default `claude`):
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

Run `tinyeditor --keys` or open the Command Palette (`Cmd+Shift+P` on macOS, `Ctrl+Shift+P` on Windows and Linux) for the full list.

The defaults are VS Code's for each platform, where VS Code has a single key for the command. Two-key shortcuts work as in VS Code: press `Cmd+K` (`Ctrl+K`), then the second key.

To change a shortcut, run **Preferences: Open Keyboard Shortcuts** (also **File ▸ Keyboard Shortcuts…**), click the command, press the new keys (one press, or two for a two-key shortcut) and press Enter. The page says which command the keys would be taken from before you save, and lists the shortcuts of enabled plugins too. The choice is saved in `[keys]` of `config.toml`. A shortcut you give one command is taken from the command that had it.

| Action | macOS | Windows / Linux |
|---|---|---|
| Show all commands | Cmd+Shift+P | Ctrl+Shift+P |
| Go to file (`app.rs:120` opens at line `120`) | Cmd+P | Ctrl+P |
| Go to symbol in workspace | Cmd+T | Ctrl+T |
| Open recent: switch project or `.code-workspace` in this window | Ctrl+R | Ctrl+R |
| Select word or add next matching occurrence | Cmd+D | Ctrl+D |
| Indent / outdent the selected lines (one level at the caret with no selection) | Tab / Shift+Tab | Tab / Shift+Tab |
| Indent line | Cmd+] | Ctrl+] |
| Outdent line | Cmd+[ | Ctrl+[ |
| Toggle line comment | Cmd+/ | Ctrl+/ |
| Toggle block comment | Alt+Shift+A | Alt+Shift+A |
| Move line up | Alt+⏶ | Alt+⏶ |
| Move line down | Alt+⏷ | Alt+⏷ |
| Copy line up | Alt+Shift+⏶ | Alt+Shift+⏶ |
| Copy line down | Alt+Shift+⏷ | Alt+Shift+⏷ |
| Delete line | Cmd+Shift+K | Ctrl+Shift+K |
| Format document through the language server | Alt+Shift+F | Alt+Shift+F |
| Format selection | Cmd+K Cmd+F | Ctrl+K Ctrl+F |
| Fold the region at the caret | Cmd+Alt+[ | Ctrl+Shift+[ |
| Unfold the region at the caret | Cmd+Alt+] | Ctrl+Shift+] |
| Fold all | Cmd+K Cmd+0 | Ctrl+K Ctrl+0 |
| Unfold all | Cmd+K Cmd+J | Ctrl+K Ctrl+J |
| Add a cursor (click a cursor again to remove it) | Alt+click | Alt+click |
| Open the context menu of the focused row, tab or editor | Shift+F10 | Shift+F10 |
| New file in the open folder | Cmd+N | Ctrl+N |
| Open a new `tinyeditor` window | Cmd+Shift+N | Ctrl+Shift+N |
| Open a file, folder, or `.code-workspace` | Cmd+O | Ctrl+O |
| Open a folder in this window | Cmd+K Cmd+O | Ctrl+K Ctrl+O |
| Close the folder | Cmd+K F | Ctrl+K F |
| Reveal the active file in the OS file manager | Cmd+Alt+R | Alt+Shift+R |
| Search in files | Cmd+Shift+F | Ctrl+Shift+F |
| Replace in files | Cmd+Shift+H | Ctrl+Shift+H |
| Find in active editor (or terminal while focused) | Cmd+F | Ctrl+F |
| Find and replace in active editor | Cmd+Alt+F | Ctrl+H |
| Go to symbol in active editor (`@` in Quick Open) | Cmd+Shift+O | Ctrl+Shift+O |
| Go to `:line[:column]` in active editor | Ctrl+G | Ctrl+G |
| Run task (`[tasks]`, `.vscode/tasks.json`, or auto-detected CLI tasks) | Cmd+Shift+B | Ctrl+Shift+B |
| Run active file or workspace tests | Cmd+; A | Ctrl+; A |
| Show errors and warnings (Problems) | Cmd+Shift+M | Ctrl+Shift+M |
| Preview Markdown, HTML, or SVG | Cmd+Shift+V | Ctrl+Shift+V |
| Save active file | Cmd+S | Ctrl+S |
| Save active file as a new path | Cmd+Shift+S | Ctrl+Shift+S |
| Save all open files | Cmd+Alt+S | Ctrl+K S |
| Undo (editor text, or last file operation in Files view) | Cmd+Z | Ctrl+Z |
| Redo in editor (the other platform's key works too) | Cmd+Shift+Z | Ctrl+Y |
| Close tab | Cmd+W | Ctrl+W |
| Close other tabs | Cmd+Alt+T | — |
| Close all tabs | Cmd+K Cmd+W | Ctrl+K Ctrl+W |
| Close window | Cmd+Shift+W | Ctrl+Shift+W |
| Next tab | Ctrl+Tab | Ctrl+Tab |
| Previous tab | Ctrl+Shift+Tab | Ctrl+Shift+Tab |
| Go back across files and workspaces | Ctrl+− | Alt+⏴ |
| Go forward | Ctrl+Shift+− | Alt+⏵ |
| Rename the selected entry in the Files view, or the symbol at the caret in the editor | F2 | F2 |
| Next change (diff hunk) | Alt+F5 | Alt+F5 |
| Previous change | Alt+Shift+F5 | Alt+Shift+F5 |
| Go to definition | F12 | F12 |
| Find references | Shift+F12 | Shift+F12 |
| Quick fixes and code actions | Cmd+. | Ctrl+. |
| Toggle soft word wrap | Alt+Z | Alt+Z |
| Split active editor side by side | Cmd+\ | Ctrl+\ |
| Trigger language-server completions | Ctrl+Space | Ctrl+Space |
| Commit (in Source Control message box) | Cmd+Enter | Ctrl+Enter |
| Show Source Control | Ctrl+Shift+G | Ctrl+Shift+G |
| Show Files | Cmd+Shift+E | Ctrl+Shift+E |
| Show Plugins | Cmd+Shift+X | Ctrl+Shift+X |
| Open or focus coding agent | Ctrl+Cmd+I | Ctrl+Alt+I |
| Toggle agent panel | Cmd+Alt+B | Ctrl+Alt+B |
| Toggle sidebar | Cmd+B | Ctrl+B |
| Toggle terminal | Ctrl+` | Ctrl+` |
| New terminal | Ctrl+Shift+` | Ctrl+Shift+` |
| Split active terminal side by side (while a terminal has focus) | Cmd+\ | Ctrl+Shift+5 |
| Find in terminal (while a terminal has focus) | Cmd+F | Ctrl+Shift+F |
| Clear terminal (while a terminal has focus) | Cmd+K | Ctrl+Shift+K |
| Switch to terminal `1`–`9` | Cmd+1 … 9 | Ctrl+1 … 9 |
| Open Settings | Cmd+, | Ctrl+, |
| Keyboard shortcuts | Cmd+K Cmd+S | Ctrl+K Ctrl+S |
| Color theme | Cmd+K Cmd+T | Ctrl+K Ctrl+T |
| Zoom in | Cmd+= | Ctrl+= |
| Zoom out | Cmd+− | Ctrl+− |
| Reset zoom | Cmd+0 | Ctrl+0 |

Palette file and tab commands without default shortcuts: `File: New Folder…`, `File: Open Workspace from File…`, `File: Add Folder to Workspace…`, `File: Save Workspace As…`, `File: Duplicate Workspace`, `File: Toggle Auto Save`, `File: Revert File`, `File: Undo File Operation`, `File: Restore Deleted…`, `File: Duplicate`, `File: Delete`, `File: Copy Path`, and `File: Copy Relative Path`.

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
| [`crates/tiny-agent`](crates/tiny-agent) | Direct-API Tiny Agent loop, MCP server/proxy (10 built-in tools + plugin tools), `--share-skills` resource server, streaming file reader, ACP v1 client, and `ExecGovernor`. |
