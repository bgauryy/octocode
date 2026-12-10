<p align="center">
  <img src="crates/tiny-app/assets/icon/icon-256.png" alt="tinyeditor logo: an octopus wearing glasses" width="144" height="144">
</p>

<div align="center">

# tinyeditor

</div>

<p align="center">
  <strong>A full-featured agentic editor in a ~10 MB native binary.</strong><br>
  Built with Rust. Extensible with WebAssembly. Ready to code, delegate, and debug.
</p>

<p align="center">
  <a href="#install">Get started</a> ·
  <a href="#features">Features</a> ·
  <a href="#agent-chat">Agent Chat</a> ·
  <a href="#debugger">Debugger</a> ·
  <a href="#benchmarks">Benchmarks</a> ·
  <a href="docs/README.md">Documentation</a>
</p>

![tinyeditor workbench with the Files sidebar, a Rust file, the Marker Radar plugin on the right, Plugin Events under the editor, and a terminal](./benchmark/assets/tinyeditor-bench-ws.png)

tinyeditor brings your editor, coding agent, debugger, Git tools, terminals, and language-server support into one native executable. Give the agent your live workspace, inspect its edits, step through real code, and ship from the same workbench.

- **An agent that works where you do.** Unsaved buffers, live diagnostics, revision-checked edits, and isolated Git worktrees. Tiny Agent is built in, with MCP and ACP support for connecting other agents.
- **Debugging included.** Bundled JavaScript/TypeScript adapter, breakpoints, variables, call stacks, stepping, and a Debug Console. The agent uses the same debugger.
- **Small footprint. Serious capability.** Native Rust execution, incremental text processing, cached rendering, and background workers keep resources focused on your work.
- **Extend it with Wasm.** Signed WebAssembly plugins add panels, commands, languages, and agent tools. Fuel and memory limits keep guest execution bounded.

**126 ms to the first frame. About 112 MiB RAM with a shell. 20 ms of idle CPU time over six seconds.** Those are measurements from the latest macOS ARM64 build, opening the tinyvscode workspace—not estimates.

*"~10 MB" is the footprint class: the measured executable is **10.60 MiB (11.11 MB)**, including the JS/TS adapter. Node.js is a separate prerequisite; heavy debugger adapters are opt-in downloads. macOS, Linux, and Windows builds are supported; the benchmark numbers below are from macOS.*

