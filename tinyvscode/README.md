# `tinyeditor`

Native `10.18 MiB` single-binary Rust code editor: line/hunk Git staging, persistent `--pty-daemon` terminals, in-process `ripgrep` search, language-server client, signed WebAssembly plugins, and built-in MCP/ACP coding-agent runtime—with zero Electron, Node.js, or bundled browser engine.

| Guide | Covers |
|---|---|
| [Documentation index](docs/README.md) | All user, plugin, agent, and architecture guides |
| [Features and workflows](docs/FEATURES.md) | Editing aids, multi-root workspaces, Git, search, terminals, LSP, and `config.toml` |
| [Coding agents](docs/AGENTS.md) | Direct-API Tiny Agent, ACP/MCP setup, 11 built-in tools, build QoS, and CoW sandboxes |
| [Plugin platform](docs/PLUGINS.md) · [`create-plugin`](skills/create-plugin/SKILL.md) | `manifest_version = 1` packages, Ed25519 signing, `wasmi` ABI, UI slots, and host calls |
| [Architecture and efficiency](docs/ARCHITECTURE.md) | 10-crate boundaries, warm workspace pool, runtime flows, and memory/CPU bounds |
| [Benchmarks vs VS Code](benchmark/README.md) | Head-to-head numbers, microbenchmarks, `budget.sh` gates, and [methodology](benchmark/VSCODE_COMPARISSON.md) |
| [Release tinyeditor](docs/RELEASING.md) · [Engineering rules](AGENTS.md) | Desktop installers, CI release tags, and contributor/agent rules |

## Summary — `tinyeditor` vs Visual Studio Code `1.149.0`

Measured on Apple silicon (`Darwin 25.6.0`, 14 CPUs, isolated profiles and clean `ZDOTDIR`, `0` swap) comparing `tinyeditor` (`6c429712`, `10.18 MiB` V3 10-crate build) against Visual Studio Code `1.149.0` (`fd90a6de`, `1.54 GiB` bundle, `--disable-extensions`):

![tinyeditor vs Visual Studio Code 1.149.0 all-workload candlestick benchmark](./benchmark/assets/vscode-comparison-candles.svg)

| Metric | `tinyeditor` (`6c429712`) | VS Code `1.149.0` (`fd90a6de`) | Advantage |
|---|---:|---:|---|
| **Release size on disk** | **`10.18 MiB`** (`1` binary, `0` extra `.dylib`s) | `1,580.85 MiB` (`1.54 GiB` `.app`) | **`155×` smaller** |
| **Headless MCP server (`--headless`)** | **`2.69 MiB`** footprint (`12.39 MiB` RSS, `2` threads, `8` FDs) | Requires GUI / tunnel host | **`241 KiB` live `malloc`** |
| **Settled GUI + 1 PTY (`130 ms` Frame 1)** | **`134.89 MiB`** footprint (`118.52 MiB` RSS, `14` threads, `0.0%` CPU) | `990.03 MiB` AI-off / `1,060.19 MiB` default AI (`1,540–2,043 MiB` RSS) | **`7.3×–7.9×` lower footprint (`13×–17×` lower RSS)** |
| **Runtime heap (`vmmap --summary`)** | **`14.6 MiB`** live (`21.1 MiB` dirty) Rust `malloc` | `195.4 MiB` V8 + `146.9 MiB` PartitionAlloc (`Renderer` alone) | **`16.2×` smaller dirty heap** |
| **Cold CLI (`--keys` vs `code --version`)** | **`17.74 ms`** wall · **`5 ms` CPU** | `96.58 ms` wall · `75 ms` CPU | **`5.4×` faster · `15×` lower CPU** |
| **`20` live `/dev/ttys*` `zsh` PTYs** | **`102.77 MiB`** footprint (`182.59 MiB` RSS, **`0.0%` CPU**) | `1,192.34 MiB` footprint (`1,729.45 MiB` RSS, `10.2%` CPU) | **`11.6×` lower footprint · `9.5×` lower RSS** |
| **`8 × 100k` 24-bit ANSI RGB flood** | **`+50.06 MiB`** retained (`184.09 MiB` RSS, `5.55 s` CPU) | `+1,299.52 MiB` retained (`2,885.13 MiB` RSS, `9.45 s` CPU) | **`26×` less flood RAM retained** |
| **Typing `50` keys under PTY flood (`100k` lines)** | **`5.14 ms` median · `12.28 ms` p95** (`1.02 ms` whole-frame avg) | — | **100% inside `16.67 ms` (`60 Hz`) budget** |

