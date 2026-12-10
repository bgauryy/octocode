# Architecture, roots, flows, and efficiency

`tinyeditor` is a native Rust workspace that ships one executable (`tinyeditor`) hosting the `egui` desktop window, background PTY persistence (`--pty-daemon`), workspace MCP (`--mcp`), a UI-free workspace (`--headless`), and agent ACP/MCP services (`--agent-api`, `--agent-mcp`). The [runtime surface catalog](../crates/tiny-agent/TINY_AGENT.md#runtime-surfaces-and-cli-modes) describes the agent entry points.

## What `tinyeditor` optimizes for

- The UI thread draws frames and takes input. Git, search, language-server I/O, WebAssembly, network, and session writes run on workers and return a `Msg`.
- `tiny-config`, `tiny-git`, `tiny-search`, `tiny-lsp`, and `tiny-plugin` do not depend on each other. `tiny-terminal` and `tiny-agent` have no UI. `tiny-core` composes them. `tiny-ui` is egui only. `tiny-app` connects the two.
- An agent reads unsaved buffers, live diagnostics, and symbols from the open window.

```mermaid
flowchart TB
  cli["tinyeditor binary"] -->|"window"| app["tiny-app (UI views + event loop)"]
  cli -->|"--pty-daemon"| term["tiny-terminal (VT grid + PTY daemon + Kitty/OSC)"]
  cli -->|"--mcp"| mcp["MCP stdio proxy (tiny-agent)"]

  app --> ui["tiny-ui (egui design system, virtual list, glyphs, fonts, Theme)"]
  app --> core["tiny-core (6-layer UI-free fs, buffer, grammar, notify, plugin_host, Bridge, --headless)"]
  core --> cfg["tiny-config (config.toml + state.redb + local 0600 IPC)"]
  core --> git["tiny-git (literal-path git + CoW sandboxes)"]
  core --> srch["tiny-search (in-process ripgrep)"]
  core --> lsp["tiny-lsp (JSON-RPC client + installer)"]
  core --> plg["tiny-plugin (wasmi + Ed25519 + curl)"]
  core --> term
  core --> mcp
  term --> cfg
  mcp --> cfg
  mcp --> git
  app <-->|"0700 socket"| mcp
  app <-->|"binary frames"| term
```

## Scrolling and input ownership

[`tiny-ui::scroll`](../crates/tiny-ui/src/scroll.rs) constructs every app scroll area, including virtual lists, editor panes, chat, popups and horizontal tab strips. Egui owns wheel smoothing, touch inertia, nested scroll propagation and repaint scheduling. Mouse drags keep selecting text; touch drags move content. The custom terminal consumes the same smoothed vertical delta once and leaves the horizontal axis available. Existing reduced-motion settings still govern animated reveals.

[`tiny-ui::input`](../crates/tiny-ui/src/input.rs) consumes exact shortcut chords and tracks IME composition per widget. Shift/Alt variants and key releases remain available to their owners. Focus and modal routing stay with the app's command dispatcher and widgets; the focused terminal consumes its keyboard, clipboard and IME events without taking pointer events. Clippy rejects direct scroll constructors and loose `consume_key` calls in app views.

The large editor selects its text window from the current scroll viewport and retains one viewport of overscan on each side. The window moves at viewport boundaries, so line-by-line wheel motion reuses its cached galley. Named row/gutter geometry prevents swapped dimensions; row height, display scale and glyph-atlas generation invalidate cached layouts when needed. Verify interaction behavior with the `tiny-ui` and `tiny-app` tests; measure actual frame latency with `scripts/frame-profile.sh` on an otherwise idle machine.

## Roots, workspaces, warm pool, and profiles

Every window or parked slot holds a `WorkspaceSpec`:
- **No workspace (`--welcome`):** Opens the Welcome screen with recent folders, `.code-workspace` files, and start actions.
- **Single folder (`SingleFolder`):** Opens one directory root; paths resolve relative to that folder.
- **Multi-root (`MultiRoot`, up to `16` roots):** Loaded from a JSONC `.code-workspace` file or built in memory (**File: Add Folder to Workspace...**). Paths display and resolve as `<root_name>/<relative_path>`.

Path confinement and isolation across roots:
- **Per-root confinement (`WorkspaceRoots` + `fileops::confined`):** Canonicalizes each root, rejects `..`, `.git/` writes, case-collision overwrites, and escaping symlinks, and tracks trust (`restricted`) per root.
- **Warm pool:** `Ctrl+R` (**File: Open Recent…**) parks the previous workspace. Up to 8 unpinned slots stay in memory; dirty files, pending file reads and active agent/debugger work pin their slot. `workspace_warm_lsp` of them (default 2, max 8) keep language servers until `workspace_lsp_idle_secs` (default 600 s). Parked MCP sockets stay open. Git status still updates. Every workspace in the window shares one build limit. Plugin workers rebind to the workspace in front. **Go: Back** and **Go: Forward** cover 64 locations.
- **Stack profiles (`~/.tinyeditor/profiles/<name>/`):** Each named profile isolates its own `config.toml` (`[lsp]`, `[tasks]`, `[plugins]`), `plugins/` folder, and `state.redb` grants so unrelated language servers and extensions stay unloaded.
- **Long socket path fallback:** Window MCP sockets and `--pty-daemon` sockets live under `~/.tinyeditor/run/` (`0700`), automatically falling back to deterministic hashed `/tmp` user-only directories when `$TINYEDITOR_HOME` exceeds Unix `SUN_LEN`.

## Agent harness ownership

The right panel contains two independent mechanisms. Tiny Agent routes saved API profiles through the built-in tool loop, or bridges external ACP/Codex profiles. CLI chat launches installed vendor executables through [`cli/headless`](../crates/tiny-agent/src/cli/headless/mod.rs); [`agent/cli_chat`](../crates/tiny-app/src/agent/cli_chat/mod.rs) owns up to eight independent UI sessions. Each running turn owns its process and event stream. Vendor CLI authentication stays with that executable. Its allowed actions comes from `[cli_chat] access`, which [`cli/headless/access.rs`](../crates/tiny-agent/src/cli/headless/access.rs) turns into each vendor's own permission flags; the person's enabled MCP servers join the launch through `tinyeditor --mcp-server` ([`agent/cli_chat/mcp.rs`](../crates/tiny-app/src/agent/cli_chat/mcp.rs)). Tiny Agent Wasm hooks do not wrap those calls. [Configuration](CONFIGURATION.md) identifies the settings owned by each mechanism.

## End-to-end runtime flows

```mermaid
sequenceDiagram
  participant U as User / Agent
  participant UI as UI Thread (App)
  participant W as Worker (Save / Search / LSP / Session)
  participant D as Disk / External Process

  U->>UI: Edit buffer or invoke action
  UI->>W: Dispatch typed job with workspace & revision
  W->>D: Staged temp write / git --literal-pathspecs / LSP delta / redb tx
  D-->>W: Result
  W-->>UI: Msg (applied only if workspace & generation still match)
```

| Flow | Steps and safety invariants |
|---|---|
| **Startup** | Opens the window and paints Frame 1 before loading fallback OS fonts, starting `--pty-daemon`, parsing the LSP catalog, or compiling WebAssembly plugins. |
| **Edit, Save, and Save As** | Edits record one undo step and increment `Editor.revision`. Ordinary saves stage bytes into a sibling temp file, sync, and rename atomically; a staged write or rename failure preserves the original. Hard-linked or differently owned files, and writable files in directories that refuse sibling creation, use an in-place write instead (see `tiny-core/src/fs/save.rs`). `Save As` writes once, then updates the path, disk stamp, built-in/plugin syntax language, view cache, and LSP registration in one step. |
| **Debugger** | The [shared debugger controller](../crates/tiny-lsp/src/dap/controller/mod.rs) owns one session group per workspace, including JS child targets and drives the UI-free [DAP transport](../crates/tiny-lsp/src/dap/mod.rs). Launch/attach, verified breakpoints, stepping, stack frames, nested variables and retained output are implemented. Completed children release their inspection state and transfer console entries (with originating session IDs) into root retention; stale child IDs are refused. Breakpoint edits propagate only the changed file. Output entries carry cached byte sizes for eviction. The JS/TS adapter is embedded; heavy adapters download only through explicit package installation. Workspace switches park and poll the session; restricted workspaces refuse adapter startup. See [debugger quality and agent-tool assessment](DEBUGGING.md). |
| **Editable excerpts** | [Search and Problems excerpts](../crates/tiny-app/src/app/excerpts.rs) edit the owning source buffer after checking its identity, revision and original line. They emit an LSP delta and use the editor's undo policy; Save remains in the source tab. |
| **Session persistence** | The shared `app::session::writer::WorkspaceSlot` serializes editor-session and terminal-list writes per `(home, WorkspaceSpec)` for active and parked workspaces. Partial saves merge pending fields without replacing unrelated editor state; failed commits leave the committed cache unchanged so retries run. Exit waits for prior writes and drains updates queued during its final commit. Idle cache entries can be evicted only when no caller holds their slot. Parked close/kill commits and snapshot cleanup run on tracked workers; window exit joins workers even after their workspace leaves the warm pool. Terminal scrollback snapshots are persisted separately. |
| **LSP events and coloring** | A bounded, wake-coalesced inbox routes server notices and retains interactive replies without blocking the reader. Server generations discard stale events. Semantic requests prefer viewport ranges, fall back to full responses, and overlay validated UTF-16 spans on local coloring. Text revision and request sequence checks prevent stale colors; shutdown dismisses pending interactions. |
| **LSP sync and queries** | Sends incremental UTF-16 range deltas without re-hashing full documents on the worker; `seq`-tagged `textDocument/hover`, completion, and signature requests cancel superseded queries automatically. |
| **Search** | Walks roots in parallel (`<= 4` threads, `64 KiB` SIMD chunked scanner with `16 MiB` line-buffer cap, NUL binary quit, and UTF-8/UTF-16 BOM decoding) using `ripgrep`'s `ignore` and `grep-regex` crates, overlays unsaved open tabs with `search_text`, caps merged hits at `5,000`, and carries `unreadBeyond` through the final MCP page when hit `5,001` exists. |
| **Terminals** | Shells run inside a detached `tinyeditor --pty-daemon` process (`setsid` + reaped launcher handle) so processes survive window restarts; explicit closes guard against PID reuse and escalate `SIGHUP` to `SIGKILL` after `200 ms`, and cold scrollback plus split `group_id` layouts snapshot into `state.redb`. |
| **Plugins** | Triggers compile `plugin.wasm` lazily against a shared `LazyTranslation` `wasmi` `Engine`/`Linker` and `16`-entry `SHA-256` module LRU cache on a per-plugin `PluginWorker` (`64`-slot queue + coalesced snapshots); retiring a generation on reload or workspace switch drops stale replies. |

## Efficiency design

| Mechanism | Bound / Behavior | Why it stays lean |
|---|---|---|
| Event-driven repaint | `0 Hz` idle (`<= 50 ms` CPU in `6 s`) | No polling render loop; filesystem watcher pauses when unfocused, and PTY/worker bursts coalesce wakeups. |
| Tiered file buffers | `<= 16 MiB` editable (`PieceBuffer`, windowed above `2,000` lines) · `<= 64 MiB` sparse viewer · streaming MCP `read` | Large logs open in a virtualized line-indexed viewer; closed-file MCP `read` streams `64 KiB` chunks without loading whole files into RAM. |
| Streamed package hashing | `64 KiB` buffer (`PACKAGE_SIG_V1`) | Verifying large plugin assets keeps verifier RSS flat regardless of asset size. |
| Bounded caches | `4 MiB` `redb` · `32 MiB` terminal images · `256` emoji glyphs · `4 MiB` undo/file · `16`-entry Wasm `Module` LRU | Prevents unbounded heap growth across long-lived multi-tab and multi-workspace sessions; OS fallback fonts stream directly into one single-face buffer without intermediate table copies. |
| Language-server memory guard | `lsp_max_rss_mb` (`4,096 MiB` default) + idle warm eviction | Reclaims runaway or idle background language servers automatically; `Process Explorer` runs `ps` and daemon queries off the UI thread. |
| Agent build governor | Window-wide `max_concurrent_builds = 2` + OS background QoS | Shares one `BuildSemaphore` across active and warm parked workspaces plus parallel ACP worktree slots, running `cargo`/`npm`/`pytest` jobs (direct or `sh -c`-wrapped) on efficiency cores (`taskpolicy -b` on macOS, `ionice`/`nice` on Linux). |
| Single release binary | `<= 10.75 MiB` target (latest measured snapshot `11,163,824 B` / `10.65 MiB` on aarch64-apple-darwin, with the `ocr` recognizer; the ceiling was raised from 10.5 MiB with the measurement in `scripts/budget.sh`; earlier [validation](DEBUGGER_VALIDATION.md#core-optimization-follow-up); `opt-level = "z"` across all 11 workspace crates and the cold crates, `-Os` on hot UI/shaping/regex/terminal engines, full LTO, `strip = "symbols"`) | Starts in `<= 200 ms` to Frame 1 (`105–148 ms` observed) and stays within `108–127 MiB` (`<= 150 MiB` budget) RSS with an active shell ([benchmarks](../benchmark/README.md)). |

## Incremental work and cache freshness

Stable-count `PieceBuffer` edits refresh only the affected 32-chunk groups. Structural edits still rebuild group summaries, preserving Unicode and LSP offsets. Symbol walk validation uses bounded parallel metadata checks; warm hits refresh eviction recency. Per-file stamps remain necessary to observe external edits.

Chat history listing reuses bounded projections on Unix when file identity, modification/change times and length match. Atomic replacement, archive transitions and removal invalidate a hit. Other platforms keep authoritative journal reads. The cache changes no on-disk format and does not cache whole conversations.

## Tiny Agent Wasm hooks

Personal API profiles carry optional before/after tool hooks into the native agent harness. Matching calls run through the hook lifecycle, including the separate swarm read and worktree executors; matching reads leave the parallel fast path. Evaluation crosses the workspace connector to the existing pure `wasm_eval` sandbox, outside UI rendering. Before-hook failures block dispatch; after-hook reports retain the original outcome subject to normal output limits. Existing tool permissions remain authoritative. See [the hook contract and costs](AGENT_HOOKS.md).

See [execution isolation](isolation.md) for the separate pure Wasm, plugin-capability and native script boundaries, and [hook setup](AGENT_HOOKS.md) for per-profile controls and installed-package assets.

## Workspace checkpoint storage

`Session` carries editor view metadata, split state and external CLI conversation references. Dirty text is stored as SHA-256-addressed UTF-8 blobs in the existing redb session table. Blob insertion, manifest publication and removal of unreferenced blobs share a transaction. Reads validate hashes; a corrupt manifest prevents unsafe blob collection. The UI retains one `Arc<str>` per dirty revision, and writer payload clones share that allocation. Successfully closed workspaces release their idle writer slot, including its committed draft references.

The ordered writer compares its committed baseline with the database inside the publishing transaction. A different checkpoint from another window is rejected; this fences stale writes but is not an exclusive runtime lease. Terminal metadata uses the complete `WorkspaceSpec` key. The production PTY daemon allocates IDs through the persistent store so IDs do not repeat after a daemon restart. Restore first attempts attachment; failure produces a stopped view with retained output and an explicit shell-start action.

Workspace close and normal window shutdown await checkpoint acknowledgement. Terminal snapshot errors propagate through these close jobs. Periodic checkpoints use background writers; unacknowledged edits remain vulnerable to forced termination. File-read results received while hidden stay with their workspace until activation. See [Workbench](WORKBENCH.md#close-and-resume) for user-visible behavior and limitations.
