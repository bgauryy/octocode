# AGENTS.md — `tinyeditor` (`tinyvscode`)

Standalone Rust Cargo workspace (`edition = "2024"`, `rust-version = "1.95"`, independent of the parent Yarn workspace) building **`tinyeditor`**.

| Need | Path |
|---|---|
| Documentation index | [`docs/README.md`](docs/README.md) |
| Install and release files | [`docs/RELEASING.md`](docs/RELEASING.md) |
| User features, shortcuts, and `config.toml` settings | [`README.md`](README.md) · [`docs/FEATURES.md`](docs/FEATURES.md) |
| Architecture, roots, runtime flows, and efficiency bounds | [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) |
| Coding-agent MCP/ACP setup, tools, QoS, and CoW sandboxes | [`docs/AGENTS.md`](docs/AGENTS.md) |
| Plugin manifest, WebAssembly ABI, and host operations | [`docs/PLUGINS.md`](docs/PLUGINS.md) |
| Plugin scaffolding, Zod v4 schemas, and signing CLI | [`skills/create-plugin/SKILL.md`](skills/create-plugin/SKILL.md) |
| Multi-agent lane coordination | [`skills/agents-working-together/SKILL.md`](skills/agents-working-together/SKILL.md) |
| VS Code benchmark hub, playbook, and measured results | [`benchmark/README.md`](benchmark/README.md) · [`benchmark/VSCODE_COMPARISSON.md`](benchmark/VSCODE_COMPARISSON.md) · [`benchmark/VSCODE_COMPARISSON_RESULTS_2026-12-08.md`](benchmark/VSCODE_COMPARISSON_RESULTS_2026-12-08.md) |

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

Only `tiny-app` depends on the seven library crates; the seven library crates are UI-free and do not depend on one another.

| Path | Owns |
|---|---|
| [`crates/tiny-app`](crates/tiny-app) | `egui` window (`app/`, `shell/`, `look/`), text editor & confined writes (`editor/`), terminals & PTY daemon (`terminal/`), Source Control (`scm/`), LSP UI/workers (`lsp/`), Markdown/WebView (`markdown/`), plugin `AppHost` & `--plugin` CLI (`host/`), and MCP/ACP bridge (`agent/`). |
| [`crates/tiny-config`](crates/tiny-config) | `config.toml`, stack profiles, and `state.redb` (`TRUST`, `SESSION`, `TERMINAL_STATE`, `CHOICES`, `PLUGIN_GRANTS`, `PLUGIN_KV`). |
| [`crates/tiny-git`](crates/tiny-git) | Bounded `git` subprocesses (`--literal-pathspecs`, restricted mode, hunk/line patches) and CoW `AgentSandbox`. |
| [`crates/tiny-search`](crates/tiny-search) | In-process `ripgrep` search/walk and `search_text` (`5,000`-match cap with accurate `more` overflow flag). |
| [`crates/tiny-lsp`](crates/tiny-lsp) | Stdio JSON-RPC LSP client, built-in + plugin server catalog, detection, and contained installer. |
| [`crates/tiny-plugin`](crates/tiny-plugin) | `Manifest` v1 + legacy `api = 2..4`, streamed `PACKAGE_SIG_V1` Ed25519 verification, WebAssembly export checker, `wasmi` sandbox, `ViewNode`, DNS-pinned `net.fetch`, and atomic installer. |
| [`crates/tiny-notify`](crates/tiny-notify) | Toast cap (3), bounded waiting queue, eviction callback resolution (`take_evicted`), progress, and history. |
| [`crates/tiny-agent`](crates/tiny-agent) | MCP server/proxy (`read`, `search`, `edit`, `write`, `context`, `open`, `notify`, `diagnostics`, `lsp`, `wasm_eval`, plus `plugin__<id>__<tool>`), `64 KiB` streaming `ReadResult::from_reader`, ACP v1 client, and `ExecGovernor`. |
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
BUDGET_TMP=../.octocode/tmp/tinyeditor sh scripts/budget.sh target/release/tinyeditor
node --test skills/create-plugin/scripts/tests/plugin-tool.test.mjs
rustfmt --edition 2024 --check <touched-files.rs>
```

| Budget gate (`scripts/budget.sh`) | Ceiling |
|---|---|
| Release binary | `<= 10.5 MiB` (`11,010,048 B`) |
| First frame | `<= 200 ms` |
| Idle CPU over `6 s` | `<= 50 ms` |
| Resident memory with shell | `<= 150 MiB` (`153,600 KiB`) |
| Leaked child processes | `0` |

## Engineering rules

1. **File and function size:** Keep every `.rs` file under `crates/` and `examples/` at **`<= 400` lines** (`scripts/check-structure.sh`) and functions at **`<= 100` lines** (`clippy.toml`). Split by domain into folder submodules without leaving re-export shims.
2. **Strict lints and safety:** Every crate inherits `[lints] workspace = true` (`clippy::all = "deny"`, `pedantic = "warn"`, `-D warnings`). Production code never uses `.unwrap()`, `panic!`, `todo!`, or `dbg!`; use `?` with context or `expect("stated invariant")`. `unsafe` is forbidden outside the documented local `#[expect(unsafe_code, reason = "...")]` sites in `shell/quit.rs` and `tiny-lsp` signal handling.
3. **Non-blocking UI thread and frame caching:** Never run `git`, search walks, WebAssembly calls, LSP I/O, network requests, session `redb` commits, or large file reads on the UI thread; dispatch to workers returning `Msg` with workspace/document generation checks. Recompute derived layouts, tokens, and rankings only when content or revision changes.
4. **Data integrity, trust, and confinement:** Route workspace paths through `editor::fileops::confined` (staged atomic saves never fall back to truncating in place on write/rename failure). Route `git` calls through `Repo::command` / `Repo::checked` with `--literal-pathspecs` and restricted-mode flags on untrusted folders.
5. **Design tokens and icons:** Read layout metrics from `crates/tiny-app/src/look/design/mod.rs`, colors from `Theme`, and button glyphs from `crates/tiny-app/src/look/icons.rs`.
6. **Dependency discipline:** Reuse existing workspace crates (`Cargo.lock`) before adding dependencies; re-verify binary and RSS ceilings with `scripts/budget.sh` whenever dependencies change.
7. **Shared-tree, Git, and key hygiene:** Format only touched `.rs` files (`rustfmt --edition 2024 <file>`); never run `cargo fmt --all`, `cargo clean`, private `CARGO_TARGET_DIR`, or mutating `git` commands (`add`, `commit`, `push`, `stash`, `checkout`). Wait and retry when another agent's file has an in-flight compile error. Keep scratch data under `../.octocode/tmp/<task>/`, stop test/daemon processes by exact PID, and keep publisher `.key` files (`0600`) in `~/.tinyeditor/keys/`, never in temporary folders.

## Scope boundaries

- Editable UTF-8 buffers cap at `16 MiB` (`MAX_EDITOR_BYTES`; viewport-windowed above `2,000` lines); `16 MiB - 64 MiB` and non-UTF-8 files open in the virtualized read-only viewer; files above `64 MiB` are refused in the editor (closed-file MCP `read` streams arbitrary sizes in `64 KiB` chunks).
- Syntax highlighting uses a table-driven lexical scanner, not Tree-sitter or semantic tokens.
- VS Code JS extensions do not run; `tinyeditor --install` imports only `colors` from VS Code themes.
- Out of scope: built-in DAP debugger, three-way merge editor, and workspace-wide LSP rename.