Details and reproduction commands: [Benchmark hub](benchmark/README.md) · [Methodology](benchmark/VSCODE_COMPARISSON.md) · [`scripts/budget.sh`](scripts/budget.sh).

## Build and run

Prerequisites: Rust `1.95` or newer and `git` on `PATH`.

```bash
./build.sh                                       # build release binary (target/release/tinyeditor)
./build.sh --dev                                 # build incremental debug binary
./build.sh --app                                 # build release + dist/Tinyeditor.app & DMG (macOS)

./start.sh [--trust] [FOLDER | .code-workspace]  # open workspace (or --welcome / -r PATH / -d detached)
```

Direct CLI modes:

```bash
target/release/tinyeditor [--trust] [FOLDER]     # open desktop window (-r reuses active window; --welcome opens Welcome)
target/release/tinyeditor --headless [FOLDER]    # zero-GUI workspace MCP + LSP + v1 plugin host
target/release/tinyeditor --mcp [FOLDER]         # stdio MCP proxy to active/warm window or --headless
target/release/tinyeditor --agents <subcommand>  # list | use | save-profile | save-server | set-key | import-pi
target/release/tinyeditor --agent-api <ID>       # serve named API or Codex profile over ACP v1 stdio
target/release/tinyeditor --agent-mcp <ID>       # expose named profile chat operations over MCP stdio
target/release/tinyeditor --share-skills <DIR>   # serve skill bundles as MCP skill:// resources
target/release/tinyeditor --pty-daemon           # background PTY persistence host
target/release/tinyeditor --plugin <subcommand>  # list | install | uninstall | keygen | sign | check
target/release/tinyeditor --sandbox <subcommand> # create [--name ID] | list | remove <ID>
target/release/tinyeditor --install <PATH>       # import color themes from VS Code folder or .vsix
```

## Capabilities at a glance

| Area | Highlights |
|---|---|
| **Editor & files** | ~30 built-in + plugin languages, `<= 16 MiB` `PieceBuffer` (`ChunkedLayout` below `2,000` lines, viewport-windowed above), `<= 64 MiB` virtualized viewer, multi-cursor, folding, inline `error_lens`, one-click merge conflicts, Markdown/HTML/SVG/image/PDF `WebTab` previews, and `.code-workspace` multi-root (`<= 16` roots, `8` warm workspaces). |
| **Source Control & search** | Literal-path stage, unstage, and discard per file, hunk, or selected lines (`Alt+F5` / `Alt+Shift+F5`); commit, amend, branches, stash/pop, `--ff-only` pull, push; streaming in-process `ripgrep` search across roots and unsaved buffers (`5,000`-hit cap with overflow disclosure). |
| **Persistent terminals** | Restart-proof `--pty-daemon` shells + `TGZ1` gzip scrollback in `state.redb`, splits, sub-line pixel scrolling, procedural box/Braille/Powerline glyphs, Kitty & iTerm2 inline graphics, `OSC 7/8/133/7501` shell integration, and terminal find. |
| **LSP & plugins** | Auto-detected language servers (`F12`, `Shift+F12`, hold-pointer docs, completions, signature help, `Cmd/Ctrl+.` code actions, one-click installs into `~/.tinyeditor/servers/`); Ed25519-signed `manifest_version = 1` `wasmi` plugins with scoped `PLUGIN_KV`, `ViewNode` panels, CSP forms, DNS-pinned `net.fetch`, and MCP tools. |
| **Coding agents** | Built-in Direct-API Tiny Agent (OpenAI, Anthropic, Gemini, loopback local models), ACP v1 right-panel/tab chat, `tinyeditor --mcp` (`read`, `search`, `edit`, `write`, `context`, `diagnostics`, `lsp`, `open`, `ask`, `wasm_eval`, `plugin__*`), `expectedRevision` CAS guards, one-click changeset **Revert**, `ExecGovernor` build throttling, and CoW `--sandbox` worktrees. See [Coding agents](docs/AGENTS.md). |
| **Trust, saving & undo** | Untrusted roots open in **restricted mode** (disables Git hooks/filters/push, shells, tasks, LSP, local HTML/SVG/PDF previews, and mutating plugin tools until `--trust` or **Trust This Folder**). Atomic sibling-temp saves never truncate on write failure; dirty tabs prompt **Keep mine** vs **Reload from disk**; file tree ops undo with `Cmd/Ctrl+Z` (`7`-day / `1 GiB` `~/.tinyeditor/trash/`). |

