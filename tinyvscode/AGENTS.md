# AGENTS.md — tinyeditor (`tinyvscode`)

`tinyvscode` is a standalone Rust Cargo workspace (`edition = "2024"`, `rust-version = "1.95"`, independent of the parent Yarn workspace) that builds **`tinyeditor`**: a single-binary native code editor (similar to VSCode), persistent multi-pane terminal, Git Source Control & hunk/line diff client, in-process `ripgrep` search engine, LSP client, `wasmi` WebAssembly plugin host, and coding-agent MCP bridge — with no bundled browser engine.

See [README.md](README.md) for user workflows and shortcuts, [docs/PLUGINS.md](docs/PLUGINS.md) for the plugin architecture, and [skills/create-plugin/SKILL.md](skills/create-plugin/SKILL.md) for scaffolding, validating, and signing plugins.

---

## How it works and runtime flow

One binary (`tinyeditor`) serves three entry modes: the native `egui` window (`tinyeditor [FOLDER]`), the background PTY persistence host (`tinyeditor --pty-daemon`), and the stdio MCP proxy for coding agents (`tinyeditor --mcp [FOLDER]`).

```mermaid
flowchart LR
  cli["tinyeditor CLI"] -->|"default"| ui["UI Thread (egui / tiny-app)"]
  cli -->|"--pty-daemon"| daemon["PTY Daemon (Unix socket, live shells)"]
  cli -->|"--mcp"| proxy["MCP Proxy (stdio JSON-RPC, tiny-agent)"]

  ui <-->|"Action / Msg"| git["Git & Watcher Workers (tiny-git)"]
  ui <-->|"streaming batches"| search["In-Process Ripgrep Worker (tiny-search)"]
  ui <-->|"serialized LspJob"| lsp["LSP Worker & Installer (tiny-lsp)"]
  ui <-->|"PluginWorker queue"| wasm["WASM Sandbox (wasmi, tiny-plugin)"]
  ui <-->|"binary frames"| daemon
  ui <-->|"redb transactions"| store["State & Config (~/.tinyeditor, tiny-config)"]
  proxy <-->|"0700 Unix socket (3 s Ticket)"| ui
```

- **Event-driven UI thread**: Renders immediate-mode `egui` panels, editor buffers, diffs, and terminal snapshots; dispatches every I/O, subprocess, search, LSP, or WASM task asynchronously and wakes through `Context::request_repaint`.
- **Persistent terminals**: Shells run inside `tinyeditor --pty-daemon` over a `0700` Unix socket so active processes survive window restarts; cold scrollback text and split-pane `group_id` layout persist in `state.redb`.
- **Fail-closed MCP bridge**: `tinyeditor --mcp` answers `initialize` and `tools/list` immediately (including cached plugin tools from `.agent-tools.json`) and forwards tool calls to the live window socket using an atomic `Ticket` (`3 s` timeout; reads fall back to disk, mutations fail without side effects).
- **Home directory (`~/.tinyeditor` or `$TINYEDITOR_HOME`)**: Holds `config.toml`, `state.redb`, `themes/`, `plugins/`, `servers/`, `run/` (`0700` sockets), and `trash/`.

---

## Crates and layout

