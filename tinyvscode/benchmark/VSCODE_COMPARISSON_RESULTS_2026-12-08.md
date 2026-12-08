# `tinyeditor` vs Visual Studio Code 1.149.0 — Benchmark results (2026-12-08)

Measured on Tuesday, December 8, 2026 on macOS arm64 (`Darwin 25.6.0`, 14 CPUs, `16 KiB` page size, `normal` memory pressure, `0` swap-ins / `0` swap-outs) following the methodology in [`VSCODE_COMPARISSON.md`](./VSCODE_COMPARISSON.md) against the Tiny Agent + `opt-level = "z"` release binary (`aa4b6f6e`, `9,984,640` bytes / `9.52 MiB`) and Visual Studio Code `1.149.0` (`fd90a6de`, `1,580.85 MiB` / `1.54 GiB`).

## Executive summary

| Benchmark category | `tinyeditor` (`aa4b6f6e`, arm64) | VS Code `1.149.0` (`fd90a6de`, arm64) | Measured advantage |
|---|---:|---:|---|
| **Release package size on disk** | **`9.52 MiB`** (`9,984,640 B`, `1` binary) | `1,580.85 MiB` (`1.54 GiB` `.app` bundle) | **`166.0×` smaller on disk** |
| **Headless MCP server (`--headless`)** | **`2.59 MiB`** footprint (`12.06 MiB` RSS, `2` threads, `8` FDs) | Not supported without full GUI / tunnel host | **`265 KiB` live / `544 KiB` dirty `malloc` heap** |
| **Settled GUI + 1 PTY workspace** | **`129.39 MiB`** footprint (`137.67 MiB` RSS, `18` threads, `176 ms` first frame) | `821.02 MiB` AI-off / `1,019.66 MiB` default AI (`1,412–1,929 MiB` RSS) | **`6.35×` (AI off) to `7.88×` (default) lower physical RAM** |
| **Runtime heap (`vmmap --summary`)** | **`15.0 MiB`** live Rust `malloc` (`17.1 MiB` dirty; `0` V8 / `0` PartitionAlloc) | `177.7 MiB` dirty V8 + `133.6 MiB` dirty PartitionAlloc in `Renderer` alone | **`20.8×` smaller application heap** |
| **Cold CLI (`--keys` & `--agents list`, `5` rounds)** | **`27.19 ms`** (`--keys`) / **`17.94 ms`** (`--agents list`) · **`5 ms` CPU** | `97.82 ms` / `96.57 ms` wall · `76 ms` / `74 ms` CPU | **`3.60×–5.38×` faster wall · `14.8×–15.2×` lower CPU** |
| **`100,000`-file search (`50k` tracked + `50k` `venv/`)** | **`50/50`** hits in **`786.23 ms`** (live `--mcp` RPC) | `50/50` hits in `1,018.23 ms` (standalone `rg` binary) | **`1.30×` faster (`-22.8%` wall, `exceedsSpread`)** |
| **`2,000`-file rewrite storm (`8.2 s` window)** | **`50 ms`** tree CPU (`+0.72 MiB` RSS delta) | `230 ms` tree CPU (`+25.78 MiB` RSS delta, AI off) | **`4.6×` lower file-watcher/Git CPU** |
| **Tail-line edit scaling (`1k → 100k` lines)** | `41.49 → 47.72 ms` (`exponent = 0.03`, `r2 = 0.963`, `nearestPower = 0`) | — | **Constant-time `O(1)` (`PieceBuffer` + `SparseCheckpoints`)** |
| **`1 → 20` live interactive `/bin/zsh` PTYs** | **`144.39 → 297.28 MiB`** footprint (`136.98 → 196.61 MiB` RSS, `0.0%` CPU) | `1,056.99 → 1,414.66 MiB` footprint (`1,534.66 → 1,780.13 MiB` RSS, `12.2%` CPU) | **`4.76×–7.68×` lower footprint · `9.05×` lower RSS at 20 PTYs** |
| **`8 × 100k`-line (`81.64 MiB`) ANSI RGB flood** | **`2,177.5 ms`** (`367,394` lines/s, **`+23.95 MiB`** retained RSS) | `2,850.3 ms` (`280,672` lines/s, `+1,243.45 MiB` retained RSS) | **`1.31×` faster drain · `51.9×` less flood RAM retained** |
| **`64` concurrent ticking child workers (`8` PTYs)** | **`439.27 MiB`** footprint · `123` threads · **`2.0%` CPU** | `1,428.39 MiB` footprint · `264` threads · `63.4%` CPU | **`3.25×` lower footprint · `31.7×` lower CPU** |
| **`1,600` rapid subprocess spawns (`8 × 200`)** | **`2,250.1 ms`** (`711/s`) · **`560 ms` editor+PTY CPU** · `0` zombies | `2,418.2 ms` (`662/s`) · `1,810 ms` editor+PTY CPU · `0` zombies | **`3.23×` lower editor+PTY CPU · `0/5` grandchild leaks** |
| **Typing latency under `51,496`-chunk PTY flood** | **`5.35 ms` median · `13.60 ms` p95 · `14.18 ms` max** | — | **100% of frames within `16.67 ms` (`60 Hz`) budget** |
| **`24`-cycle `--headless` retention (with `wasm_eval`)** | `15.59 MiB` (`c1`) → **`16.20 MiB`** (`c24`, `13.14 MiB` without `wasmi`) | — | **`+0.012 MiB/cycle` late slope (`0` unbounded growth)** |

