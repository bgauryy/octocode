# `tinyeditor` vs Visual Studio Code 1.149.0 — Benchmark results (2026-12-08)

Measured on Tuesday, December 8, 2026 on macOS arm64 (`Darwin 25.6.0`, 14 CPUs, `16 KiB` page size, `normal` memory pressure, `0` swap-ins / `0` swap-outs) following the methodology in [`VSCODE_COMPARISSON.md`](./VSCODE_COMPARISSON.md).

## Executive summary

| Benchmark category | `tinyeditor` (`33afd2e2`, arm64) | VS Code `1.149.0` (`fd90a6de`, arm64) | Measured advantage |
|---|---:|---:|---|
| **Release package size on disk** | **`9.66 MiB`** (`10,132,336 B`, `1` binary) | `1,580.85 MiB` (`1.54 GiB` `.app` bundle) | **`163.6×` smaller on disk** |
| **Headless MCP server (`--headless`)** | **`2.67 MiB`** footprint (`11.61 MiB` RSS, `2` threads, `8` FDs) | Not supported without full GUI / tunnel host | **`320 KiB` dirty `malloc` heap** |
| **Settled GUI + 1 PTY workspace** | **`158.09 MiB`** footprint (`155.22 MiB` RSS, `48` threads) | `783.09 MiB` AI-off / `1,225.28 MiB` default AI (`1,420–1,981 MiB` RSS) | **`4.95×` (AI off) to `7.75×` (default) lower physical RAM** |
| **Runtime heap (`vmmap --summary`)** | **`18.4 MiB`** live Rust `malloc` (`0` V8 / `0` PartitionAlloc) | `194.6 MiB` V8 + `173.5 MiB` PartitionAlloc in `Renderer` alone | **`20.0×` smaller application heap** |
| **Cold CLI dispatch (`5` alternating rounds)** | **`21.61 ms`** wall · **`5 ms`** CPU | `109.41 ms` wall · `83 ms` CPU | **`5.06×` faster wall · `16.6×` lower CPU** |
| **`100,000`-file search (`50k` tracked + `50k` `venv/`)** | **`50/50`** hits in **`1,183.36 ms`** (live `--mcp` RPC) | `50/50` hits in `1,081.37 ms` (standalone `rg` binary) | **Exact hit parity (`within-spread` wall time)** |
| **`2,000`-file rewrite storm (`8.2 s` window)** | **`40 ms`** tree CPU (`-1.36 MiB` RSS delta) | `240 ms` tree CPU (`+15.74 MiB` RSS delta, AI off) | **`6.0×` lower file-watcher/Git CPU** |
| **Tail-line edit scaling (`1k → 100k` lines)** | `40.90 → 65.49 ms` (`exponent = 0.10`, `nearestPower = 0`) | — | **Near-constant `O(1)` (`PieceBuffer` + `SparseCheckpoints`)** |
| **`1 → 20` live interactive `/bin/zsh` PTYs** | **`149.38 → 172.59 MiB`** (`+1.22 MiB/PTY`, `0.0%` CPU) | `1,125.99 → 1,439.95 MiB` (`+16.52 MiB/PTY`, `13.6%` CPU) | **`8.34×` lower footprint at 20 PTYs (`13.5×` flatter slope)** |
| **`8 × 100k`-line (`81.63 MiB`) ANSI RGB flood** | **`2,307.5 ms`** (`346,696` lines/s, **`+22.07 MiB`** retained RSS) | `3,310.1 ms` (`241,685` lines/s, `+942.75 MiB` retained RSS) | **`1.43×` faster drain · `42.7×` less flood RAM retained** |
| **`64` concurrent ticking child workers (`8` PTYs)** | **`449.25 MiB`** footprint · `123` threads · **`4.3%` CPU** | `1,499.00 MiB` footprint · `268` threads · `73.1%` CPU | **`3.34×` lower footprint · `17.0×` lower CPU** |
| **`1,600` rapid subprocess spawns (`8 × 200`)** | `2,501.4 ms` (`640/s`) · **`550 ms` editor+PTY CPU** · `0` zombies | `2,376.8 ms` (`673/s`) · `1,420 ms` editor+PTY CPU · `0` zombies | **`2.58×` lower editor+PTY CPU · `0/5` grandchild leaks** |
| **Typing latency under `54,382`-chunk PTY flood** | **`5.71 ms` median · `13.45 ms` p95 · `15.08 ms` max** | — | **100% of frames within `16.67 ms` (`60 Hz`) budget** |
| **`24`-cycle `--headless` retention** | `16.27 MiB` (`c1`) → **`17.66 MiB` flat across `c15..c24`** | — | **`+0.002 MiB/cycle` late slope (`1` page over 15 cycles)** |