| Path | Role |
|---|---|
| [`crates/tiny-app`](crates/tiny-app) | `tinyeditor` binary: `egui` panels, split/persistent terminals (`alacritty_terminal`, Unicode/CJK/RTL/Emoji/IME, procedural box/Braille/Powerline, Kitty + iTerm2 inline images, `OSC 7/8/133`), editor & merge-conflict controls, Markdown preview, `wry` web tabs, themes, and worker orchestration |
| [`crates/tiny-config`](crates/tiny-config) | Home folder loader (`config.toml`) and `redb` store (`state.redb`: trust, sessions, terminal snapshots, theme/font overrides, LSP choices, `PLUGIN_GRANTS`, scoped `PLUGIN_KV`, automatic corruption recovery). No UI |
| [`crates/tiny-git`](crates/tiny-git) | Subprocess `git` runner & `AgentSandbox`: process-group bounded commands (`30 s` local / `120 s` remote), status, unified/split diffs, hunk and single-line patch staging/discarding, branches, stash, sync, restricted-mode flags, and CoW (`cp -c` / `--reflink=always`) ephemeral worktrees. No UI |
| [`crates/tiny-search`](crates/tiny-search) | In-process text search and file walk on `ripgrep` crates (`grep-regex`, `grep-searcher`, `grep-matcher`, `ignore`) plus `search_text` for unsaved open buffers; streaming batches, cancellation, `5,000`-match cap. No UI |
| [`crates/tiny-lsp`](crates/tiny-lsp) | Stdio JSON-RPC LSP client & catalog installer: multi-root `workspaceFolders`, diagnostics, go-to-definition, `textDocument/hover`, completion/resolve, signature help, contained archive extraction, and process-group cleanup on drop. No UI |
| [`crates/tiny-plugin`](crates/tiny-plugin) | `wasmi` WebAssembly plugin host (`manifest_version = 1` + legacy `api = 2..4`), Ed25519 `PACKAGE_SIG_V1` signatures, capability & DNS-pinned (`--connect-to`) `host_permissions` SSRF validation, `ViewNode` UI tree, and package installer. No UI |
| [`crates/tiny-notify`](crates/tiny-notify) | Zero-dependency notification state machine: key replacement, visible toast cap (max 3), progress tracking, bounded waiting queue, history, and `"Don't ask again"`. No UI |
| [`crates/tiny-agent`](crates/tiny-agent) | Coding-agent MCP & ACP client: JSON-RPC framing (`16 MiB` line bound), 9 core window tools (`read`, `search`, `edit`, `write`, `context`, `diagnostics`, `lsp`, `open`, `notify`), `FileRevision` CAS, non-PTY `ExecGovernor` (`ACP` `terminal/*`), and dynamic plugin tools. No UI |
| [`skills/create-plugin`](skills/create-plugin) | Agent skill & CLI (`scripts/plugin-tool.mjs`) for plugin scaffolding, Zod v4 schema validation, and Ed25519 signing |
| [`skills/agents-working-together`](skills/agents-working-together) | Agent skill & CLI (`scripts/workboard.mjs`) for single-file multi-agent claims, resource slots, inbox messages, peer reflections, and verified lessons (`WORKBOARD.md`) |
| [`examples/`](examples) | Standalone WASM plugin workspaces: [`plugin-todo`](examples/plugin-todo), [`plugin-panel`](examples/plugin-panel), and [`plugin-summary`](examples/plugin-summary) |
| [`scripts/`](scripts) | Gate runners: [`budget.sh`](scripts/budget.sh), [`check-structure.sh`](scripts/check-structure.sh), [`lsp-lock.mjs`](scripts/lsp-lock.mjs) |

### `tiny-app` source layout

Code is grouped by what it does. Each group's `mod.rs` only declares its children; a large file is a folder of
the same name (`menu/mod.rs` + siblings, tests in `tests.rs` or `tests/`).

```text
crates/tiny-app/src
├── main.rs    entry: window, --pty-daemon, --mcp, --install
├── host.rs    plugin host (tiny_plugin::Host)
├── app/       the App: start, frame loop, Msg/receive, Action/dispatch, tabs, session, editing,
│              file_ops, git, servers (LSP map + worker), plugins, terminals, settings, shortcuts, scripted
├── agent/     MCP socket bridge for `tinyeditor --mcp` (bridge, listen, ui)
├── editor/    view (text widget + gutter), files (tree, viewer, Editor), history, undo, conflict,
│              highlight (+ grammars.toml), fileops (confined writes)
├── lsp/       hover, definition (Cmd+hover/click), completion/{filter,accept,view}, signature, waves,
│              typing, worker, place, offer (server offers and installs)
├── markdown/  preview (HTML for the web view), view (native egui renderer, used by LSP popups)
├── terminal/  session (alacritty Term), view, image (Kitty/iTerm2), daemon (--pty-daemon), box_draw
├── scm/       panel (Source Control view), diff, commit
├── shell/     panels, overlay, menu, commands, search_view, notify_view, web, smoke, quit, watch
└── look/      design (sizes), theme (+ install of VS Code themes), icons, file_icons, fonts
```