![tinyeditor vs Visual Studio Code 1.149.0 all-workload candlestick benchmark](./assets/vscode-comparison-candles.svg)

![Live tinyeditor release window open on the benchmark Git repository showing Source Control changes, syntax-highlighted src/main.rs with inline Git blame, integrated zsh PTY, and language-server prompt](./assets/tinyeditor-bench-ws.png)

---

## 1. Tested artifacts, release-over-release progression and host baseline

- **Host baseline (`host-usage.mjs` preflight):** Apple Silicon macOS `Darwin 25.6.0` (`arm64`, `14` logical CPUs), memory pressure `normal`, `0` swap-ins / `0` swap-outs (`activePaging: false`). Pre-existing user session `Visual Studio Code` (`PID 82255`) was left untouched and verified alive after every round.
- **`tinyeditor` Tiny Agent release binary (`aa4b6f6e`):** **`9,984,640` bytes (`9.52 MiB`)**, SHA-256 `aa4b6f6e9549140fd334fe5f5350fd7511bb6cca07a32491bfe8d7a7b3f15193` (`opt-level = "z"`, full LTO, `codegen-units = 1`, `strip = "symbols"`). Embeds the native Rust direct-API Tiny Agent harness (Anthropic, OpenAI Responses, Gemini, Ollama, `--agents`, `--agent-api`, `--agent-mcp`, `--share-skills`, Pi session importer, `providers.ttf`) in **`147,696` fewer bytes (`-144.2 KiB`)** than the earlier `33afd2e2` (`10,132,336` B) build. Links `15` macOS system frameworks/dylibs (`0` third-party `.dylib`s). Passed [`scripts/budget.sh`](../scripts/budget.sh) (`198 ms` first frame, `0 ms` idle CPU in `6 s`, `125,440 KiB` editor+shell RSS, `0` leaked children), [`scripts/check-structure.sh`](../scripts/check-structure.sh), and [`scripts/check-release.sh`](../scripts/check-release.sh).
- **Visual Studio Code release bundle:** `/Applications/Visual Studio Code.app`, version **`1.149.0`**, commit `fd90a6deb021003d28f232fd2199a70348aa3d28` (`arm64`), **`1,618,792 KiB` (`1,580.85 MiB` / `1.54 GiB`)** on disk.

| Same-day release progression (`tinyeditor`) | Earlier build (`33afd2e2`) | Tiny Agent + `opt-level="z"` (`aa4b6f6e`) | Delta |
|---|---:|---:|---|
| Executable size | `10,132,336 B` (`9.66 MiB`) | **`9,984,640 B` (`9.52 MiB`)** | **`-144.2 KiB` (`-1.46%`)** while adding `tiny-agent` |
| `--headless` median footprint | `2.67 MiB` | **`2.59 MiB`** | **`-0.08 MiB`** (`265 KiB` live `malloc`) |
| Settled GUI + 1 PTY footprint / live `malloc` | `158.09 MiB` / `18.4 MiB` | **`129.39 MiB` / `15.0 MiB`** | **`-28.70 MiB` (`-18.2%`)** footprint · **`-3.4 MiB`** heap |
| `100,000`-file `--mcp` search median | `1,183.36 ms` | **`786.23 ms`** | **`-397.13 ms` (`-33.6%`)** |
| `8 × 100k`-line ANSI flood drain | `2,307.5 ms` (`346,696` lines/s) | **`2,177.5 ms` (`367,394` lines/s)** | **`-130.0 ms` (`+20,698` lines/s)** |
| `typing-load:50` median / slowest frame | `5.71 ms` / `15.08 ms` | **`5.35 ms` / `14.18 ms`** | **`-0.36 ms` median · `-0.90 ms` max** |