![Live tinyeditor release window open on the benchmark Git repository showing Source Control changes, syntax-highlighted src/main.rs with inline Git blame, integrated zsh PTY, and language-server prompt](./assets/tinyeditor-bench-ws.png)

---

## 1. Tested artifacts and host baseline

- **Host baseline (`host-usage.mjs` preflight):** Apple Silicon macOS `Darwin 25.6.0` (`arm64`, `14` logical CPUs), memory pressure `normal` (`80%` available), `0` swap-ins / `0` swap-outs (`activePaging: false`). Pre-existing user session `Visual Studio Code` (`PID 82255`) was left untouched and verified alive after every round.
- **`tinyeditor` release binary:** `target/release/tinyeditor`, **`10,132,336` bytes (`9.66 MiB`)**, SHA-256 `33afd2e26339ef6b7bc223dda1c49b29f3316467b6729a723ea42e607f45874c`. Links only `14` macOS system frameworks/libraries (`otool -L`), `0` third-party `.dylib`s, and `0` external helper binaries. Passed [`scripts/budget.sh`](../scripts/budget.sh): `198 ms` first frame (`<= 200 ms`), `0 ms` idle CPU over `6 s` (`<= 50 ms`), `125,680 KiB` editor+shell RSS (`<= 153,600 KiB`), `0` leaked child processes.
- **Visual Studio Code release bundle:** `/Applications/Visual Studio Code.app`, version **`1.149.0`**, commit `fd90a6deb021003d28f232fd2199a70348aa3d28` (`arm64`), **`1,618,792 KiB` (`1,580.85 MiB` / `1.54 GiB`)** on disk, bundling `4` Electron helper `.app` bundles (`Code Helper`, `Renderer`, `Plugin`, `GPU`) and `7` unpacked `rg` binaries.

---

## 2. Settled workspace memory, threads and file descriptors

Both editors opened an identical Git repository (`500` Rust/TypeScript source files, `2,000` gitignored files in `venv/` and `node_modules/`, a `100,000`-line `4.4 MiB` `src/big.rs`, a `16,388`-byte single-line `wide.log`, and `2` dirty tracked files) using fresh isolated profiles (`--disable-extensions`).

| Configuration | Round | Processes | Threads | Open FDs | Physical footprint (MiB) | Summed tree RSS (MiB) | Idle CPU (%) | Startup milestone |
|---|---:|---:|---:|---:|---:|---:|---:|---|
| `tinyeditor --headless` | 1 | 1 | 2 | 8 | 2.61 | 11.55 | 0.0 | `< 15 ms` socket ready |
| `tinyeditor --headless` | 2 | 1 | 2 | 8 | **2.67** | **11.61** | 0.0 | `< 15 ms` socket ready |
| `tinyeditor --headless` | 3 | 1 | 2 | 8 | 2.70 | 11.64 | 0.0 | `< 15 ms` socket ready |
| `tinyeditor` GUI + PTY shell | 1 | 7 | 48 | 205 | 157.42 | 150.05 | 1.5 | `177 ms` first frame |
| `tinyeditor` GUI + PTY shell | 2 | 7 | 48 | 206 | 159.72 | 156.63 | 0.2 | `232 ms` first frame |
| `tinyeditor` GUI + PTY shell | 3 | 7 | 48 | 205 | **158.09** | **155.22** | 0.2 | `235 ms` first frame |
| VS Code `1.149.0` (`chat.disableAIFeatures: true`) | 1 | 7 | 158 | 427 | **783.09** | **1,420.08** | 0.2 | `14 s` settle window |
| VS Code `1.149.0` (`chat.disableAIFeatures: true`) | 2 | 7 | 153 | 427 | 780.13 | 1,390.75 | 0.0 | `14 s` settle window |
| VS Code `1.149.0` (`chat.disableAIFeatures: true`) | 3 | 7 | 153 | 425 | 821.05 | 1,459.20 | 0.0 | `14 s` settle window |
| VS Code `1.149.0` (default AI, `--disable-extensions`) | 1 | 10 | 222 | 565 | 1,214.34 | 1,976.17 | 1.5 | spawns `copilot-runtime` |
| VS Code `1.149.0` (default AI, `--disable-extensions`) | 2 | 10 | 220 | 568 | 1,236.22 | 1,984.95 | 1.5 | spawns `copilot-runtime` |