Where new code goes: a new view or panel in `shell/`; a language-server feature in `lsp/`; editor behavior in
`editor/`; App state and its messages in `app/` (one file per concern). No re-export aliases at old paths: when
code moves, update its callers.

Scripted runs (a PNG of the window, no keyboard focus) are configured by the `TINYEDITOR_SMOKE_*` variables
documented in [`crates/tiny-app/src/shell/smoke/mod.rs`](crates/tiny-app/src/shell/smoke/mod.rs). Give each
run a scratch `TINYEDITOR_HOME` and a scratch repository. A run that prints "got no frames" means the screen is
asleep or locked. `TINYEDITOR_SMOKE_TYPE` writes to a terminal that exists when the state is applied; for a new
terminal use `TINYEDITOR_SMOKE_ACTION='new-terminal;;type:…'`.

---

## Crates: data and flows

Only `tiny-app` depends on the other crates; the seven library crates depend on none of each other and have
no UI. Each is tested on its own (`cargo test -p <crate>`).

```mermaid
flowchart TB
  app["tiny-app (UI + workers)"]
  app --> config["tiny-config"] & git["tiny-git"] & search["tiny-search"] & lsp["tiny-lsp"]
  app --> plugin["tiny-plugin"] & notify["tiny-notify"] & agent["tiny-agent"]
```

| Crate | Data it owns | Main types | Modules |
|---|---|---|---|
| `tiny-config` | `config.toml` (settings, `[lsp]`, `[agent]`, plugins) and `state.redb` tables `TRUST`, `SESSION`, `TERMINAL_STATE`, `CHOICES` (server choices, "don't ask again"), `PLUGIN_GRANTS`, `PLUGIN_KV` | `Config`, `Store`, `Session`/`SessionTab`, `SavedTerminal`, `FolderTerminals`, `Grant`, `PluginScope`, `AgentConfig` | `lib` (load), `store` (redb), `tests` |
| `tiny-git` | none (runs `git` in the repository) | `Repo`, `Status`, `Change`, `FileDiff`/`Hunk`/`DiffLine`, `PatchAction`, `Commit`, `SyncVerb` | `repo/{process (restricted mode), staging, history, branches, stash}`, `status`, `diff` |
| `tiny-search` | none (streams matches) | `Query`, `Match`, `Summary` | `query`, `walk`, `matcher`, `text` (`search_text` on unsaved buffers), `files`, `folder`, `shape` |
| `tiny-lsp` | `~/.tinyeditor/servers/<server>/` installs; the built-in `catalog.toml` | `Server`, `Capabilities`, `Diagnostic`, `Hover`, `Completion(s)`, `Signatures`, `Position`/`Range`, `Catalog`, `Offer`, `Installer`/`Handle` | `client/{transport (writer thread), reader, requests, server_requests, documents, server, command, uri}`, `features/{position, markup, completion, snippet, signature}`, `catalog`, `detect`, `install` |
| `tiny-plugin` | installed plugin folders (`plugin.toml`, `plugin.wasm`, `plugin.sig`) | `Plugin`, `PluginManifest`, `Permission`, `Host` (trait the app implements), `ViewNode`, `PluginView`/`Placement`, `Runtime`, `PluginSig` | `manifest`, `runtime`, `linker` (host imports), `view`, `data` (data-only plugins), `package` (install), `sig`/`ed25519`, `net` |
| `tiny-notify` | in memory only (its `NeverStore` is backed by `tiny-config`) | `Notification` (title, body, buttons, progress), `Center`, `Clicked`, `Record` | `notification`, `notice`, `center/{expiry, progress}` |
| `tiny-agent` | `~/.tinyeditor/run/` sockets; `.agent-tools.json` (plugin tools) | `Session` (MCP), `Window` (trait the app implements), `ToolSpec`, `Proxy`, `SearchQuery`/`SearchResult`, `Edit` | `rpc`, `mcp`, `tools`, `plugin_tools`, `window`, `search`, `socket`, `proxy`, `paths` |