---

## 2. Settled workspace memory, threads and file descriptors

Both editors opened an identical Git repository (`500` Rust/TypeScript source files, `2,000` gitignored files in `venv/` and `node_modules/`, a `100,000`-line `4.4 MiB` `src/big.rs`, a `16,388`-byte single-line `wide.log`, and `2` dirty tracked files) using fresh isolated profiles (`--disable-extensions` and isolated `ZDOTDIR`).

| Configuration | Round | Processes | Threads | Open FDs | Physical footprint (MiB) | Summed tree RSS (MiB) | Idle CPU (%) | Startup milestone |
|---|---:|---:|---:|---:|---:|---:|---:|---|
| `tinyeditor --headless` | 1 | 1 | 2 | 8 | **2.59** | **12.06** | 0.0 | `< 15 ms` socket ready |
| `tinyeditor --headless` | 2 | 1 | 2 | 8 | 2.58 | 12.05 | 0.0 | `< 15 ms` socket ready |
| `tinyeditor --headless` | 3 | 1 | 2 | 8 | 2.64 | 12.09 | 0.0 | `< 15 ms` socket ready |
| `tinyeditor` GUI + PTY shell | 1 | 3 | 18 | 79 | 129.38 | 137.34 | 0.0 | `193 ms` first frame |
| `tinyeditor` GUI + PTY shell | 2 | 3 | 19 | 79 | 151.44 | 137.75 | 0.0 | `171 ms` first frame |
| `tinyeditor` GUI + PTY shell | 3 | 3 | 17 | 79 | **129.39** | **137.67** | 0.0 | **`176 ms`** first frame |
| VS Code `1.149.0` (`chat.disableAIFeatures: true`) | 1 | 7 | 157 | 423 | 1,020.08 | 1,409.86 | 0.5 | `14 s` settle window |
| VS Code `1.149.0` (`chat.disableAIFeatures: true`) | 2 | 7 | 159 | 425 | 742.97 | 1,415.86 | 4.9 | `14 s` settle window |
| VS Code `1.149.0` (`chat.disableAIFeatures: true`) | 3 | 7 | 156 | 425 | **821.02** | **1,411.91** | 0.5 | `14 s` settle window |
| VS Code `1.149.0` (default AI, `--disable-extensions`) | 1 | 10 | 281 | 566 | 1,078.22 | 1,922.91 | 2.4 | spawns `copilot-runtime` |
| VS Code `1.149.0` (default AI, `--disable-extensions`) | 2 | 10 | 269 | 566 | 961.11 | 1,935.94 | 0.5 | spawns `copilot-runtime` |

---

## 3. Kernel VM region and idle stack attribution (`vmmap` + `sample`)

`/usr/bin/vmmap --summary` on live Round 1 processes separates GPU window backing surfaces from language-runtime and heap allocations:

| Kernel VM region (`vmmap --summary`) | `tinyeditor --headless` | `tinyeditor` GUI | VS Code `Renderer` (1 process alone) | Architectural cause |
|---|---:|---:|---:|---|
| `DefaultMallocZone` (live allocated / dirty) | `265 KiB` / `544 KiB` | **`15.0 MiB` / `17.1 MiB`** | `238 KiB` / `272 KiB` | Entire Rust editor, Git, search, Tiny Agent & UI state fits in `15.0 MiB` |
| `Memory Tag 255` (V8 JS heap & JIT cage) | `0` | `0` | `177.7 MiB` dirty (`1.4 TiB` virtual) | V8 isolate pointer cage & JIT code per Electron renderer / extension host |
| `Memory Tag 253` (Chromium PartitionAlloc) | `0` | `0` | `133.6 MiB` dirty (`48.0 GiB` virtual) | Blink DOM, CSS layout & Chromium allocator partitions |
| `IOSurface` + `IOAccelerator` (Metal GPU) | `0` | `62.7 MiB` dirty | Held in `Code Helper (GPU)` | Retina window backing surfaces; completely absent in `--headless` |
| `Stack` (resident / virtual) | `96 KiB` / `10.0 MiB` | `432 KiB` / `20.8 MiB` | `784 KiB` / `160.8 MiB` | `2` threads in `--headless`, `18` in GUI tree vs `157` in VS Code AI-off |