---

## 3. Kernel VM region and idle stack attribution (`vmmap` + `sample`)

`/usr/bin/vmmap --summary` and `2 s` native stack captures (`1 ms` interval) were recorded on live Round 1 processes to separate Metal framebuffer backing from runtime and heap allocations:

| Kernel VM region (`vmmap --summary`) | `tinyeditor --headless` | `tinyeditor` GUI | VS Code `Renderer` (1 process alone) | Architectural cause |
|---|---:|---:|---:|---|
| `DefaultMallocZone` (live allocated / dirty) | `—` / `320 KiB` | **`18.4 MiB` / `22.2 MiB`** | `238 KiB` / `704 KiB` | Entire Rust editor, Git, search, ACP/MCP & UI state fits in `18.4 MiB` |
| `Memory Tag 255` (V8 JS heap & JIT cage) | `0` | `0` | `194.6 MiB` dirty (`1.4 TiB` virtual) | V8 isolate pointer cage & JIT code per Electron renderer / extension host |
| `Memory Tag 253` (Chromium PartitionAlloc) | `0` | `0` | `173.5 MiB` dirty (`48.0 GiB` virtual) | Blink DOM, CSS layout & Chromium allocator partitions |
| `IOSurface` + `IOAccelerator` (Metal GPU) | `0` | `89.9 MiB` dirty | Held in `Code Helper (GPU)` | Retina window backing surfaces; completely absent in `--headless` |
| `Stack` (resident / virtual) | `96 KiB` / `10.0 MiB` | `384 KiB` / `20.2 MiB` | `768 KiB` / `160.8 MiB` | `2` threads in `--headless`, `10` in GUI binary vs `21` in `Renderer` alone |
| Total non-coalesced VM regions | — | `6,317` | `10,649` (`Renderer` only) | Smaller kernel page-table footprint (`705 KiB` vs `1,426 KiB` in `Renderer`) |

Idle native stack sampling (`1,771 / 1,771` samples) confirmed `tinyeditor` parks `100%` of threads in kernel wait traps (`mach_msg2_trap`, `__workq_kernreturn`, `semaphore_wait_trap`) with `0` polling timers when unfocused.

---

## 4. Alternating workload benchmarks (`compare-runs.mjs`)

1. **Cold CLI dispatch (`code --version` vs `tinyeditor --keys`, `5` alternating rounds after warmup):**
   - **VS Code:** wall `[163.27, 117.66, 102.59, 109.41, 105.64]` ms → median **`109.41 ms`** (spread `60.68 ms`); CPU `[100, 90, 79, 82, 83]` ms → median **`83 ms`**.
   - **`tinyeditor`:** wall `[19.52, 21.39, 21.61, 30.98, 34.26]` ms → median **`21.61 ms`** (spread `14.74 ms`); CPU `[5, 5, 5, 5, 6]` ms → median **`5 ms`**.
   - **Result:** **`-80.25%` wall time (`5.06×` faster)** and **`-93.98%` CPU (`16.6×` lower)**, both exceeding spread.