Inside `tiny-app`, the UI thread owns `App` (`app/mod.rs`). Workers never touch it: they send a `Msg`
(`app/msg.rs`), which `app/receive.rs` applies. A UI event becomes an `Action` that `app/dispatch.rs` runs.

### Flows

**Open a file, then language-server problems**

```mermaid
sequenceDiagram
  participant UI as UI thread (App)
  participant W as spawn / workers
  participant L as LSP worker (app/server_worker)
  participant S as language server (tiny-lsp)
  UI->>W: Action::Open → read file (App::spawn)
  W-->>UI: Msg::Opened → Editor tab
  UI->>L: LspJob::Sync (servers.rs: lsp_for starts the server if needed)
  L->>S: didOpen / didChange
  S-->>UI: publishDiagnostics → Msg::Diagnostics → editor waves (lsp/waves)
```

**Hover, completion, signature help:**
1. `lsp/` queues an `Ask` in the editor's state.
2. The app sends it to the worker as an `LspJob`.
3. `tiny-lsp` sends the request and returns its id.
4. The reader thread calls the callback, which sends `Msg::Lsp` with a `seq`.
5. The popup shows only an answer whose `seq` is still current; the superseded request is cancelled.

**Edit and save:**
1. Typing goes into the editor's history (one undo step per edit).
2. Autosave writes atomically through `editor::files::write_file`, keeping the mode bits.
3. The worker gets `LspJob::Sync` with `saved`.
4. The repository watcher (`shell/watch`) refreshes the git `Status`, which arrives as `Msg::Status`.

**Git:**
1. The Source Control view (`scm/panel`) produces an `Action`, such as stage a line or commit.
2. A worker runs it through `tiny_git::Repo::checked`, in restricted mode in an untrusted folder.
3. The result comes back as a `Msg`.
4. The status is refreshed.

**Search:**
1. `shell/search_view` starts a search thread with a `tiny_search::Query`.
2. Matches stream back as `Msg::SearchBatch` until the cap or a cancel.
3. Open, unsaved buffers are searched with `search_text`.

**Plugins:**
1. Plugin calls run on the plugin worker with `tiny_plugin::Runtime` (wasmi, fuel and memory limits).
2. Each host import is checked against `Permission::of_import` and the user's grants in `PLUGIN_GRANTS`.
3. `host.rs` answers it.
4. Results come back as `Msg::Plugin*`: views, notices, notifications, terminal proposals, output.

**Agents (MCP):**

```mermaid
sequenceDiagram
  participant A as agent (claude, codex, …)
  participant P as tinyeditor --mcp (tiny-agent proxy)
  participant B as app/agent bridge
  participant UI as UI thread
  A->>P: initialize, tools/list (answered locally)
  A->>P: tools/call edit
  P->>B: JSON-RPC line over the 0700 socket
  B->>UI: Msg::Agent
  UI->>UI: apply to the open tab or through editor::fileops::confined
  UI-->>B: result
  B-->>P: reply
  P-->>A: reply
```

**Terminals:**
- A terminal tab (`terminal/session`) runs its shell in `tinyeditor --pty-daemon` (`terminal/daemon`), with
  binary frames over a socket.
- `terminal/view` draws snapshots, and inline images live in `terminal/image`.
- On quit, cold scrollback and the split layout are saved in `TERMINAL_STATE`.

**Notifications:**
- Any source posts a `tiny_notify::Notification` to the `Center`.
- `shell/notify_view` draws the toasts and the history list.
- A button click goes back to its source; "Don't ask again" is stored in `CHOICES`.

---

## Efficiency and budgets

[`scripts/budget.sh`](scripts/budget.sh) enforces hard release ceilings on every change (limits are ceilings, never room to fill):