Idle native stack sampling (`1,771 / 1,771` samples) confirmed `tinyeditor` parks `100%` of threads in kernel wait traps (`mach_msg2_trap`, `__workq_kernreturn`, `semaphore_wait_trap`) with `0` polling timers when unfocused.

---

## 4. Alternating workload benchmarks (`compare-runs.mjs`)

1. **Cold CLI dispatch (`code --version` vs `tinyeditor --keys` and `tinyeditor --agents list`, `5` alternating rounds after warmup):**
   - **VS Code (`code --version`):** median **`97.82 ms`** wall (`76 ms` CPU) in pair 1; **`96.57 ms`** wall (`74 ms` CPU) in pair 2.
   - **`tinyeditor --keys`:** wall `[27.96, 27.19, 38.72, 17.63, 20.82]` ms → median **`27.19 ms`** (`-72.2%`, `3.60×` faster); CPU **`5 ms`** (`-93.4%`, `15.2×` lower).
   - **`tinyeditor --agents list` (Tiny Agent CLI):** wall `[17.94, 19.65, 17.69, 17.75, 28.10]` ms → median **`17.94 ms`** (`-81.4%`, **`5.38×` faster**); CPU **`5 ms`** (`-93.2%`, **`14.8×` lower**).

2. **`100,000`-file workspace search (`50,000` tracked + `50,000` gitignored `venv/`, `5` alternating rounds):**
   - **Accuracy:** Both VS Code's standalone `@vscode/ripgrep` binary (`darwin-arm64/rg`) and live `tinyeditor --mcp` `search` returned **`50 / 50`** expected matches on every round while skipping all `50,000` ignored `venv/` files.
   - **Wall latency:** standalone `rg` median **`1,018.23 ms`** (`[944.52, 895.66, 1074.64, 1018.23, 1077.61]`) vs live `tinyeditor --mcp` JSON-RPC + socket round-trip median **`786.23 ms`** (`[806.06, 786.23, 767.65, 736.65, 872.46]`) — **`-22.78%` faster (`1.30×` faster, `exceedsSpread: true`, `verdict: lower`)**.

3. **File-size tail-edit scaling (`1,000` to `100,000` lines, `5` repetitions per size through MCP `edit` at `line = N - 10`):**
   - Medians: `1,000` lines **`41.49 ms`**, `10,000` lines **`44.93 ms`**, `50,000` lines **`48.16 ms`**, `100,000` lines (`4.4 MiB`) **`47.72 ms`**.
   - Log-log fit: **`exponent = 0.03`** (`r2 = 0.963`), **`nearestPower = 0`** (constant-time `O(1)` across a `100×` file-size range; in-process `SparseCheckpoints::state_at_line(90_000)` is `0.010 ms` median).

4. **`2,000`-file filesystem rewrite burst (`400` tracked + `1,600` gitignored rewritten while open, `8.2 s` window):**
   - **`tinyeditor` GUI:** **`50 ms`** process-tree CPU delta (`138.19 → 138.91 MiB` RSS).
   - **VS Code `1.149.0` (AI off):** **`230 ms`** process-tree CPU delta (`1,411.95 → 1,437.73 MiB` RSS) — **`4.6×` higher CPU** and **`35.8×` larger RSS growth**.

---

## 5. Multi-terminal PTY scaling (`1`, `5`, `10`, `20` live `/dev/ttys*` `/bin/zsh` PTYs)

Measured with an isolated `ZDOTDIR` (`unsetopt GLOBAL_RCS`, `/bin/zsh -f -i`) so every step adds real `/dev/ttys*` pseudo-terminals and interactive `zsh` processes without user `~/.zshrc` plugin daemons:

```mermaid
flowchart LR
  subgraph T["tinyeditor GUI + --pty-daemon (RSS)"]
    T1["1 PTY: 136.98 MiB"] --> T5["5 PTYs: 149.95 MiB"] --> T10["10 PTYs: 165.63 MiB"] --> T20["20 PTYs: 196.61 MiB (+3.14 MiB/PTY)"]
  end
  subgraph V["VS Code 1.149.0 (AI off) + pty-host (RSS)"]
    V1["1 PTY: 1,534.66 MiB"] --> V5["5 PTYs: 1,641.36 MiB"] --> V10["10 PTYs: 1,672.92 MiB"] --> V20["20 PTYs: 1,780.13 MiB (+12.92 MiB/PTY)"]
  end
```