2. **`100,000`-file workspace search (`50,000` tracked + `50,000` gitignored `venv/`, `5` alternating rounds):**
   - **Accuracy:** Both VS Code's standalone `@vscode/ripgrep` binary (`darwin-arm64/rg`) and live `tinyeditor --mcp` `search` returned **`50 / 50`** expected matches on every round while skipping all `50,000` ignored `venv/` files.
   - **Wall latency:** standalone `rg` median **`1,081.37 ms`** (`[1081.37, 1090.50, 997.42, 868.66, 1149.07]`) vs live `tinyeditor --mcp` JSON-RPC + socket round-trip median **`1,183.36 ms`** (`[1245.37, 1149.56, 928.41, 1183.36, 1297.88]`) — statistically indistinguishable (`within-spread`, `+9.43%` < spread).

3. **File-size tail-edit scaling (`1,000` to `100,000` lines, `5` repetitions per size through MCP `edit` at `line = N - 10`):**
   - Medians: `1,000` lines **`40.90 ms`**, `10,000` lines **`67.05 ms`**, `50,000` lines **`67.24 ms`**, `100,000` lines (`4.4 MiB`) **`65.49 ms`**.
   - Log-log fit: **`exponent = 0.10`**, **`nearestPower = 0`** (near-constant `O(1)` across a `100×` file-size range; in-process `SparseCheckpoints::state_at_line(90_000)` is `0.010 ms` median).

4. **`2,000`-file filesystem rewrite burst (`400` tracked + `1,600` gitignored rewritten while open, `8.2 s` window):**
   - **`tinyeditor` GUI:** **`40 ms`** process-tree CPU delta (`158.47 → 157.11 MiB` RSS).
   - **VS Code `1.149.0` (AI off):** **`240 ms`** process-tree CPU delta (`1,413.34 → 1,429.08 MiB` RSS) — **`6.0×` higher CPU**.

---

## 5. Multi-terminal PTY scaling (`1`, `5`, `10`, `20` live `/dev/ttys*` `/bin/zsh` PTYs)

Measured with an isolated `ZDOTDIR` (`unsetopt GLOBAL_RCS`, `/bin/zsh -f -i`) so every step adds real `/dev/ttys*` pseudo-terminals and interactive `zsh` processes without user `~/.zshrc` plugin daemons:

```mermaid
flowchart LR
  subgraph T["tinyeditor GUI + --pty-daemon"]
    T1["1 PTY: 149.38 MiB"] --> T5["5 PTYs: 136.33 MiB"] --> T10["10 PTYs: 146.22 MiB"] --> T20["20 PTYs: 172.59 MiB (+1.22 MiB/PTY)"]
  end
  subgraph V["VS Code 1.149.0 (AI off) + pty-host"]
    V1["1 PTY: 1,125.99 MiB"] --> V5["5 PTYs: 1,113.20 MiB"] --> V10["10 PTYs: 1,197.44 MiB"] --> V20["20 PTYs: 1,439.95 MiB (+16.52 MiB/PTY)"]
  end
```