| Metric | Ceiling | Key efficiency mechanisms |
|---|---|---|
| **Release binary** | `<= 10.5 MiB` (`11,010,048` B) | Single binary (`opt-level = "s"`, `lto = "fat"`, `codegen-units = 1`, `strip = true`, `panic = "abort"`), compact binary wire frames in `pty_daemon`, minimal crate graph (in-process `ripgrep` accounts for ~`1.59 MB`) |
| **First frame** | `<= 200 ms` | OS font fallback registration, `--trust` `F_FULLFSYNC`, `--pty-daemon` boot, and LSP catalog parsing all defer until after frame 1 renders |
| **Idle CPU (6 s)** | `<= 50 ms` | Repository watcher sleeps on a channel when unfocused (`0 Hz`); blocking kernel PTY/socket threads; background terminal output wakes the UI at most once per unseen burst |
| **Resident memory** | `<= 150 MiB` (`153,600 KiB`) | `4 MiB` `redb` cache cap, `32 MiB` LRU cap on inline terminal images, `<= 256`-glyph emoji texture cache, `4` walk threads max in `tiny-search`, virtualized `show_rows` for large lists/logs |

**Frame discipline:** Never recompute data-derived state per frame. Rebuild row lists, syntax tokens, diff layouts, rankings, and terminal scrollback search hits only when their underlying content or revision epoch changes.

---

## Plugins

Plugins install into `~/.tinyeditor/plugins/<id>/` (or `$TINYEDITOR_PLUGINS`) as self-contained folders ([docs/PLUGINS.md](docs/PLUGINS.md)):

- **Package contents**: `plugin.toml` (`manifest_version = 1`, validated identically by Zod in `skills/create-plugin` and `#[serde(deny_unknown_fields)]` in `tiny-plugin`), optional `plugin.wasm` (`wasm32-unknown-unknown`, `<= 64 MiB`; omitted for data-only `[[language]]` / `[[server]]` plugins), `plugin.sig` (Ed25519 `PACKAGE_SIG_V1`), optional `pages/*.html` (`<= 1 MiB`, CSP-sandboxed), and optional `skills/SKILL.md`.
- **Sandbox & limits**: `wasmi` enforces `200,000,000` fuel instructions per call, `64 MiB` linear memory, `4 MiB` max I/O string payload, and `1 MiB` manifest read cap. Plugins never draw directly or access ambient OS APIs.
- **Permissions (`PLUGIN_GRANTS`)**: Every host call is gated by `Permission::of_import` and explicit user consent — `read:workspace` (confined to workspace root), `write:editor` (revision-checked edits), `diagnostics`, `storage` (scoped `PLUGIN_KV` in `state.redb`), `ui` (notifications, panels, local HTML forms), `events` (`[[on]]` hooks), `terminal` (proposes a command; user confirms every run), `net:http` (mediated `curl` restricted to `host_permissions`, blocking private/loopback-metadata SSRF targets), and `agent` (`[[agent.tool]]` exported through `.agent-tools.json` to `tinyeditor --mcp`).
- **UI slot caps**: `placement` supports `side`, `right`, `bottom`, and `rail` (at most `1` `rail` view and `2` `[[status]]` footer items per plugin).

```bash
# Scaffold, build, Zod-validate, and sign a plugin
node skills/create-plugin/scripts/plugin-tool.mjs init --dir ../.octocode/tmp/my-plugin --id my-plugin --name "My Plugin" --template panel
cargo build --manifest-path ../.octocode/tmp/my-plugin/Cargo.toml --release --target wasm32-unknown-unknown
node skills/create-plugin/scripts/plugin-tool.mjs validate --dir ../.octocode/tmp/my-plugin --strict
```

---

## Commands and rules

Inside the parent `octocode` repository, every `cargo` invocation must acquire a machine-wide build slot with a named `OCTOCODE_LANE` (standalone checkouts can invoke `cargo` directly):

