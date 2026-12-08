# Comparing `tinyeditor` and Visual Studio Code

Use this runbook to measure `tinyeditor` (`--headless`, desktop GUI + `--pty-daemon`, and `--mcp`) against Visual Studio Code (`Code.app` and `code` CLI) on the same host with identical inputs, isolated state, and repeatable metrics. For the December 8, 2026 measured run, see [`VSCODE_COMPARISSON_RESULTS_2026-12-08.md`](./VSCODE_COMPARISSON_RESULTS_2026-12-08.md); for historical budget gates and design bounds, see [`docs/PERFORMANCE_RUNS.md`](../docs/PERFORMANCE_RUNS.md) and [`docs/RESOURCE_DESIGN.md`](../docs/RESOURCE_DESIGN.md).

## Benchmark workflow

```mermaid
flowchart LR
  P["1. Preflight & Host Baseline"] --> I["2. Isolated Profiles & ZDOTDIR"]
  I --> M["3. Memory & VM Attribution"]
  M --> W["4. Alternating A/B Workloads"]
  W --> T["5. Multi-Terminal & Process Storms"]
  T --> L["6. Frame Latency, Cycles & Cleanup"]
```

## 1. Prerequisites and safety rules

Before running any benchmark, verify the binary, record background host activity, and lock down process isolation so live developer sessions on the machine are never touched.

1. **Build or verify the release binary.** Run commands from the `octocode` repository root. Always measure an optimized `release` binary (`opt-level = "s"`, `lto = "fat"`, stripped symbols) and record its byte size and SHA-256 digest:
   ```bash
   slot() { OCTOCODE_LANE=tinyeditor-bench node packages/octocode-native/scripts/build-slot.cjs -- "$@"; }
   (cd tinyvscode && slot cargo build --release -p tiny-app)
   shasum -a 256 tinyvscode/target/release/tinyeditor
   stat -f '%z bytes' tinyvscode/target/release/tinyeditor
   (cd tinyvscode && BUDGET_TMP=../.octocode/tmp/tinyeditor-budget sh scripts/budget.sh target/release/tinyeditor)
   ```
   Confirm all five release gates in [`scripts/budget.sh`](../scripts/budget.sh) pass (`<= 11,010,048` bytes, `<= 200 ms` first frame, `<= 50 ms` idle CPU over `6 s`, `<= 153,600 KiB` editor+shell RSS, `0` leaked non-daemon children).

2. **Snapshot host load and pre-existing editor PIDs.** Run [`host-usage.mjs`](../../skills/octocode-debugging/scripts/host-usage.mjs) from [`octocode-debugging`](../../skills/octocode-debugging/SKILL.md) before launching benchmark processes:
   ```bash
   node skills/octocode-debugging/scripts/host-usage.mjs --interval 2 --commands --top 15
   ```
   Check three preconditions in the JSON output:
   - `host.memory.pressure` is `"normal"` and `host.paging.activePaging` is `false` (active swap invalidates RSS and wall-time comparisons).
   - Record any pre-existing `Visual Studio Code`, `Cursor`, `claude`, or `rust-analyzer` root PIDs so teardown logic **never** signals a user session (`kill` only exact benchmark root PIDs and descendants matching your isolated `--user-data-dir` or `TINYEDITOR_HOME`).

3. **Keep Unix socket paths below 104 bytes on macOS (`sockaddr_un.sun_path`).** Both Electron (`<user-data-dir>/1.XX.0-main.sock`) and `tinyeditor` (`<TINYEDITOR_HOME>/profiles/default/run/pty-daemon.sock`) bind Unix domain sockets inside their profile directory. Deep temporary paths fail silently or fall back when the full path exceeds `104` bytes. Place scratch profiles under `../.octocode/tmp/<short>` (or a short symlink pointing into `../.octocode/tmp/octocode-debugging/<run>`) so full socket paths stay under `70` bytes, and remove the symlink during teardown.

## 2. Fairness controls (apples-to-apples setup)

Without explicit controls, editor benchmarks measure user extensions, shell prompt daemons, or double-counted shared libraries instead of the editors themselves. Apply all four controls on every run:

| Control | `tinyeditor` configuration | Visual Studio Code configuration | Why this matters |
|---|---|---|---|
| **Isolated state** | Fresh `0700` `TINYEDITOR_HOME` per run (`--trust <ws>`) | Fresh `--user-data-dir`, `--extensions-dir`, `--disable-extensions`, `--new-window`, `--disable-workspace-trust`, `--skip-welcome`, `--skip-release-notes` | Prevents user extensions, cached indexes, or restored tabs from polluting either editor. |
| **Built-in AI separation** | Native binary includes MCP/ACP bridge in-process (`0` background Node/Copilot runtimes) | Measure **two** configs: `chat.disableAIFeatures: true` (core workbench baseline) and default settings (`copilot-runtime` active) | Separates core Electron/workbench overhead from VS Code's default built-in AI helpers (`~440 MiB` delta). |
| **Shell startup parity (`ZDOTDIR`)** | `ZDOTDIR=<clean>` + `SHELL=/bin/zsh` | `ZDOTDIR=<clean>` + `SHELL=/bin/zsh` | Interactive Powerlevel10k / `gitstatusd -t 28` / `nvm` setups in `~/.zshrc` spawn `4–5` processes and `28+` threads per tab; `unsetopt GLOBAL_RCS` in `.zshenv` isolates editor + PTY multiplexer cost. |
| **Physical footprint vs summed RSS** | `host-usage.mjs` `memoryBytes` (`footprint`) + `rssBytes` | `host-usage.mjs` `memoryBytes` (`footprint`) + `rssBytes` | Electron maps `Electron Framework` and `dyld` shared pages into `7–10` helper processes, inflating summed `ps rss` (`~1.4–2.0 GiB`). macOS **physical footprint** (`top` MEM / `vmmap`) counts private dirty + anonymous memory without shared double-counting. Report both. |

### Minimal clean `ZDOTDIR` fixture

```bash
mkdir -p "$BENCH_DIR/zdot"
printf 'unsetopt GLOBAL_RCS\n' > "$BENCH_DIR/zdot/.zshenv"
: > "$BENCH_DIR/zdot/.zprofile"
printf 'PROMPT="bench%%%% "\n' > "$BENCH_DIR/zdot/.zshrc"
```

### Minimal VS Code `User/settings.json` (core workbench baseline)

```json
{
  "update.mode": "none",
  "telemetry.telemetryLevel": "off",
  "workbench.startupEditor": "none",
  "security.workspace.trust.enabled": false,
  "chat.disableAIFeatures": true,
  "task.allowAutomaticTasks": "on",
  "terminal.integrated.persistentSessionReviveProcess": "never"
}
```

## 3. What to check (the 9 benchmark dimensions)