[How it works](#under-the-hood) · [Execution isolation](docs/isolation.md)

## Benchmarks

### Small on disk. Light while you work

The Apple silicon release build includes the coding agent and JS/TS debugger. All three launches on the budget script's scratch workspace passed.

| Metric | Measured result | Budget |
|---|---:|---:|
| Native executable | 10,747,152 bytes | 11,272,192 bytes |
| First frame | 128–152 ms | 200 ms |
| RAM with a shell | 105,056–105,664 KiB | 153,600 KiB |
| Idle CPU time over 6 seconds | 0 ms at the sampler's resolution | 50 ms |
| Leaked child processes | 0 | 0 |

Run the [budget check](scripts/budget.sh) against a default release build to repeat these measurements.

### Responsive rendering, efficient background work

In the earlier rendering benchmark, scrolling a **4,000-line Rust file** took **0.89 ms per frame on average**, with **1.50 ms at the 95th percentile**—well within the **8.33 ms** frame budget of a 120 Hz display. Ten live shells used **170 MiB RAM at 0.20% idle CPU** in the same benchmark campaign.

Rust workers handle Git, search, language servers, and agent processing while the UI handles input and painting. Viewport rendering, reusable text layouts, incremental buffer summaries, and bounded queues reduce repeated work. WebAssembly adds programmable extensions with explicit execution limits. [Architecture and efficiency bounds](docs/ARCHITECTURE.md).

### Earlier comparison: tinyeditor, Zed, and VS Code

This comparison predates the bundled debugger. Its package sizes and rendering measurements describe that earlier build; they are separate from the current-build table above.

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

[Full benchmark](benchmark/README.md) · [Method](benchmark/VSCODE_COMPARISSON.md)

## Features

A complete workbench for editing, agent-assisted development, debugging, and review. [Workbench layout](docs/WORKBENCH.md) · [Keyboard shortcuts](Keys.md) · [Detailed workflows and limits](docs/FEATURES.md).

<table>
<tr>
<td width="50%" valign="top">
<strong>Editor</strong>
<p>Local syntax highlighting with LSP semantic colors when available, rainbow brackets, indent guides, sticky scroll, folds, multi-cursor, linked tags, inline diagnostics. Edit UTF-8 up to 16 MiB. A virtualized viewer up to 64 MiB. Autosave renames a temp file into place and leaves the original intact if the write fails. Deleted files stay in trash for 7 days. Structural selection, split editors, formatting, conflict-marker resolution, and file-operation undo. Buffer undo history is available up to 1 MiB.</p>
</td>
<td width="50%" valign="top">
<strong>Agent chat</strong>
<p>Built-in Tiny Agent, direct API models, ACP agents, Codex app-server, and installed CLI agents. Multiple chats, queued messages, streamed replies, tool details, plans, attachments, searchable history, export, and edit review. Link or import compatible Pi <code>models.json</code> profiles. <a href="#agent-chat">Connections and capabilities</a>.</p>
</td>
</tr>
<tr>
<td valign="top">
<strong>Git</strong>
<p>Stage, unstage, or discard a line, a hunk, or a file. Unified or side-by-side diff. Blame on the status line. Branch, stash, fast-forward pull, push. File Timeline joins local saves and commits.</p>
</td>
<td valign="top">
<strong>Terminal</strong>
<p>Each shell runs in <code>tinyeditor --pty-daemon</code> and keeps running after the window closes, scrollback included. True color, Kitty and iTerm2 images, clickable links. Split panes, terminal search, pixel scrolling, CJK/RTL/emoji/IME, and the Kitty keyboard protocol.</p>
</td>
</tr>
<tr>
<td valign="top">
<strong>Language servers</strong>
<p>Detected for the folder and installed under <code>~/.tinyeditor/servers/</code>. Definition, declaration, type definition, implementation, references, viewport inlay hints, completion, signature help, quick fixes. Renaming a file can update imports.</p>
</td>
<td valign="top">
<strong>Plugins</strong>
<p>Ed25519-signed WebAssembly on <code>wasmi</code>. A rail icon, and panels on the side, the right, or the bottom. Status items, menus, and agent tools. 200 million fuel and 64 MiB of memory. Install, update, disable, uninstall, and bisect plugins. Language packs, snippets, server recipes, and debug-adapter declarations. <a href="#plugin-mechanics">How a plugin runs</a>.</p>
</td>
</tr>
<tr>
<td valign="top">
<strong>Workspaces</strong>
<p>One folder, or a <code>.code-workspace</code> with up to 16 roots. <code>Ctrl+R</code> switches project in this window and keeps 8 workspaces warm. An untrusted folder stays restricted: no Git hooks, no commit, no tasks, no language server, and no mutating plugin tools until you trust it.</p>
</td>
<td valign="top">
<strong>Headless</strong>
<p><code>tinyeditor --headless</code> serves the workspace, language servers, and plugins with no window. <code>tinyeditor --mcp</code> connects Claude or Codex to the window that is already open.</p>
</td>
</tr>
<tr>
<td valign="top">
<strong>Search and navigation</strong>
<p>Multi-root text search and replace across disk and unsaved buffers; regular expressions, smart case, whole-word and include/exclude filters. Quick Open, file/workspace symbols, line jumps, back/forward navigation. Edit Search and Problems excerpts with source-revision checks.</p>
</td>
<td valign="top">
<strong>Tasks and testing</strong>
<p>Run configured tasks from the settings file or <code>.vscode/tasks.json</code>, plus detected Cargo, npm, pytest and Go tasks. Run tests for the active file or workspace. Agent commands share build-concurrency limits and cancellation controls.</p>
</td>
</tr>
<tr>
<td valign="top">
<strong>Previews and file history</strong>
<p>Rendered Markdown, HTML/SVG previews, images, PDF, browser tabs, and a Wasm section/instruction viewer. Local saves and Git history in File Timeline; restore deleted files from trash. Embedded web views are macOS/Windows only; other platforms offer external opening.</p>
</td>
<td valign="top">
<strong>Personalize your workspace</strong>
<p>13 built-in themes, custom TOML themes, VS Code theme-color import, remappable shortcuts, named profiles, font and editor settings. Focus rings, reduced motion, progress notifications and notification history; AccessKit accessibility integration.</p>
</td>
</tr>
<tr>
<td valign="top">
<strong>Debugger</strong>
<p>Bundled JS/TS adapter with TypeScript source maps; launch/attach, verified breakpoints, nested variables, call-stack selection, stepping and retained output. Rust through LLDB/CodeLLDB, Python through installed debugpy, and opt-in adapter downloads. <a href="#debugger">See it in action</a>.</p>
</td>
<td valign="top">
<strong>Agent hooks and automation</strong>
<p>Pure WebAssembly checks before and after Tiny Agent tools, configured per API profile with exact tool filters. Local skills, MCP tools, shared memory, A2A coordination, and parallel subagents with isolated worktrees. <a href="#tiny-agent-hooks">Hook behavior and scope</a>.</p>
</td>
</tr>
</table>

![Side-by-side diff of a Rust file with line staging, Source Control, and the right-hand plugin panel](./benchmark/assets/tinyeditor-typing-under-load.png)

## Agent Chat

**Use the built-in agent, bring your own model, or connect the CLI you already use.** Open the agent panel with `Ctrl+Cmd+I` (`Ctrl+Alt+I` on Windows/Linux), or move structured chat into an editor tab. The panel separates **Tiny Agent** from **CLI** chat so you can choose who owns the tools and conversation.

### Choose your connection

| Connection | Supported integration | What to know |
|---|---|---|
| **Tiny Agent + direct APIs** | OpenAI Chat-compatible, Anthropic Messages, and Gemini GenerateContent endpoints | Saved models and profiles, OS credential storage, HTTPS remote endpoints, and unauthenticated loopback endpoints for compatible local models. |
| **CLI chat** | Claude Code, Codex, Cursor (`cursor-agent`), Google Antigravity (`agy`), and OpenCode | Installed vendor CLIs run headless in the trusted workspace with their own login. Full access by default (edits, Bash, every tool), your MCP servers and your own arguments, all set in **Settings → Providers**. Up to 8 independent CLI sessions, streaming replies, execution details, resume IDs and Stop. |
| **Terminal agents** | Any configured installed CLI; common choices include Claude, Codex, Gemini and Cursor | Persistent PTY tabs with the workspace socket available. Terminal integration does not imply native structured-chat support. |
| **ACP v1** | Configurable ACP-compatible commands; documented examples include Gemini ACP, Cursor, Antigravity and FreeHand | Native structured chat over stdio, capability negotiation, auth, tool updates, plans, permission requests, and supported session operations. |
| **Codex app-server** | Native Codex bridge using the installed Codex executable | Structured chat with an isolated Codex home for the account/workspace. |
| **Pi model configuration** | Linked or imported compatible `models.json` profiles | Reuse model definitions with Tiny Agent; this is configuration compatibility, not the Pi runtime or its extensions. |
| **MCP servers and clients** | Stdio and Streamable HTTP server connections; workspace tools through `tinyeditor --mcp` | Discover tools, bind credentials, select servers per profile, and expose the live editor to external agents. |

Vendor executables and credentials are separate prerequisites. Session history, forks, search, model switching and multimodal input depend on the connected agent's advertised capabilities. [Setup and integration details](docs/AGENTS.md).

### Chat that stays connected to your code

- **Compose with context:** selections, unsaved buffers, file references, diffs, images and PDFs; `/` skill discovery and `@file` references. Native multimodal blocks follow provider support.
- **Stay in control:** send, queue, edit queued messages, send now, stop, resume, and switch between independent running chats. Structured chat also supports a second pane.
- **See the work:** streaming Markdown, syntax-highlighted code, supported Mermaid diagrams, image previews, public reasoning summaries, live plans, tool requests/results, streamed shell output, usage, retry status and elapsed time.
- **Review the result:** changed-file cards, inline diffs, hunk review and per-agent revert. Writes check the revision read from the workspace.
- **Keep your conversations:** recent/archived sessions, title and supported message search, rename, resume, supported forks, Markdown/JSON export, and background completion/error/approval notifications.
- **Manage long tasks:** manual/automatic context compaction, paged large tool outputs, prompt-cache tiers, context/request budgets, persistent journals and shared repository memory.
- **Delegate deliberately:** tool-free advisors, subagents, up to four parallel swarm workers, CoW worktrees, and A2A messages/tasks. Tiny Agent's tools cover skills, memory, MCP, shell jobs, plans, questions, search/edit, LSP, debugging, codemods and compaction.

[Chat controls and workflows](docs/AGENTS.md#connect-from-settings) · [Complete tool catalog](crates/tiny-agent/TINY_AGENT.md#complete-tool-catalog) · [Permissions and isolation](docs/isolation.md)

### Pi models.json support

Open **Settings → Providers** to sign in to a CLI or open the API setup for its vendor. **API Providers & Models** also supports custom hosts and model IDs. New API providers are saved in `~/.tinyeditor/models.json`. See the [catalog and credential settings](docs/CONFIGURATION.md#modelsjson-tinyeditors-own-model-catalog).

Link `~/.pi/agent/models.json`, `$PI_CODING_AGENT_DIR/models.json`, or a selected personal file from **Settings → API Providers & Models**. A one-time import is available too.

| Pi `api` dialect | Tiny Agent connection |
|---|---|
| `openai-completions` | OpenAI Chat-compatible |
| `openai-responses` | OpenAI Responses |
| `anthropic-messages` | Anthropic Messages |
| `google-generative-ai` | Gemini GenerateContent |

Unsupported dialects and credential commands produce compatibility notices. One-time import does not copy secret values. Linked personal files can supply eligible same-origin credentials at dispatch; Pi OAuth is not imported. Configure missing credentials in Tinyeditor. Workspace `mcp.json` and `.agent/mcp.json` can also declare MCP servers and reviewed provider/model suggestions.

[Pi discovery, import commands and workspace declarations](docs/AGENTS.md#import-pi-models-and-declare-workspace-servers)

### Tiny Agent hooks

Add **before-tool** and **after-tool** WebAssembly checks in **Settings → API Providers & Models → profile → Tiny Agent hooks**. Use a workspace module or an installed plugin asset, with optional exact tool-name filters. Hooks also apply to Tiny Agent swarm workers.

Before-hooks can block a call; after-hooks append checks to its outcome without undoing its effects. Hooks are pure JSON evaluators with no filesystem/network/WASI imports, bounded memory and fuel. They do not grant permissions. External CLI agents, Codex app-server and external ACP agents do not run these Tiny Agent hooks; installing a plugin does not enable a hook automatically.

[Configure hooks and build an example](docs/AGENT_HOOKS.md) · [Plugin packaging](docs/PLUGINS.md#tiny-agent-hooks-use-the-pure-evaluator)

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
| Session | `session/new` or `session/load` passes the workspace directory and the MCP servers. The first server is `tinyeditor --mcp`, so the agent can read unsaved tabs, diagnostics, and symbols. Advertised `session/list` and `session/load` support finding and resuming earlier chats. |
| Turn | `session/prompt` sends text, image, document, or resource blocks. `session/update` streams Markdown, plans, and tool calls back into the panel. |
| Approval | `session/request_permission` waits on the panel. The turn continues with the option you choose, or it stops if you cancel. |
| Files and shells | The agent calls `fs/read_text_file` and `fs/write_text_file` on the editor. `terminal/create`, `terminal/output`, `terminal/kill`, `terminal/release`, and `terminal/wait_for_exit` run under the build governor: two heavy builds at a time by default, and a silent command is stopped after the idle timeout. A restricted folder offers no terminal. |
| Other direction | `tinyeditor --agent-api ID` is the agent. Another ACP client drives a saved API profile or Codex on stdin and stdout. |

[Coding agents](docs/AGENTS.md) · [Tiny Agent](crates/tiny-agent/TINY_AGENT.md) · [Architecture](docs/ARCHITECTURE.md)

## Debugger

Use **Run and Debug** in the activity rail, set a breakpoint with **F9**, and press **F5** to launch or continue. Inspect variables and nested values, select call-stack frames, step through source, and read retained output in the bottom **Debug Console**. Tiny Agent can use the same debugger through its `debug` tool.

![Tinyeditor paused at a verified TypeScript breakpoint in Next.js, with variables, call stack, execution marker and Debug Console](docs/assets/debugger-nextjs-dark.png)

*Real Next.js router code paused in the native editor; captured during the 2026-12-10 validation.*

The **JS/TS adapter is bundled**, with original TypeScript source-map support. Node.js and compiled source maps are prerequisites. Rust can use system LLDB or optional CodeLLDB; other languages use installed adapters or explicit opt-in downloads. Java and browser React debugging are not established by the Node/TypeScript checks.

[Debugger setup and Tiny Agent tool](docs/DEBUGGING.md) · [Tested features, timings and limits](docs/DEBUGGER_VALIDATION.md)

## Under the hood

Rust powers the editor, agent, and workspace engines. WebAssembly powers signed extensions and [Tiny Agent tool hooks](docs/AGENT_HOOKS.md). They share one native host, with a 10.75 MiB release-size target.

```mermaid
flowchart TB
  bin["tinyeditor · editor, agent and debugger"]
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

The release build uses link-time optimization across the whole binary, one codegen unit, `panic = abort`, stripped symbols, and `opt-level = "z"` across the workspace and its dependencies. Nine library crates forbid `unsafe` code.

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

See [Keyboard shortcuts](Keys.md) for all default bindings and how to customize them.

## Configuration

Settings live in `~/.tinyeditor` (`TINYEDITOR_HOME`, `TINYEDITOR_THEME`, `TINYEDITOR_PLUGINS`).

- `config.toml` holds the theme, font size, shell, scrollback, autosave, `[tasks]`, `[lsp]`, `[agent]`, `[plugins]`, and `[keys]`. The [configuration reference](docs/CONFIGURATION.md) covers defaults, limits, agent profiles, MCP credentials, plugins and debugger setup.
- `themes/`, `plugins/`, `profiles/`, and `servers/` hold themes, plugins, stack profiles, and language-server binaries.
- `state.redb`, `agent-history/`, `timeline/`, and `trash/` hold the session, chat journals, save history, and the 7-day trash.

## Documentation

| Guide | Covers |
|---|---|
| [Documentation index](docs/README.md) | The same set, from `docs/` |
| [Keyboard shortcuts](Keys.md) | Default bindings for macOS, Windows, and Linux; customization |
| [Workbench layout](docs/WORKBENCH.md) | Rails, panels, editor tabs, terminals and navigation |
| [Configuration](docs/CONFIGURATION.md) | Settings, profiles, credentials, MCP grants and plugin settings |
| [Features and workflows](docs/FEATURES.md) | Editing, Git, search, debugger, terminals, agents, hooks, plugins and settings |
| [Tiny Agent hooks](docs/AGENT_HOOKS.md) | Before/after Wasm tool checks, profiles, packages and limits |
| [Coding agents](docs/AGENTS.md) | API models, CLI chat, ACP, Pi models.json, MCP, sessions, permissions and swarms |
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