```bash
slot() { OCTOCODE_LANE=tinyeditor node ../packages/octocode-native/scripts/build-slot.cjs -- "$@"; }

slot cargo test --workspace
slot cargo clippy --workspace --all-targets -- -D warnings   # the strict profile in [workspace.lints]
slot cargo build --release -p tiny-app
sh scripts/check-structure.sh
BUDGET_TMP=../.octocode/tmp sh scripts/budget.sh
rustfmt --edition 2024 --check <touched-files.rs>
```

### Mandatory engineering rules

1. **File size & module structure**: Every `.rs` file under `crates/` and `examples/` must be **`<= 400` lines** (tests included), enforced by [`scripts/check-structure.sh`](scripts/check-structure.sh). Split modules by domain responsibility into folder submodules, never by arbitrary line slices.
2. **Safety & strict lints**: Every crate sets `[lints] workspace = true`, inheriting the strict profile in the workspace [`Cargo.toml`](Cargo.toml): clippy `all` (deny) and `pedantic`, plus `unwrap_used`, `panic`, `todo`, `unimplemented`, `dbg_macro`, `print_stdout`/`print_stderr`, `allow_attributes_without_reason` and `undocumented_unsafe_blocks`, with functions at most 100 lines ([`clippy.toml`](clippy.toml); tests may unwrap, panic and print). `cargo clippy --workspace --all-targets -- -D warnings` must pass. `unsafe` is denied everywhere except [`crates/tiny-app/src/shell/quit.rs`](crates/tiny-app/src/shell/quit.rs) (macOS `Cmd+Q` `NSApplication` delegate intercept) and `tiny-lsp`'s `process::signal` (signalling a process group), each with a local `#[expect(unsafe_code, reason)]` and a `// SAFETY:` comment. Production code never uses `.unwrap()`, `panic!`, `todo!`, or `dbg!` — return `Result` with context (`?`) or `expect("stated invariant")` when infallible. Local lint overrides must use `#[expect(lint, reason = "…")]`.
3. **Non-blocking UI thread**: Never run `git`, ripgrep searches, WASM plugins, LSP requests, network calls, or large viewer reads on the UI thread; use `App::spawn` or dedicated worker channels returning `Msg`. Inline UI-thread file I/O is limited to saving edited buffers, reloading changed buffers (`<= 512 KiB`), expanding one directory in the tree, and explicit user setting writes.
4. **Trust & path confinement**: All workspace file operations, agent writes, and plugin reads go through `editor::fileops::confined` (rejects paths outside root, `.git`, symlink escapes, and case-insensitive collisions; saves atomically preserving mode bits). Every `git` invocation goes through `Repo::command` or `Repo::checked` so untrusted folders stay in **restricted mode** (no `core.fsmonitor`, hooks, `gpg.program`, content filters, shells, tasks, LSP servers, or local HTML/SVG previews).
5. **Design tokens & icons**: All layout sizes, spacing, and corner radii come from [`crates/tiny-app/src/look/design/mod.rs`](crates/tiny-app/src/look/design/mod.rs) and colors from the active `Theme` — never hardcode pixel/point literals or RGB constants in views. Button symbols belong in [`crates/tiny-app/src/look/icons.rs`](crates/tiny-app/src/look/icons.rs), whose unit test verifies bundled glyph coverage.
6. **Dependencies**: Keep `Cargo.toml` minimal. Prefer crates already in `Cargo.lock`, justify every addition against the `10.5 MiB` binary ceiling, and verify with `scripts/budget.sh`.
7. **Shared tree, git & scratch hygiene**: Format only files you edited (`rustfmt --edition 2024 <file>`); never run `cargo fmt --all`, `cargo clean`, or private `CARGO_TARGET_DIR`. Never run git write commands (`commit`, `add`, `push`, `stash`, `checkout`). Write all temporary files under `../.octocode/tmp/<task>/` and stop spawned processes (`--pty-daemon`, test binaries) by exact PID before finishing.

### Working with other agents in this tree

Lessons from fixing all 14 findings of [docs/LSP_PLUGIN_REVIEW.md](docs/LSP_PLUGIN_REVIEW.md) with four parallel lanes while Codex and Cursor sessions edited the same tree. Board protocol: [skills/agents-working-together](skills/agents-working-together/SKILL.md).