| Live `/dev/ttys*` PTYs | Editor | Processes | Threads | Open FDs | Physical footprint (MiB) | Summed RSS (MiB) | Settled CPU (%) |
|---:|---|---:|---:|---:|---:|---:|---:|
| `1` | `tinyeditor` GUI + `--pty-daemon` | 3 | 17 | 79 | **149.38** | **135.73** | **0.0** |
| `1` | VS Code `1.149.0` (AI off) + `pty-host` | 9 | 183 | 495 | 1,125.99 (`7.54×`) | 1,546.94 (`11.40×`) | 17.6 |
| `5` | `tinyeditor` GUI + `--pty-daemon` | 7 | 38 | 171 | **136.33** | **149.30** | **0.0** |
| `5` | VS Code `1.149.0` (AI off) + `pty-host` | 13 | 194 | 540 | 1,113.20 (`8.17×`) | 1,601.47 (`10.73×`) | 11.1 |
| `10` | `tinyeditor` GUI + `--pty-daemon` | 12 | 62 | 286 | **146.22** | **161.03** | **0.0** |
| `10` | VS Code `1.149.0` (AI off) + `pty-host` | 18 | 201 | 603 | 1,197.44 (`8.19×`) | 1,652.56 (`10.26×`) | 12.2 |
| `20` | `tinyeditor` GUI + `--pty-daemon` | 22 | 113 | 516 | **172.59** | **196.45** | **0.0** |
| `20` | VS Code `1.149.0` (AI off) + `pty-host` | 29 | 222 | 725 | 1,439.95 (`8.34×`) | 1,800.38 (`9.16×`) | 13.6 |
| **Slope (`1→20`)** | **Marginal cost per extra PTY** | `+1.00` vs `+1.05` | `+5.05` vs `+2.05` | `+23.0` vs `+12.1` | **`+1.22` vs `+16.52 MiB/PTY` (`13.5×`)** | **`+3.20` vs `+13.34 MiB/PTY` (`4.2×`)** | **`0.0%` vs `11–18%`** |

---

## 6. Concurrent `800,000`-line (`81.63 MiB`) 24-bit ANSI RGB + Unicode flood

Eight concurrent `/dev/ttys*` PTYs released simultaneously on a gate file each emitted `100,000` lines of 24-bit truecolor ANSI sequences + UTF-8 box-drawing glyphs (`800,000` lines, `81.63 MiB` raw PTY payload; `perl` flood-generator CPU and RSS excluded from editor totals):

| Metric (`8 × 100,000` ANSI RGB lines) | `tinyeditor` GUI + `--pty-daemon` | VS Code `1.149.0` (AI off) + `pty-host` | Comparison |
|---|---:|---:|---|
| End-to-end kernel PTY drain wall time | **`2,307.5 ms`** | `3,310.1 ms` | **`-30.3%` faster (`1.43×` throughput)** |
| Sustained throughput (`lines/s` · `MiB/s`) | **`346,696 lines/s` · `35.38 MiB/s`** | `241,685 lines/s` · `24.66 MiB/s` | **`+105,011 lines/s`** |
| Editor + PTY-host CPU time consumed | **`7,300 ms`** | `9,420 ms` | **`-22.5%` less CPU** |
| Editor + PTY-host RSS (`before → peak → settled`) | **`134.34 → 156.08 → 156.41 MiB`** | `1,653.08 → 2,549.78 → 2,595.83 MiB` | **`+22.07 MiB` vs `+942.75 MiB` retained (`42.7×` less flood retention; `16.6×` lower settled RSS)** |

---

## 7. Heavy child-process load (`64` concurrent workers + `1,600` rapid spawns + `PGID` reaping)

Across `8` terminals (`8 × 8 = 64` concurrent ticking background child processes in Phase A; `8 × 200 = 1,600` rapid `/usr/bin/printf` subprocess spawns in Phase B; plus `TAG_KILL` process-group cleanup on `--pty-daemon`):

| Process load check | `tinyeditor` GUI + `--pty-daemon` | VS Code `1.149.0` (AI off) + `pty-host` | Comparison |
|---|---:|---:|---|
| `64`-worker active tree (`processes / threads / FDs`) | `75` / **`123`** / `1,007` | `80` / `268` / `1,067` | **`2.18×` fewer threads** |
| `64`-worker physical footprint / summed RSS | **`449.25 MiB`** / **`484.55 MiB`** | `1,499.00 MiB` / `2,071.22 MiB` | **`3.34×` lower footprint (`4.27×` lower RSS)** |
| `64`-worker active process-tree CPU | **`4.3%`** | `73.1%` | **`17.0×` lower CPU** during periodic multi-PTY ticks |
| `1,600` rapid fork+exec spawns (wall / editor+PTY CPU) | `2,501.4 ms` (`640/s`) / **`550 ms` CPU** | `2,376.8 ms` (`673/s`) / `1,420 ms` CPU | Kernel fork/exec within `5%`; **`2.58×` lower editor+PTY CPU** |
| Zombie (`Z`) & reparented grandchild cleanup | **`0` zombies · `0 / 5` survivors after `TAG_KILL`** | `0` zombies | `100%` process-group (`PGID`) reaping |

