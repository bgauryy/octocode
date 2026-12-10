# tinyeditor

**An agentic code editor. The editor and the agent are one 9.67 MiB binary.**

Edit, stage diffs, run shells, use language servers, install plugins, and run a coding agent. macOS, Linux, and Windows. The macOS app on disk is 10.07 MiB.

<table>
<tr>
<td align="center"><strong>10.07 MiB</strong><br>macOS app on disk</td>
<td align="center"><strong>9.67 MiB</strong><br>binary, editor and agent</td>
<td align="center"><strong>6.18 MiB</strong><br>disk image</td>
<td align="center"><strong>105–148 ms</strong><br>first frame</td>
</tr>
<tr>
<td align="center"><strong>0%</strong><br>CPU when idle</td>
<td align="center"><strong>141.6 MiB</strong><br>desktop, one shell</td>
<td align="center"><strong>170 MiB</strong><br>10 shells, 0.20% CPU</td>
<td align="center"><strong>2.66 MiB</strong><br>headless, no window</td>
</tr>
</table>

Rust core. WebAssembly plugins. The agent is already in the binary. [Under the hood](#under-the-hood).

## Benchmarks

tinyeditor 0.1.0, Zed 1.32.0, and Visual Studio Code 1.149.0 on one Apple M4 Pro (14 cores, 48 GiB, macOS 25.6), same 1,500-file repository. Zed's desktop figure is with no shell. The tinyeditor figure beside it includes one zsh. VS Code is shown with AI features off and with the default install. Bars are a log scale: shorter is smaller. Heap leaves out the macOS window surface, about 80 MiB.

```text
App on disk
  tinyeditor   ██████████░░░░░░░░░░░░░░░░░░░░░░░░░░░  10.07 MiB
  Zed          ███████████████████████░░░░░░░░░░░░░░  181.82 MiB     18.1×
  VS Code      ████████████████████████████████░░░░░  1,580.85 MiB   157×

Live heap
  tinyeditor   ████████████░░░░░░░░░░░░░░░░░░░░░░░░░  15.1 MiB
  Zed          █████████████████░░░░░░░░░░░░░░░░░░░░  55.1 MiB        3.6×
  VS Code      ███████████████████████████░░░░░░░░░░  545 MiB         36×

Desktop RAM
  tinyeditor   █████████████████████░░░░░░░░░░░░░░░░  141.6 MiB     1 shell
  Zed          ██████████████████████░░░░░░░░░░░░░░░  176.7 MiB     0 shells
  VS Code      ███████████████████████████████░░░░░░  1,239 MiB     AI off
  VS Code      ████████████████████████████████░░░░░  1,403 MiB     default
```

| | tinyeditor 0.1.0 | Zed 1.32.0 | VS Code 1.149.0 |
|---|---:|---:|---:|
| App on disk | 10.07 MiB | 181.82 MiB | 1,580.85 MiB |
| Live heap | 15.1 MiB | 55.1 MiB | 545 MiB |
| Desktop RAM | 141.6 MiB, 1 zsh | 176.7 MiB, 0 shells | 1,239 MiB AI off, 1,403 MiB default |
| 10 shells, idle | 170 MiB, 0.20% CPU | — | 1,131 MiB, 19.8% CPU |
| Headless server | 2.66 MiB, 0% CPU | — | — |
| Cold `--version` | 15.4 ms | 16.0 ms | 86.5 ms |

Scrolling a 4,000-line Rust file averaged 0.89 ms (1.50 ms at the 95th percentile), inside an 8.33 ms frame at 120 Hz.

[Full benchmark](benchmark/README.md) · [Method](benchmark/VSCODE_COMPARISSON.md)

## Workbench

The window is a rail, a sidebar, the editor, a right panel, and a bottom panel. A plugin uses the same slots.

```text
┌──────────────────┐ ┌────────────────┐ ┌────────────────────┐ ┌────────────────┐
│ RAIL             │ │ SIDE           │ │ EDITOR             │ │ RIGHT          │
│ Files            │ │ file tree      │ │ tabs and code      │ │ Agent          │
│ Search           │ │ search         │ │ split diff         │ │ Activity       │
│ Source Control   │ │ changes        │ │ diagnostics        │ │                │
│ Plugins          │ │ plugins        │ │                    │ │ plugin panel   │
│ plugin icon      │ │                │ │ plugin panel       │ │                │
│ Settings         │ │                │ │                    │ │                │
└──────────────────┘ └────────────────┘ └────────────────────┘ └────────────────┘
┌───────────────────────────────────────────────────────────────────────────────┐
│ Terminal · Problems                                                           │
└───────────────────────────────────────────────────────────────────────────────┘
```

The rail opens one sidebar view. `Cmd+Shift+E` Files, `Cmd+Shift+F` Search, `Ctrl+Shift+G` Source Control, `Cmd+Shift+X` Plugins. Agent is `Ctrl+Cmd+I` (`Ctrl+Alt+I` on Windows and Linux). Terminal is `Ctrl` and backtick. On Windows and Linux, Command is Control.

![tinyeditor workbench with the Files sidebar, a Rust file, the Marker Radar plugin on the right, Plugin Events under the editor, and a terminal](./benchmark/assets/tinyeditor-bench-ws.png)

## Features

<table>
<tr>
<td width="50%" valign="top">
<strong>Editor</strong>
<p>Syntax highlighting, rainbow brackets, indent guides, sticky scroll, folds, multi-cursor, linked tags, inline diagnostics. Edit UTF-8 up to 16 MiB. A virtualized viewer up to 64 MiB. Autosave renames a temp file into place and leaves the original intact if the write fails. Deleted files stay in trash for 7 days. Markdown, HTML, SVG, image, and PDF preview on macOS and Windows.</p>
</td>
<td width="50%" valign="top">
<strong>Agent</strong>
<p>Claude Code, Codex, Gemini, or Cursor in a terminal tab. <a href="#agent-client-protocol">Agent Client Protocol</a> chat in the right panel: streaming Markdown, plans, approvals, and a queue for messages sent while the agent works. A direct API for Anthropic, OpenAI, Gemini, or a loopback model. Reads unsaved tabs and live diagnostics. An edit must carry the revision from the read. Copy-on-write Git worktrees, up to four per repository. Revert undoes one agent's writes.</p>
</td>
</tr>
<tr>
<td valign="top">
<strong>Git</strong>
<p>Stage, unstage, or discard a line, a hunk, or a file. Unified or side-by-side diff. Blame on the status line. Branch, stash, fast-forward pull, push. File Timeline joins local saves and commits.</p>
</td>
<td valign="top">
<strong>Terminal</strong>
<p>Each shell runs in <code>tinyeditor --pty-daemon</code> and keeps running after the window closes, scrollback included. True color, Kitty and iTerm2 images, clickable links. With 10 live shells, the desktop is 170 MiB at 0.20% CPU.</p>
</td>
</tr>
<tr>
<td valign="top">
<strong>Language servers</strong>
<p>Detected for the folder and installed under <code>~/.tinyeditor/servers/</code>. Definition, declaration, type definition, implementation, references, viewport inlay hints, completion, signature help, quick fixes. Renaming a file can update imports.</p>
</td>
<td valign="top">
<strong>Plugins</strong>
<p>Ed25519-signed WebAssembly on <code>wasmi</code>. A rail icon, and panels on the side, the right, or the bottom. Status items, menus, and agent tools. 200 million fuel and 64 MiB of memory. 13 built-in themes. <code>tinyeditor --install</code> copies colors out of a VS Code theme. <a href="#plugin-mechanics">How a plugin runs</a>.</p>
</td>
</tr>
<tr>
<td valign="top">
<strong>Workspaces</strong>
<p>One folder, or a <code>.code-workspace</code> with up to 16 roots. <code>Ctrl+R</code> switches project in this window and keeps 8 workspaces warm. An untrusted folder stays restricted: no Git hooks, no commit, no tasks, no language server, and no mutating plugin tools until you trust it.</p>
</td>
<td valign="top">
<strong>Headless</strong>
<p><code>tinyeditor --headless</code> serves the workspace, language servers, and plugins with no window: 2.66 MiB, 0% CPU. <code>tinyeditor --mcp</code> connects Claude or Codex to the window that is already open.</p>
</td>
</tr>
</table>

![Side-by-side diff of a Rust file with line staging, Source Control, and the right-hand plugin panel](./benchmark/assets/tinyeditor-typing-under-load.png)

## Under the hood

A Rust microkernel, WebAssembly guests, and the agent in the same link. The release size gate is 10.5 MiB.

```mermaid
flowchart TB
  bin["tinyeditor · 9.67 MiB"]
  bin --> window["egui window"]
  bin --> pty["PTY daemon"]
  bin --> mcp["--mcp / --headless"]
  window --> core["tiny-core"]
  core --> workers["git · search · lsp · agent"]
  core --> wasm["signed Wasm on wasmi"]
  window <--> pty
  window <--> mcp
```

### Rust core

`tiny-core` owns workspace roots, the piece-table buffer, syntax, the plugin host, and the bridge to the window. Git, search, language servers, the terminal, and the agent are engines behind that core. They run on workers. The window paints and takes input, and applies a worker result only when the workspace and the file revision still match. Idle repaint is off.

The release build uses link-time optimization across the whole binary, one codegen unit, `panic = abort`, stripped symbols, and `opt-level = "z"` on the app, the agent, and the core. Hot drawing, text shaping, regular expressions, and the terminal stay at `-Os`. Nine library crates forbid `unsafe` code.

### Plugin mechanics

A plugin is a folder under `~/.tinyeditor/plugins/<id>/`. The runtime (`wasmi`) is in the binary. The module is not.

```text
plugin.toml     manifest_version = 1
plugin.sig      Ed25519 signature over the file tree
plugin.wasm     optional wasm32-unknown-unknown module
```

`wasmi` caps each call at 200 million fuel and 64 MiB. A data-only plugin omits `plugin.wasm` and ships a language or a language-server recipe.

```mermaid
sequenceDiagram
  participant UI as Window
  participant W as Worker
  participant G as Wasm guest
  UI->>W: trigger matched
  W->>G: tiny_view or tiny_event
  G->>W: tiny.call
  W->>W: grant and path check
  W-->>UI: ViewNode or JSON envelope
```

| Step | What happens |
|---|---|
| Install | The host checks the Ed25519 signature, then stores consent. A new permission or a new signing key pauses the plugin until you approve it. |
| Wake | A trigger (`startup`, `language`, `file_glob`, `command`, `view`, `agent_tool`) compiles the module on a worker. |
| Draw | The host calls `tiny_view`. The guest returns a `ViewNode` tree (`heading`, `markdown`, `row`, `button`, `toggle`, `input`, `select`, `badge`, `code`). The window paints it on the rail, the side, the right, or the bottom. One rail view. Two status items. |
| Call | The guest calls `tiny.call`. The host checks the grant, confines the path (`..`, escaping symlinks, and `.git/` are refused), and returns `{"ok":true}` or `{"ok":false,"error":{...}}`. Reads, Git, storage, diagnostics, and HTTP are separate permissions. |
| Events | The active editor, the selection, and Git status coalesce. File, command, and UI events wait in a 64-slot queue. A stale generation is dropped on reload or workspace switch. |
| Agent | Each `[[agent.tool]]` is served as `plugin__<id>__<tool>` on `--mcp` and on `--headless`. |

Host operations include `fs.read`, `fs.list`, `editor.read`, `editor.apply_edit` (the edit must carry the buffer revision), `git.status`, `git.diff`, `storage.get`, `storage.set`, `editor.set_diagnostics`, and `net.fetch`. HTTP is DNS-pinned, size-capped, and limited to the hosts named in the manifest.

[Plugin platform](docs/PLUGINS.md) · [Manifest and permissions](skills/create-plugin/references/manifest-and-permissions.md) · [UI and events](skills/create-plugin/references/data-ui-and-events.md) · [WebAssembly ABI](skills/create-plugin/references/wasm-and-abi.md) · [Agent tools and signing](skills/create-plugin/references/agent-and-publishing.md) · [create-plugin](skills/create-plugin/SKILL.md)

Examples: [plugin-radar](examples/plugin-radar) (rail and right panels, inline diagnostics), [plugin-workbench](examples/plugin-workbench) (every slot, a form, storage, two agent tools), [plugin-polyglot](examples/plugin-polyglot) (languages and language servers, no Wasm).

### The agent is in the binary

`tiny-agent` is linked into `tinyeditor`. It reads unsaved tabs, diagnostics, and symbols from the open window. `--mcp` exposes those tools over the Model Context Protocol. `--headless` serves them with no window, at 2.66 MiB and 0% CPU. A write must present the revision from the read. Copy-on-write worktrees isolate parallel agents.

### Agent Client Protocol

ACP version 1 is the chat session. The Model Context Protocol is the tool list that session receives. A terminal is the third path: the vendor CLI in a PTY, with `TINYEDITOR_SOCKET` set.

Set `protocol = "acp"` (Cursor, Gemini `gemini --acp`, Antigravity, FreeHand). The editor starts that command as a child and speaks JSON-RPC 2.0 on its stdin and stdout. The transcript is the right panel.

```mermaid
sequenceDiagram
  participant P as Right panel
  participant E as tinyeditor
  participant A as ACP agent
  P->>E: prompt
  E->>A: initialize
  E->>A: session/new with tinyeditor --mcp
  E->>A: session/prompt
  A->>E: session/update
  A->>E: permission, fs, or terminal
  E-->>P: Markdown, plan, approval
```

| Step | What happens |
|---|---|
| Handshake | `initialize` sends `protocolVersion: 1` and what this window can do: `fs/read_text_file`, `fs/write_text_file`, and `terminal/*` when the folder is trusted. |
| Session | `session/new` or `session/load` passes the workspace directory and the MCP servers. The first server is `tinyeditor --mcp`, so the agent can read unsaved tabs, diagnostics, and symbols. `session/list` resumes an earlier chat. |
| Turn | `session/prompt` sends text, image, document, or resource blocks. `session/update` streams Markdown, plans, and tool calls back into the panel. |
| Approval | `session/request_permission` waits on the panel. The turn continues with the option you choose, or it stops if you cancel. |
| Files and shells | The agent calls `fs/read_text_file` and `fs/write_text_file` on the editor. `terminal/create`, `terminal/output`, `terminal/kill`, `terminal/release`, and `terminal/wait_for_exit` run under the build governor: two heavy builds at a time by default, and a silent command is stopped after the idle timeout. A restricted folder offers no terminal. |
| Other direction | `tinyeditor --agent-api ID` is the agent. Another ACP client drives a saved API profile or Codex on stdin and stdout. |

[Coding agents](docs/AGENTS.md) · [Tiny Agent](crates/tiny-agent/TINY_AGENT.md) · [Architecture](docs/ARCHITECTURE.md)

## Install

### Install a release

macOS and Linux:

```bash
curl -fsSL https://raw.githubusercontent.com/bgauryy/octocode/main/tinyvscode/scripts/install.sh | sh
```

Windows `.zip`, macOS `.dmg`, and Linux `.tar.gz` archives are on [GitHub Releases](docs/RELEASING.md). The script does not install the Windows zip.

### Build from source

Rust 1.95 or newer, and `git` on `PATH`.

```bash
./build.sh
./build.sh --app
./start.sh --trust /path/to/project
```

`./build.sh` builds the release binary. `./build.sh --app` also builds `Tinyeditor.app` and the disk image. `./start.sh --trust` opens a folder or a `.code-workspace` and trusts it.

## Command line

`tinyeditor --help` lists every flag.

| Command | What it does |
|---|---|
| `tinyeditor [--trust] [PATH]` | Open a folder, a file, or a `.code-workspace`. `-r` reuses the open window. `--welcome` opens Welcome. |
| `tinyeditor --headless [FOLDER]` | Workspace tools, language servers, and plugins, with no window. |
| `tinyeditor --mcp [FOLDER]` | MCP server for the open window, or for a headless workspace. |
| `tinyeditor --agent-api ID` | Speak ACP version 1 on stdin and stdout for a saved API or Codex profile. |
| `tinyeditor --agent-mcp ID` | Serve session, prompt, model, task DAG, and A2A tools over MCP for a saved profile. |
| `tinyeditor --agents …` | Profiles, API keys, MCP servers, and Pi model import. |
| `tinyeditor --plugin …` | List, install, uninstall, sign, or check plugins. |
| `tinyeditor --sandbox …` | Create, list, or remove a copy-on-write worktree. |
| `tinyeditor --install PATH` | Copy colors from a VS Code theme folder or `.vsix`. |
| `tinyeditor --keys` | Print the shortcut table. |

## Keys

Open the Command Palette with `Cmd+Shift+P` (`Ctrl+Shift+P` on Windows and Linux). Rebind any command in **Preferences: Open Keyboard Shortcuts** (`Cmd+K Cmd+S`, or `Ctrl+K Ctrl+S` on Windows and Linux).

<details>
<summary>Shortcut table</summary>

| Action | macOS | Windows / Linux |
|---|---|---|
| Show all commands | Cmd+Shift+P | Ctrl+Shift+P |
| Go to file (`app.rs:120` opens at line `120`) | Cmd+P | Ctrl+P |
| Go to symbol in workspace | Cmd+T | Ctrl+T |
| Open recent: switch project or `.code-workspace` in this window | Ctrl+R | Ctrl+R |
| Select word or add next matching occurrence | Cmd+D | Ctrl+D |
| Expand structural selection | Alt+Shift+⏵ | Alt+Shift+⏵ |
| Shrink structural selection | Alt+Shift+⏴ | Alt+Shift+⏴ |
| Go to matching or enclosing bracket | Cmd+Shift+\ | Ctrl+Shift+\ |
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
| Go to implementation | Cmd+F12 | Ctrl+F12 |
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
| Run and Debug sidebar | Cmd+Shift+D | Ctrl+Shift+D |
| Debug: start or continue | F5 | F5 |
| Toggle breakpoint | F9 | F9 |
| Debug: step over | F10 | F10 |
| Debug: step into | F11 | F11 |
| Debug: step out | Shift+F11 | Shift+F11 |
| Debug: stop | Shift+F5 | Shift+F5 |
| Keyboard shortcuts | Cmd+K Cmd+S | Ctrl+K Ctrl+S |
| Color theme | Cmd+K Cmd+T | Ctrl+K Ctrl+T |
| Zoom in | Cmd+= | Ctrl+= |
| Zoom out | Cmd+− | Ctrl+− |
| Reset zoom | Cmd+0 | Ctrl+0 |

Palette commands without a default shortcut: `File: New Folder…`, `File: Open Workspace from File…`, `File: Add Folder to Workspace…`, `File: Save Workspace As…`, `File: Duplicate Workspace`, `File: Toggle Auto Save`, `File: Revert File`, `File: Undo File Operation`, `File: Restore Deleted…`, `File: Duplicate`, `File: Delete`, `File: Copy Path`, and `File: Copy Relative Path`.

</details>

## Configuration

Settings live in `~/.tinyeditor` (`TINYEDITOR_HOME`, `TINYEDITOR_THEME`, `TINYEDITOR_PLUGINS`).

- `config.toml` holds the theme, font size, shell, scrollback, autosave, `[tasks]`, `[lsp]`, `[agent]`, `[plugins]`, and `[keys]`. The [settings table](docs/FEATURES.md#configtoml-settings-reference) lists every key.
- `themes/`, `plugins/`, `profiles/`, and `servers/` hold themes, plugins, stack profiles, and language-server binaries.
- `state.redb`, `agent-history/`, `timeline/`, and `trash/` hold the session, chat journals, save history, and the 7-day trash.

## Documentation

| Guide | Covers |
|---|---|
| [Documentation index](docs/README.md) | The same set, from `docs/` |
| [Features and workflows](docs/FEATURES.md) | Editing, Git, search, terminals, language servers, `config.toml` |
| [Coding agents](docs/AGENTS.md) | Model Context Protocol, Agent Client Protocol, permissions, copy-on-write worktrees |
| [Plugin platform](docs/PLUGINS.md) | Package layout, signing, `tiny.call`, panels |
| [Release tinyeditor](docs/RELEASING.md) | `.dmg`, `.tar.gz`, `.zip` |
| [Architecture](docs/ARCHITECTURE.md) | Crates, workers, warm workspaces, bounds |
| [Engineering rules](AGENTS.md) | Crate ownership, release ceilings, code rules |
| [Tiny Agent](crates/tiny-agent/TINY_AGENT.md) | Agent graph, trust, providers, tool extension |
| [Benchmarks](benchmark/README.md) | Measured size, memory, and frames |
| [Comparison method](benchmark/VSCODE_COMPARISSON.md) | How the Zed and VS Code runs were taken |
| [create-plugin](skills/create-plugin/SKILL.md) | Scaffold, validate, sign, and pack a plugin |
| [create-plugin toolkit](skills/create-plugin/README.md) | The `plugin-tool.mjs` commands |
| [Manifest and permissions](skills/create-plugin/references/manifest-and-permissions.md) | `plugin.toml`, grants, data packs |
| [UI, storage, and events](skills/create-plugin/references/data-ui-and-events.md) | Panels, forms, `PLUGIN_KV`, triggers |
| [WebAssembly ABI](skills/create-plugin/references/wasm-and-abi.md) | `tiny_alloc`, `tiny_view`, `tiny_event`, `tiny.call` |
| [Agent tools and publishing](skills/create-plugin/references/agent-and-publishing.md) | `[[agent.tool]]`, Ed25519, the catalog |
| [Bundled themes](crates/tiny-app/themes/README.md) | The 13 theme files |
| [Bundled fonts](crates/tiny-ui/assets/fonts/README.md) | Inter, Hack, and the icon font |
