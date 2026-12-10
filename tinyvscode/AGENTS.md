# AGENTS.md — `tinyeditor` (`tinyvscode`)

Standalone Rust Cargo workspace (`edition = "2024"`, `rust-version = "1.95"`, independent of the parent Yarn workspace) building **`tinyeditor`**.

| Need | Path |
|---|---|
| Documentation index | [`docs/README.md`](docs/README.md) |
| Install and release files | [`docs/RELEASING.md`](docs/RELEASING.md) |
| User features, shortcuts, and `config.toml` settings | [`README.md`](README.md) · [`docs/FEATURES.md`](docs/FEATURES.md) |
| Architecture, roots, runtime flows, and efficiency bounds | [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) |
| Coding-agent MCP/ACP setup, tools, QoS, and CoW sandboxes | [`docs/AGENTS.md`](docs/AGENTS.md) · [`crates/tiny-agent/TINY_AGENT.md`](crates/tiny-agent/TINY_AGENT.md) |
| Plugin manifest, WebAssembly ABI, and host operations | [`docs/PLUGINS.md`](docs/PLUGINS.md) |
| Plugin scaffolding, Zod v4 schemas, and signing CLI | [`skills/create-plugin/SKILL.md`](skills/create-plugin/SKILL.md) |
| Multi-agent A2A hub, task DAGs, and parallel swarms | [`crates/tiny-agent/TINY_AGENT.md`](crates/tiny-agent/TINY_AGENT.md#direct-agent-tools) |
| VS Code benchmark hub and methodology | [`benchmark/README.md`](benchmark/README.md) · [`benchmark/VSCODE_COMPARISSON.md`](benchmark/VSCODE_COMPARISSON.md) |

## Reuse and ownership

Before adding a crate, protocol client or UI widget, check the workspace dependencies and the owning crate for an existing implementation. Route new entry points through the same validation, permissions and state transitions as their existing callers. Document the capability gap and measure release size or latency when a new runtime dependency is necessary.

## Runtime modes and crate graph

```mermaid
flowchart LR
  cli["tinyeditor CLI"] -->|"default"| ui["UI Thread (egui / tiny-app)"]
  cli -->|"--pty-daemon"| daemon["PTY Daemon (0700 socket)"]
  cli -->|"--mcp"| proxy["MCP Proxy (stdio JSON-RPC / tiny-agent)"]

  ui <-->|"Action / Msg"| workers["Git · Search · LSP · Plugin · Session Workers"]
  ui <-->|"binary frames"| daemon
  ui <-->|"redb"| store["~/.tinyeditor (tiny-config)"]
  proxy <-->|"0700 socket (3 s Ticket)"| ui
```

`tiny-app` depends only on `tiny-core` and `tiny-ui` among workspace crates; `tiny-ui` depends only on `egui`; `tiny-core` composes the eight UI-free domain crates (`tiny-config`, `tiny-git`, `tiny-search`, `tiny-lsp`, `tiny-plugin`, `tiny-terminal`, `tiny-agent`, `tiny-ocr`).

| Path | Owns |
|---|---|
| [`crates/tiny-app`](crates/tiny-app) | `egui` window (`app/`, `shell/`), editor views (`editor/`), terminal view & box glyphs (`terminal/`), Source Control UI (`scm/`), LSP popups (`lsp/`), Markdown/WebView (`markdown/`), UI plugin port (`host/`), and chat panel (`agent/`). Enforces `crates/tiny-app/clippy.toml` view denylist. |
| [`crates/tiny-ui`](crates/tiny-ui) | Design-system & renderer layer (`egui` only, zero `tiny-*` or `eframe` deps): `design/` (`surface`, `controls`, `loader`, `motion`, `glyphs`, `logo`, `long_text`, `gallery`), virtual `list`, `theme/`, `fonts/`, `icons`, `file_icons`, and `typeface`. |
| [`crates/tiny-core`](crates/tiny-core) | 6-layer UI-free core: `codec` & `notify`, confined `fs` (`WorkspaceRoots`, `conflict`, `imports`), `PieceBuffer`/`History`/`indent`, `grammar` tokenizer & `.vsix` reader, `SymbolIndex`, `timeline`, `lsp_offer` & `serve`, unified `plugin_host` (`AppHost` + `PluginWorker`), `Bridge`, and `--headless` server. |
| [`crates/tiny-terminal`](crates/tiny-terminal) | UI-free `alacritty_terminal` session (`AnsiPalette`), persistent `--pty-daemon`, and Kitty/iTerm2/`OSC 133`/`OSC 7501`/`DEC 2026` escape pre-scanner (`0` GUI deps). |
| [`crates/tiny-config`](crates/tiny-config) | `config.toml`, stack profiles, `state.redb` (`TRUST`, `SESSION`, `TERMINAL_STATE`, `CHOICES`, `PLUGIN_GRANTS`, `PLUGIN_KV`), OS keychain, and zero-`unsafe` local `0600`/loopback `ipc`. |
| [`crates/tiny-git`](crates/tiny-git) | Bounded `git` subprocesses (`--literal-pathspecs`, restricted mode, hunk/line patches) and CoW `AgentSandbox`. |
| [`crates/tiny-search`](crates/tiny-search) | In-process `ripgrep` search/walk and `search_text` (`5,000`-match cap with accurate `more` overflow flag). |
| [`crates/tiny-lsp`](crates/tiny-lsp) | Stdio JSON-RPC LSP client, built-in + plugin server catalog, detection, and contained installer. |
| [`crates/tiny-plugin`](crates/tiny-plugin) | `Manifest` v1 + legacy `api = 2..4`, streamed `PACKAGE_SIG_V1` Ed25519 verification, WebAssembly export checker, `wasmi` sandbox, `ViewNode`, DNS-pinned `net.fetch`, and atomic installer. |
| [`crates/tiny-ocr`](crates/tiny-ocr) | The OS text recognizer behind the `ocr` tool (Apple Vision on macOS, `Windows.Media.Ocr` on Windows, no engine elsewhere); runs only inside the `tinyeditor --ocr-worker` child process. |
| [`crates/tiny-agent`](crates/tiny-agent) | MCP server/proxy (`read`, `search`, `edit`, `write`, `context`, `open`, `ask`, `diagnostics`, `lsp`, `wasm_eval`, `a2a`, host-offered `ocr`, plus `plugin__<id>__<tool>`), Direct coding agent (`swarm` incl. CoW `worktree` mode, hybrid `memory`, `a2a` hub, circuit breakers, auto-compaction), `--agent-mcp` orchestrator, ACP v1 / Codex bridges, and `ExecGovernor`. |
| [`examples/`](examples) | Signed v1 plugins ([`plugin-polyglot`](examples/plugin-polyglot), [`plugin-radar`](examples/plugin-radar), [`plugin-workbench`](examples/plugin-workbench)) and legacy examples ([`plugin-panel`](examples/plugin-panel), [`plugin-todo`](examples/plugin-todo), [`plugin-summary`](examples/plugin-summary)). |

## Commands and release gates

Inside the `octocode` monorepo, run every `cargo` command through the build-slot wrapper with a named `OCTOCODE_LANE`:

```bash
slot() { OCTOCODE_LANE=tinyeditor node ../packages/octocode-native/scripts/build-slot.cjs -- "$@"; }

sh scripts/check-structure.sh
bash scripts/check-release.sh
slot cargo clippy --workspace --all-targets -- -D warnings
slot cargo test --workspace --no-fail-fast
slot cargo build --release -p tiny-app
node scripts/target-hygiene.mjs prune   # after gates, no cargo running: incremental caches, old builds, unused cross dirs
BUDGET_TMP=../.octocode/tmp/tinyeditor BUDGET_INPUT=isolated sh scripts/budget.sh target/release/tinyeditor
node --test skills/create-plugin/scripts/tests/plugin-tool.test.mjs
rustfmt --edition 2024 --check <touched-files.rs>
```

Development tooling stays out of the shipped binary: scripted screenshot runs (`TINYEDITOR_SMOKE*`), the scripted benchmarks and the design gallery (`TINYEDITOR_SMOKE_GALLERY=1`, every design token and shared control on one page) compile only for tests and with `--features scripted` (`slot cargo build --release -p tiny-app --features scripted`). The budget gate measures the default build. A helper that exists only for a scripted run carries `#[cfg(any(test, feature = "scripted"))]`. `TINYEDITOR_TIMING=1` prints, every five seconds, how long building a frame took and how long a whole frame took (build, tessellation and GPU submit: average, 95th percentile, worst), plus one line for each frame over 16.7 ms. `scripts/frame-profile.sh <binary built with --features scripted>` runs the fixed scenes (frames at rest, frames while scrolling, keystroke to frame under load) and prints their tables; a renderer or layout change is judged by that script, on a machine with a load average under 2. `python3 scripts/ui-audit.py <binary built with --features scripted>` takes a picture of every fixed scene (the editor, each side view, overlay and menu, the design gallery, and the chat in each state of a scripted conversation, `chat-demo:<state>`, in the right panel and as an editor tab) in the Light and the Dark theme, reads it back with OCR (`tesseract`) and checks it: the expected words, overlapping or cut text, doubled borders, the least contrast, and the centering of the empty editor. A scene that says whether it moves runs with motion left on (`TINYEDITOR_SMOKE_MOTION`): the run counts the frames the window draws by itself and takes a burst of pictures (`TINYEDITOR_SMOKE_FRAMES`), so a loader that stands still fails and so does a finished chat that keeps drawing. It prints one table and leaves the pictures and contact sheets under `AUDIT_TMP`. A new shared control gets a specimen in the gallery (`crates/tiny-ui/src/design/gallery.rs`), a new kind of chat row a line in the scripted conversation (`crates/tiny-app/src/agent/demo.rs`).

| Budget gate (`scripts/budget.sh`) | Ceiling |
|---|---|
| Release binary | `<= 10.75 MiB` (`11,272,192 B`) |
| First frame | `<= 200 ms` |
| Idle CPU over `6 s` | `<= 50 ms` |
| Resident memory with shell | `<= 150 MiB` (`153,600 KiB`) |
| Leaked child processes | `0` |

## Engineering rules

1. **File and function size:** Keep every `.rs` file under `crates/` and `examples/` at **`<= 400` lines** (`scripts/check-structure.sh`) and functions at **`<= 100` lines** (`clippy.toml`). Split by domain into folder submodules without leaving re-export shims.
2. **Strict lints and safety:** Every crate inherits `[lints] workspace = true` (`clippy::all = "deny"`, `pedantic = "warn"`, `-D warnings`). Production code never uses `.unwrap()`, `panic!`, `todo!`, or `dbg!`; use `?` with context or `expect("stated invariant")`. All nine library crates declare `#![forbid(unsafe_code)]`; `tiny-ocr`, the one crate that calls OS frameworks, declares `#![deny(unsafe_code)]` and allows each `unsafe` call only at an `#[expect(unsafe_code, reason = "...")]` site with a `SAFETY:` comment (two, in `macos.rs`; `tiny-core`'s boundary test counts them); and `tiny-app` declares `#![deny(unsafe_code)]` with a single documented `#[expect(unsafe_code, reason = "...")]` site in `shell/quit.rs` (macOS `Cmd+Q` delegate).
3. **Non-blocking UI thread and frame caching:** Never run `git`, search walks, WebAssembly calls, LSP I/O, network requests, session `redb` commits, or large file reads on the UI thread; dispatch to workers returning `Msg` with workspace/document generation checks. Recompute derived layouts, tokens, and rankings only when content or revision changes.
4. **Data integrity, trust, and confinement:** Route workspace paths through `editor::fileops::confined` (staged atomic saves never fall back to truncating in place on write/rename failure). Route `git` calls through `Repo::command` / `Repo::checked` with `--literal-pathspecs` and restricted-mode flags on untrusted folders.
5. **Design tokens and icons:** Read layout metrics from `crates/tiny-ui/src/design/mod.rs`, colors from `Theme`, and button glyphs from `crates/tiny-ui/src/icons.rs`. Views in `tiny-app` are checked by `crates/tiny-app/clippy.toml` (`disallowed-methods`) so a view never composes its own border, card, overlay frame, drop target, loader or timed animation: hairlines, `card`, `overlay_frame`, `drop_target` and `control_backdrop` come from `tiny_ui::design::surface`; spinners, typing dots and text sweeps from `tiny_ui::design::loader`; vector marks from `tiny_ui::design::glyphs` and the app's mark from `tiny_ui::design::logo`; virtualized scrolling lists from `tiny_ui::list`; and every ambient animation ticks through `tiny_ui::design::motion` (`ambient`, `flash`), which owns reduced motion and the hidden-window stop. A word in a pill (a commit's branch, a plugin badge) is `design::tag`; a number is `design::count_badge`. A long text that is laid out again on every edit goes through `tiny_ui::design::long_text` (`ChunkedLayout`), which lays out only the chunk an edit touched.
6. **Dependency discipline:** Reuse existing workspace crates (`Cargo.lock`) before adding dependencies; re-verify binary and RSS ceilings with `scripts/budget.sh` whenever dependencies change.
7. **Shared-tree, Git, and key hygiene:** Format only touched `.rs` files (`rustfmt --edition 2024 <file>`); never run `cargo fmt --all`, `cargo clean`, private `CARGO_TARGET_DIR`, or mutating `git` commands (`add`, `commit`, `push`, `stash`, `checkout`). Wait and retry when another agent's file has an in-flight compile error. Keep scratch data under `../.octocode/tmp/<task>/`, stop test/daemon processes by exact PID, and keep publisher `.key` files (`0600`) in `~/.tinyeditor/keys/`, never in temporary folders.

## Scope boundaries

- Editable UTF-8 buffers cap at `16 MiB` (`MAX_EDITOR_BYTES`; viewport-windowed above `2,000` lines); `16 MiB - 64 MiB` and non-UTF-8 files open in the virtualized read-only viewer; files above `64 MiB` are refused in the editor (closed-file MCP `read` streams arbitrary sizes in `64 KiB` chunks).
- Syntax highlighting keeps the table-driven lexical scanner as immediate fallback and overlays validated LSP semantic tokens when the server supports them. It does not use Tree-sitter.
- VS Code JS extensions do not run; `tinyeditor --install` imports only `colors` from VS Code themes.
- Debug adapters run as external processes through `tiny-lsp::dap`, never in Wasm; restricted folders cannot start them.
- Workspace LSP rename applies text edits in trusted roots; file create/rename/delete resource operations are refused. A three-way merge editor remains out of scope.