---

## 8. Frame latency under load, multi-cycle retention and agent/LSP capabilities

![Live tinyeditor window during typing-load:50 showing 200 search matches across 200 Rust files in 5 ms alongside streaming pty-stream-59989..59999 output in the integrated zsh terminal](./assets/tinyeditor-typing-under-load.png)

- **Keystroke-to-frame latency under simultaneous PTY flood (`typing-load:50`):** Across `50` paced keystrokes while ingesting **`54,382` PTY output chunks**, running **`5` parallel `200`-file workspace searches (`5 ms`)**, and firing **`3` LSP suggest triggers**, `tinyeditor` measured **`5.71 ms` median**, **`13.45 ms` p95**, and **`15.08 ms` slowest** keystroke-to-frame wall latency (every frame inside the `16.67 ms` `60 Hz` budget).
- **6-cycle GUI open/edit/terminal/close audit (`resource-cycles:6`):** Settled RSS stayed bounded at `138,000 → 138,176 → 140,192 → 140,304 → 140,336 → 143,040 KiB` with `0` leaked open tabs, `0` retained closed histories, and `0` live search workers.
- **24-cycle `--headless` retention (`search` + `100k`-line `read` + `wasm_eval` per cycle):** RSS warmed from `16.266 MiB` (`c1`) to `17.641 MiB` (`c10`), then held flat at **`17.656 MiB` across `c15..c24`** (`+0.002 MiB/cycle` late slope — a single `16 KiB` arm64 page across the final `15` cycles).

| Agent / LSP capability check | `tinyeditor` (`--headless` + `--mcp`) | VS Code `1.149.0` |
|---|---|---|
| `16,388`-byte single-line read (`wide.log`) | Returned all `16,388` UTF-8 bytes untruncated + `nextLine: 2` + `revision` token | Built-in Copilot reader truncates long lines at `2,000` chars |
| Optimistic concurrency (`expectedRevision`) | Rejected stale revision token before modifying disk | Requires external extension or custom MCP server |
| Zero-import Wasm compute (`wasm_eval`) | Trapped infinite-loop Wasm module at `200,000,000` fuel in **`82.74 ms`**; daemon responsive | Not built in |
| Headless `rust-analyzer` (`documentSymbols` + `hover`) | Lazy-spawned `rust-analyzer` (`HeadlessLspManager`), answered in **`74 ms`** (`59.80 MiB` combined RSS), **`0` leaked children** on exit | Requires GUI + Extension Host (`~277 MiB` RSS before `rust-analyzer`) |

---

## 9. Host environment findings and scope boundaries

- **Interactive shell amplification on developer workstations:** Auditing the host's live `/dev/ttys*` sessions showed that login `/opt/homebrew/bin/zsh` configured with Powerlevel10k / `gitstatusd` spawns **`5` OS processes per terminal tab** (`1` foreground `zsh` + `3` detached `ppid=1` `zsh` helpers + `1` `gitstatusd-darwin-arm64 -t 28` running `28` threads), and standalone CLI agents can leave idle `rust-analyzer` children holding **`2.49 GiB` physical footprint** at `0%` CPU. Isolating `ZDOTDIR` in [`VSCODE_COMPARISSON.md`](./VSCODE_COMPARISSON.md) prevents these external processes from distorting editor benchmarks.
- **Scope boundaries:** These measurements cover macOS `arm64` local-folder workflows with extensions disabled in VS Code (`--disable-extensions`). VS Code's JavaScript extension ecosystem, built-in DAP debugger, three-way merge editor, and Remote-SSH / Dev Container servers remain outside `tinyeditor`'s local native scope (see [`docs/RESOURCE_DESIGN.md`](../docs/RESOURCE_DESIGN.md)).
