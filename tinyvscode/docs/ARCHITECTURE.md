# Architecture, roots, flows, and efficiency

`tinyeditor` is a native Rust workspace that ships one executable (`tinyeditor`) serving three roles: the `egui` desktop window, the background PTY persistence host (`--pty-daemon`), and the stdio MCP proxy (`--mcp`).

## What `tinyeditor` optimizes for

- **Immediate UI thread:** Renders `egui` frames and handles input only; Git commands, `ripgrep` walks, LSP framing, WebAssembly calls, network requests, and `redb` session commits run on background workers and report back with typed `Msg` values.
- **Strict isolation:** Five zero-sibling foundation crates (`tiny-config`, `tiny-git`, `tiny-search`, `tiny-lsp`, `tiny-plugin`) and two UI-free engines (`tiny-terminal`, `tiny-agent`) compose inside `tiny-core` (`6` downward layers); `tiny-ui` isolates the `egui` design system (`0` `tiny-*` or `eframe` deps); `tiny-app` wires `tiny-core` and `tiny-ui` under a view-side Clippy deny-list.
- **Agent-native state:** Coding agents read unsaved buffers, live LSP diagnostics, and symbols directly from the open window instead of spawning duplicate language servers or overwriting unsaved edits on disk.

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
  app <-->|"0700 socket"| mcp
  app <-->|"binary frames"| term
```

## Roots, workspaces, warm pool, and profiles

Every window or parked slot holds a `WorkspaceSpec`:
- **No workspace (`--welcome`):** Opens the Welcome screen with recent folders, `.code-workspace` files, and start actions.
- **Single folder (`SingleFolder`):** Opens one directory root; paths resolve relative to that folder.
- **Multi-root (`MultiRoot`, up to `16` roots):** Loaded from a JSONC `.code-workspace` file or built in memory (**File: Add Folder to Workspace...**). Paths display and resolve as `<root_name>/<relative_path>`.

Path confinement and isolation across roots:
- **Per-root confinement (`WorkspaceRoots` + `fileops::confined`):** Canonicalizes each root, rejects `..`, `.git/` writes, case-collision overwrites, and escaping symlinks, and tracks trust (`restricted`) per root.
- **Warm workspace pool (`WorkspacePool`):** Switching projects in place (**File: Open Recent…**, `Ctrl+R`) parks the previous workspace in memory (up to `8` warm workspaces). Up to `workspace_warm_lsp` (`2` by default, max `8`) parked workspaces keep their language servers alive until `workspace_lsp_idle_secs` (`600 s` by default); parked MCP sockets stay reachable, background Git status updates apply in place, active and parked workspaces share one window-wide `BuildSemaphore`, plugin workers retire and rebind to the active workspace's `AppHost`, and `Go: Back / Forward` steps up to `64` locations across workspaces.
- **Stack profiles (`~/.tinyeditor/profiles/<name>/`):** Each named profile isolates its own `config.toml` (`[lsp]`, `[tasks]`, `[plugins]`), `plugins/` folder, and `state.redb` grants so unrelated language servers and extensions stay unloaded.
- **Long socket path fallback:** Window MCP sockets and `--pty-daemon` sockets live under `~/.tinyeditor/run/` (`0700`), automatically falling back to deterministic hashed `/tmp` user-only directories when `$TINYEDITOR_HOME` exceeds Unix `SUN_LEN`.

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
| **Edit, Save, and Save As** | Edits record one undo step and increment `Editor.revision`. Autosave stages bytes into a sibling temp file, syncs, and renames atomically; write or rename errors never fall back to truncating the original file. `Save As` writes once, then updates the path, disk stamp, built-in/plugin syntax language, view cache, and LSP registration in one step. |
| **Session persistence** | A background `SessionSaveQueue` serializes `state.redb` writes per `(home, WorkspaceSpec)`, coalesces rapid changes, retries failed commits even when the snapshot is unchanged, and flushes synchronously on window exit. |
| **LSP sync and queries** | Sends incremental UTF-16 range deltas without re-hashing full documents on the worker; `seq`-tagged `textDocument/hover`, completion, and signature requests cancel superseded queries automatically. |
| **Search** | Walks roots in parallel (`<= 4` threads, `16 MiB` line-buffer heap cap per worker) using `ripgrep` crates, overlays unsaved open tabs with `search_text`, caps merged hits at `5,000`, and carries `unreadBeyond` through the final MCP page when hit `5,001` exists. |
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
| Single release binary | `<= 10.5 MiB` (`10.18 MiB` observed; `opt-level = "z"` across all 10 workspace crates, full LTO, stripped) | Starts in `<= 200 ms` to Frame 1 (`130–181 ms` observed) and stays within `104–118 MiB` (`<= 150 MiB` budget) RSS with an active shell ([benchmarks](../benchmark/README.md)). |