## Keys

Run `tinyeditor --keys` or open the Command Palette (`Cmd+Shift+P` on macOS, `Ctrl+Shift+P` on Windows and Linux). Customize bindings in **Preferences: Open Keyboard Shortcuts** (`[keys]` in `~/.tinyeditor/config.toml`).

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
| Attach the selected text, active file, or displayed diff to the chat draft | Cmd+L | Ctrl+L |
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

## Home folder (`~/.tinyeditor`)

Override with `TINYEDITOR_HOME` (plus `TINYEDITOR_THEME` and `TINYEDITOR_PLUGINS`):
- `config.toml` · `state.redb`: live user settings ([reference](docs/FEATURES.md#configtoml-settings-reference)) and ACID store (`TRUST`, `SESSION`, `TERMINAL_STATE`, `CHOICES`, `PLUGIN_GRANTS`, `PLUGIN_KV`, `RECENT`).
- `themes/` · `plugins/` · `profiles/` · `servers/`: themes, signed plugins ([examples](examples)), stack profiles, and installed LSP binaries.
- `agent-history/` · `timeline/` · `run/` · `trash/` · `recovery/`: private chat journals, save snapshots, `0700` IPC sockets, undoable trash, and crash-recovery drafts.

## Workspace crates (`10` crates)

| Crate | Role |
|---|---|
| [`crates/tiny-app`](crates/tiny-app) | `tinyeditor` executable: `egui` views, editor panes, diff UI, `TermView`, web tabs, and chat UI (depends only on `tiny-core` and `tiny-ui`; Clippy view denylist enforced). |
| [`crates/tiny-ui`](crates/tiny-ui) | Design system & renderer layer (`egui` only, zero `tiny-*` or `eframe` deps): tokens, surfaces, controls, loaders, motion, `ChunkedLayout`, virtual `list`, vector `glyphs`, `Theme`, and SFNT fonts. |
| [`crates/tiny-core`](crates/tiny-core) | 6-layer UI-free core: `codec` & `notify`, confined `fs`, `PieceBuffer`/`History`, `grammar` tokenizer & `.vsix` reader, `SymbolIndex`, `timeline`, `lsp_offer`, unified `plugin_host`, `Bridge`, and `--headless`. |
| [`crates/tiny-terminal`](crates/tiny-terminal) | UI-free `alacritty_terminal` session (`AnsiPalette`), `--pty-daemon`, and Kitty/iTerm2/`OSC 133`/`OSC 7501`/`DEC 2026` escape scanner. |
| [`crates/tiny-agent`](crates/tiny-agent) | 7-layer Direct-API Tiny Agent, MCP server/proxy, `--share-skills` server, ACP v1 client, `ChangesetTracker`, and `ExecGovernor`. |
| [`crates/tiny-lsp`](crates/tiny-lsp) | Stdio JSON-RPC LSP client, server catalog, detection, and contained installer (`#![forbid(unsafe_code)]`). |
| [`crates/tiny-plugin`](crates/tiny-plugin) | `Manifest` v1 + legacy `api = 2..4`, Ed25519 verification, `wasmi` sandbox, `ViewNode`, and DNS-pinned `net.fetch`. |
| [`crates/tiny-config`](crates/tiny-config) | `config.toml`, stack profiles, `state.redb` store, OS keychain, and zero-`unsafe` local `0600`/loopback `ipc`. |
| [`crates/tiny-git`](crates/tiny-git) | Literal-pathspec `git` runner, hunk/line patch staging, restricted mode, and CoW `AgentSandbox`. |
| [`crates/tiny-search`](crates/tiny-search) | Streaming in-process `ripgrep` search and file walk. |