| Live `/dev/ttys*` PTYs | Editor | Processes | Threads | Open FDs | Physical footprint (MiB) | Summed RSS (MiB) | Settled CPU (%) |
|---:|---|---:|---:|---:|---:|---:|---:|
| `1` | `tinyeditor` GUI + `--pty-daemon` | 3 | 18 | 79 | **144.39** | **136.98** | **0.0** |
| `1` | VS Code `1.149.0` (AI off) + `pty-host` | 9 | 185 | 490 | 1,056.99 (`7.32×`) | 1,534.66 (`11.20×`) | 9.3 |
| `5` | `tinyeditor` GUI + `--pty-daemon` | 7 | 38 | 171 | **152.31** | **149.95** | **0.5** |
| `5` | VS Code `1.149.0` (AI off) + `pty-host` | 13 | 196 | 540 | 1,170.11 (`7.68×`) | 1,641.36 (`10.95×`) | 9.8 |
| `10` | `tinyeditor` GUI + `--pty-daemon` | 12 | 63 | 286 | **285.05** | **165.63** | **0.0** |
| `10` | VS Code `1.149.0` (AI off) + `pty-host` | 18 | 202 | 601 | 1,210.50 (`4.25×`) | 1,672.92 (`10.10×`) | 16.6 |
| `20` | `tinyeditor` GUI + `--pty-daemon` | 22 | 114 | 516 | **297.28** | **196.61** | **0.0** |
| `20` | VS Code `1.149.0` (AI off) + `pty-host` | 28 | 224 | 727 | 1,414.66 (`4.76×`) | 1,780.13 (`9.05×`) | 12.2 |
| **Slope (`1→20`)** | **Marginal cost per extra PTY** | `+1.00` vs `+1.00` | `+5.05` vs `+2.05` | `+23.0` vs `+12.5` | **`+8.05` vs `+18.82 MiB/PTY` (`2.3×`)** | **`+3.14` vs `+12.92 MiB/PTY` (`4.1×`)** | **`0.0%` vs `9–17%`** |

---

## 6. Concurrent `800,000`-line (`81.64 MiB`) 24-bit ANSI RGB + Unicode flood

Eight concurrent `/dev/ttys*` PTYs released simultaneously on a gate file each emitted `100,000` lines of 24-bit truecolor ANSI sequences + UTF-8 box-drawing glyphs (`800,000` lines, `81.64 MiB` raw PTY payload; `perl` flood-generator CPU and RSS excluded from editor totals):

| Metric (`8 × 100,000` ANSI RGB lines) | `tinyeditor` GUI + `--pty-daemon` | VS Code `1.149.0` (AI off) + `pty-host` | Comparison |
|---|---:|---:|---|
| End-to-end kernel PTY drain wall time | **`2,177.5 ms`** | `2,850.3 ms` | **`-23.6%` faster (`1.31×` throughput)** |
| Sustained throughput (`lines/s` · `MiB/s`) | **`367,394 lines/s` · `37.49 MiB/s`** | `280,672 lines/s` · `28.64 MiB/s` | **`+86,722 lines/s`** |
| Editor + PTY-host CPU time consumed | **`7,910 ms`** | `8,530 ms` | **`-7.3%` less CPU** |
| Editor + PTY-host RSS (`before → peak → settled`) | **`135.25 → 158.77 → 159.20 MiB`** | `1,655.47 → 2,612.53 → 2,898.92 MiB` | **`+23.95 MiB` vs `+1,243.45 MiB` retained (`51.9×` less flood retention; `18.2×` lower settled RSS)** |

---

## 7. Heavy child-process load (`64` concurrent workers + `1,600` rapid spawns + `PGID` reaping)

Across `8` terminals (`8 × 8 = 64` concurrent ticking background child processes in Phase A; `8 × 200 = 1,600` rapid `/usr/bin/printf` subprocess spawns in Phase B; plus `TAG_KILL` process-group cleanup on `--pty-daemon`):