| # | Dimension | What to measure | Primary tool / hook | Key invariant or pitfall |
|---:|---|---|---|---|
| `1` | **Artifact & dependency size** | On-disk binary/bundle bytes, helper `.app` count, dynamic libraries | `stat`, `du -sk`, `otool -L` | Verify `0` third-party `.dylib` dependencies in `tinyeditor`. |
| `2` | **Settled workspace memory, threads & FDs** | Physical footprint (`MiB`), summed tree RSS (`MiB`), process count, threads (`ps -M`), open FDs (`lsof -n -P -p`), idle CPU (`%`) | [`host-usage.mjs`](../../skills/octocode-debugging/scripts/host-usage.mjs) (`3` rounds after settle window) | On macOS, `lsof -p` exits with status `1` if one transient PID exits mid-scan while still writing valid rows to `stdout`; always parse `stdout` lines rather than discarding on exit `1`. |
| `3` | **Kernel VM region & idle CPU stacks** | `DefaultMallocZone` vs V8 `Memory Tag 255` vs PartitionAlloc `Memory Tag 253` vs Metal `IOSurface`/`IOAccelerator`; idle thread traps | `/usr/bin/vmmap --summary <pid>`, [`native-capture.sh`](../../skills/octocode-debugging/scripts/native-capture.sh) | Separates GPU Retina window backing (`~80–90 MiB` in GUI, `0` in `--headless`) from actual language/application heap (`~18 MiB` Rust `malloc` vs `~368 MiB` V8+PartitionAlloc in one VS Code `Renderer`). |
| `4` | **Cold CLI dispatch & startup milestones** | Interleaved wall (`ms`) and CPU (`ms`) across `tinyeditor --keys` vs `code --version`; UI `first frame`, `first presentation`, `workspace ready` | [`compare-runs.mjs`](../../skills/octocode-debugging/scripts/compare-runs.mjs) `--rounds 5 --warmup 1`, `TINYEDITOR_TIMING=1` | Alternating `old`/`new` order cancels thermal and background drift; require `exceedsSpread: true` before claiming a win. |
| `5` | **100k-file search, file-rewrite storm & buffer scaling** | `100,000`-file search (`50k` tracked + `50k` ignored `venv/`) hit parity + latency; `2,000`-file rewrite CPU delta; tail-line edit scaling (`1k → 100k` lines) | `compare-runs.mjs` (`--growth size`), MCP `search` / `edit` | Note denominator difference when comparing an MCP client wrapper against standalone `rg` (daemon search CPU accrues to `--headless`, not the client child). Check `exponent` / `nearestPower` (`0` = `O(1)`). |
| `6` | **Multi-terminal PTY scaling (`1, 5, 10, 20` PTYs)** | Total & per-terminal marginal footprint (`MiB/PTY`), RSS, threads, FDs, settled CPU across `1`, `5`, `10`, `20` live `/dev/ttys*` `/bin/zsh` sessions | `--pty-daemon` (`TAG_SPAWN` / session restore) vs VS Code `.vscode/tasks.json` (`runOn: "folderOpen"`) + `compare-runs.mjs --growth size` | Verify live TTY count (`ps -axo tty,args` where `tty != ??`) matches `N` before sampling so lazy or failed tasks never undercount. |
| `7` | **Concurrent ANSI RGB + Unicode flood (`8 × 100k` lines)** | End-to-end kernel-backpressured drain wall (`ms`), `lines/s`, `MiB/s`, editor+PTY-host CPU (`ms`), and `before → peak → settled` RSS retention | Gate-synchronized `perl` generator writing `800,000` 24-bit escape + box-drawing lines across `8` PTYs | Exclude generator (`perl`/`sh`) PIDs when summing editor + PTY-host CPU and RSS so only terminal ingestion and rendering are charged. |
| `8` | **Heavy child-process load & `PGID` reaping** | `64` concurrent ticking child workers (`8` PTYs × `8` workers) footprint/threads/CPU; `1,600` rapid fork+exec spawns (`8 × 200`); zombie (`Z`) & grandchild cleanup | `host-usage.mjs` during active fan-out; `ps` state scan after storm; `TAG_KILL` (`14`) grandchild survival check | Verify `0` `Z`-state zombies after rapid churn and `0` reparented (`PPID = 1`) grandchildren after stopping a session on [`--pty-daemon`](../crates/tiny-app/src/terminal/daemon/server.rs). |
| `9` | **Frame latency under load, multi-cycle retention & agent/LSP checks** | Keystroke-to-frame median/p95/max (`ms`) during simultaneous PTY flood + workspace search; `6`-cycle GUI & `24`-cycle `--headless` RSS curves; MCP/LSP guardrails | [`typing-load:50`](../crates/tiny-app/src/app/scripted/bench.rs), [`resource-cycles:6`](../crates/tiny-app/src/app/scripted/resource_bench.rs), [`--headless`](../crates/tiny-app/src/app/headless.rs), [`eval_pure`](../crates/tiny-plugin/src/eval_pure.rs) | Keep `tinyeditor` unoccluded on macOS during `TINYEDITOR_SMOKE` runs so AppKit/Metal delivers `ScreenshotCallback` frames without DisplayLink throttling. |

## 4. How to run each check

### A. Alternating CLI & workload comparisons (`compare-runs.mjs`)

```bash
node skills/octocode-debugging/scripts/compare-runs.mjs \
  --rounds 5 --warmup 1 \
  --old '"/Applications/Visual Studio Code.app/Contents/Resources/app/bin/code" --version' \
  --new 'tinyvscode/target/release/tinyeditor --keys'
```

To fit scaling exponents across buffer sizes (`1,000` to `100,000` lines) or terminal counts (`1` to `20` PTYs), write observations as `[{"variant":"tinyeditor","size":1,"footprintMiB":149.38}, ...]` and run:

```bash
node skills/octocode-debugging/scripts/compare-runs.mjs --file "$BENCH_DIR/scaling.json" --growth size
```

### B. Automated multi-PTY spawning in both editors

- **`tinyeditor` (`--pty-daemon`):** Launch `tinyeditor --trust "$WS"` with isolated `TINYEDITOR_HOME` and `ZDOTDIR`. Additional interactive PTYs can be opened either through `TINYEDITOR_SMOKE_DAEMON=1` (`TINYEDITOR_SMOKE_ACTION="new-terminal;;new-terminal;;..."`) or directly on `<TINYEDITOR_HOME>/profiles/default/run/pty-daemon.sock` (`TAG_SPAWN = 12` → `TAG_READY = 16`, `TAG_KILL = 14`).
- **Visual Studio Code (`1.149+`):** Write `.vscode/tasks.json` in the scratch workspace with `N` shell tasks configured with `"runOptions": { "runOn": "folderOpen" }` and `"presentation": { "reveal": "always", "panel": "new" }`, paired with `"task.allowAutomaticTasks": "on"` in `User/settings.json`. Have each task write its `$$` PID marker file (`echo $$ > "$WS/r_$i.pid"; exec /bin/zsh -f -i`) and wait until all `N` marker files exist plus a `2.5–3.0 s` settle window before sampling [`host-usage.mjs`](../../skills/octocode-debugging/scripts/host-usage.mjs).

### C. Keystroke-to-frame latency under PTY flood & multi-cycle resource audit

`tinyeditor` ships built-in scripted desktop benchmarks in [`crates/tiny-app/src/app/scripted/bench.rs`](../crates/tiny-app/src/app/scripted/bench.rs) and [`crates/tiny-app/src/app/scripted/resource_bench.rs`](../crates/tiny-app/src/app/scripted/resource_bench.rs):

```bash
# 50 paced keystrokes while streaming ~60k PTY lines + running concurrent workspace searches + LSP suggest probes
TINYEDITOR_HOME="$BENCH_DIR/home-typing" \
TINYEDITOR_SMOKE="$BENCH_DIR/typing-under-load.png" \
TINYEDITOR_SMOKE_FILE="src/m_0.rs" \
TINYEDITOR_SMOKE_ACTION="typing-load:50" \
tinyvscode/target/release/tinyeditor --trust "$WS"

# 6 full open/edit/search/terminal/close cycles checking parked History drop & orphan PTY reaping
TINYEDITOR_HOME="$BENCH_DIR/home-cycles" \
TINYEDITOR_SMOKE="$BENCH_DIR/resource-cycles.png" \
TINYEDITOR_SMOKE_ACTION="resource-cycles:6" \
tinyvscode/target/release/tinyeditor --trust "$WS"
```

### D. Kernel VM summary & idle native stacks (macOS)

```bash
/usr/bin/vmmap --summary "$EDITOR_PID" > "$BENCH_DIR/vmmap.txt"
bash skills/octocode-debugging/scripts/native-capture.sh --pid "$EDITOR_PID" --duration 2 --out "$BENCH_DIR/native-stacks"
```

## 5. Teardown and verification checklist

Every benchmark run must leave the host cleaner than it started:

1. **PID-scoped process cleanup:** Collect descendants from the spawned root PID plus processes whose `ps -axo pid,ppid,args` line contains your exact scratch `--user-data-dir` or `TINYEDITOR_HOME` path (excluding your pre-recorded live user VS Code PID). Send `SIGTERM`, wait `800 ms` (Electron helpers need ~`500–800 ms` to flush), then `SIGKILL` any stragglers.
2. **Verify zero leaked benchmark processes:** Confirm `ps -axo pid,tty,args` shows `0` remaining `tinyeditor`, `--pty-daemon`, `gitstatusd`, or scratch `Code Helper` processes from your benchmark paths, and `0` zombie (`Z`) processes.
3. **Verify live user sessions survived:** Confirm every pre-existing editor PID recorded in Step 1 (`ps -p <user_vscode_pid>`) is still running.
4. **Clean temporary workspaces:** Remove scratch `100k`-file fixtures, isolated `TINYEDITOR_HOME` / `--user-data-dir` trees, and short symlinks under `.octocode/tmp/`.