| Practice | How it helped | Verdict |
|---|---|---|
| **One lane per disjoint file set**, claimed on the board before editing (`lsp-core` = `tiny-lsp`, `lsp-app` = app LSP worker, `plugin-life` = plugin lifecycle, `plugin-pkg` = package/CLI/examples) | Four lanes ran at once; no edit was lost or overwritten; workspace tests went from 317 to 373 with 0 failures | Good: keep it |
| **Name cross-lane contracts before work starts** (`OnDiagnostics` gains a version, `Server::on_exit`, `StagedInstall::commit` keeps its signature) | The producer landed each API first; the consumer built against it without waiting or guessing | Good: keep it |
| **Shared hot files** (`app/msg.rs`, `app/receive.rs`) take additive edits only, one at a time, each logged | Three lanes changed them with no conflict | Good: keep it |
| **A compile error in another lane's file means wait and retry**, never "fix" it | Mid-edit breakage cleared by itself; nobody reverted someone else's half-done work | Good: keep it |
| **A lane edited a file another lane owned** (`servers.rs`, `lifecycle.rs`) before the owner answered | Worked, but the owner learned of it late | Risky: ask first, or hand over the file in one message |
| **A lane's own "green" report** | Final gates on the combined tree still found a rustfmt miss in a shared file and over-limit files from another session | Not enough: one owner reruns every gate on the combined tree at the end |
| **Gate on counted results**, not the exit code: one `test result` line per test binary (17 today) | Catches a test binary that ends early yet exits `0` | Do it |

**Signing keys must outlive the session.** The original key for `examples/plugin-radar` was lost, so the
rebuilt plugin is signed with a new publisher key (`author:5a4854c7fa594e99`; private key
`~/.tinyeditor/keys/radar-example.key`, mode 0600, never in the repository). An install that pinned the old
key (`author:781dd7fc9d83bbb3`) refuses the update until the plugin is reinstalled. Keep publisher keys in
`~/.tinyeditor/keys/`, never under `.octocode/tmp/`.

---

## Limitations and non-goals

- **Editor & viewer size tiers**: Editable UTF-8 text buffers cap at `512 KiB`; larger (`512 KiB – 64 MiB`) or non-UTF-8 files open in the read-only virtualized viewer (line-range selection and `1 MiB`-capped copy); files above `64 MiB` are refused.
- **Syntax coloring**: Uses a fast table-driven lexical scanner (~30 built-in + data-plugin languages: comments, strings, numbers, keywords), not Tree-sitter grammars or semantic LSP tokens.
- **Git & restricted mode**: `git pull` is fast-forward only (`--ff-only`). Staging, unstaging, or discarding individual lines of untracked/newly-added or deleted files is refused by `git` (stage/discard the whole file). Untrusted repositories that configure git content `filter` drivers are not read until trusted because `git` has no flag to disable filters per invocation.
- **Undo & trash retention**: Per-file undo history (`<= 4 MiB` per file) lives in memory only and is intentionally cleared on exit so deleted secrets are never written to disk. Workspace file trash (`~/.tinyeditor/trash/`) retains items for `7` days up to `1 GiB`.
- **Extensions**: VS Code JavaScript/Node.js extensions do not run; only VS Code `*-color-theme.json` / `.vsix` color palettes import through `tinyeditor --install` (`colors` map only, not `tokenColors`).
- **Web tabs & OS support**: Native image/SVG/PDF/HTML/browser tabs (`wry`) embed `WKWebView` (macOS) or `WebView2` (Windows), hide while modals/menus cover the editor area (`WebTab::place(None)`), and fall back to text on Linux. Linux (`x86_64-unknown-linux-gnu`) and Windows (`x86_64-pc-windows-msvc`) targets type-check, while active runtime and `budget.sh` verification run on macOS.
- **Out of scope**: Built-in DAP debugger, three-way merge editor, git history graph UI, and workspace-wide LSP rename/code-actions.