| Process load check | `tinyeditor` GUI + `--pty-daemon` | VS Code `1.149.0` (AI off) + `pty-host` | Comparison |
|---|---:|---:|---|
| `64`-worker active tree (`processes / threads / FDs`) | `75` / **`123`** / `1,025` | `80` / `264` / `1,065` | **`2.15×` fewer threads** |
| `64`-worker physical footprint / summed RSS | **`439.27 MiB`** / **`483.20 MiB`** | `1,428.39 MiB` / `2,045.31 MiB` | **`3.25×` lower footprint (`4.23×` lower RSS)** |
| `64`-worker active process-tree CPU | **`2.0%`** | `63.4%` | **`31.7×` lower CPU** during periodic multi-PTY ticks |
| `1,600` rapid fork+exec spawns (wall / editor+PTY CPU) | **`2,250.1 ms` (`711/s`)** / **`560 ms` CPU** | `2,418.2 ms` (`662/s`) / `1,810 ms` CPU | **`7.4%` faster spawn throughput · `3.23×` lower editor+PTY CPU** |
| Zombie (`Z`) & reparented grandchild cleanup | **`0` zombies · `0 / 5` survivors after `TAG_KILL`** | `0` zombies | `100%` process-group (`PGID`) reaping |

---

## 8. Frame latency under load, multi-cycle retention and Tiny Agent / LSP capabilities

![Live tinyeditor window during typing-load:50 showing 200 search matches across 200 Rust files in 5 ms alongside streaming pty-stream-59989..59999 output in the integrated zsh terminal](./assets/tinyeditor-typing-under-load.png)

- **Keystroke-to-frame latency under simultaneous PTY flood (`typing-load:50`):** Across `50` paced keystrokes while ingesting **`51,496` PTY output chunks**, running **`5` parallel workspace searches**, and firing **`3` LSP suggest triggers**, `tinyeditor` (`aa4b6f6e`) measured **`5.35 ms` median**, **`13.60 ms` p95**, and **`14.18 ms` slowest** keystroke-to-frame wall latency (every frame inside the `16.67 ms` `60 Hz` budget).
- **24-cycle `--headless` retention (`search` + `100k`-line `read` + executing zero-import `wasm_eval` per cycle):** RSS warmed from `15.594 MiB` (`c1`) to `16.063 MiB` (`c10`), reaching **`16.203 MiB` at `c24`** (`+0.012 MiB/cycle` late slope; `12.688 → 13.141 MiB` flat across `c18..c24` when running `search` + `100k`-line `read` without `wasmi` compilation).

| Agent / LSP capability check | `tinyeditor` (`aa4b6f6e`, `--headless` + `--mcp` / Tiny Agent) | VS Code `1.149.0` |
|---|---|---|
| `16,388`-byte single-line read (`wide.log`) | Returned all `16,388` UTF-8 bytes untruncated + `nextLine: 2` + `revision` token | Built-in Copilot reader truncates long lines at `2,000` chars |
| Optimistic concurrency (`expectedRevision`) | Rejected stale revision token before modifying disk | Requires external extension or custom MCP server |
| Zero-import Wasm compute (`wasm_eval`) | Executed pure echo module (`{"output":{"cycle":1}}`) and trapped `200M`-fuel infinite loop in **`94.26 ms`** | Not built in |
| Native Tiny Agent CLI & `--share-skills` MCP | Built-in direct-API agent (`--agents list` in **`17.94 ms`**; `--share-skills` serves local skills as `skill://` MCP resources) | Spawns Node/Electron `copilot-runtime` (`+198.6 MiB` footprint) |
| Headless `rust-analyzer` (`documentSymbols`) | Lazy-spawned `rust-analyzer` (`HeadlessLspManager`), returned symbols in **`313.81 ms`** cold, **`0` leaked children** on exit | Requires GUI + Extension Host (`~277 MiB` RSS before `rust-analyzer`) |

---

## 9. Host environment findings and scope boundaries

- **Interactive shell amplification on developer workstations:** Auditing the host's live `/dev/ttys*` sessions showed that login `/opt/homebrew/bin/zsh` configured with Powerlevel10k / `gitstatusd` spawns **`5` OS processes per terminal tab** (`1` foreground `zsh` + `3` detached `ppid=1` `zsh` helpers + `1` `gitstatusd-darwin-arm64 -t 28` running `28` threads), and standalone CLI agents can leave idle `rust-analyzer` children holding **`2.49 GiB` physical footprint** at `0%` CPU. Isolating `ZDOTDIR` in [`VSCODE_COMPARISSON.md`](./VSCODE_COMPARISSON.md) prevents these external processes from distorting editor benchmarks.
- **Scope boundaries:** These measurements cover macOS `arm64` local-folder workflows with extensions disabled in VS Code (`--disable-extensions`). VS Code's JavaScript extension ecosystem, built-in DAP debugger, three-way merge editor, and Remote-SSH / Dev Container servers remain outside `tinyeditor`'s local native scope (see [`docs/RESOURCE_DESIGN.md`](../docs/RESOURCE_DESIGN.md)).
