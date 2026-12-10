# `tinyeditor` benchmarks — vs Zed & Visual Studio Code

Desktop and headless performance comparison across **`tinyeditor 0.1.0`** (`9.67 MiB` single binary / `10.07 MiB` `.app`), **Zed `1.32.0`** (`181.82 MiB` `.app`), and **Visual Studio Code `1.149.0`** (`1,580.85 MiB` `.app`) on **Apple M4 Pro** (`14` cores, `48 GiB` RAM, macOS `25.6.0`, `normal` memory pressure, `0` swap).

---

## Benchmark dashboard widget

| KPI | **`18.1× / 157×`** | **`3.6× / 36×`** | **`8.7×–9.9×`** | **`5.6× / 13.2×`** | **`0.68–0.93 ms`** | **`4.7–5.1 ms`** |
|---|---|---|---|---|---|---|
| **Metric** | Smaller `.app` bundle | Smaller live app heap | Lower desktop RAM | Faster CLI / less CPU | Whole scroll frame | Keystroke under flood |
| **Measured** | `10.1` vs `181.8` / `1,581 MiB` | `15.1` vs `55.1` / `545 MiB` | `141.6` vs `1,239–1,403 MiB` | `15.4 ms` vs `86.5 ms` | **`> 9×`** inside `120 Hz` | **`3.3×`** inside `60 Hz` |

### 1. Memory, heap & disk footprint (`log₁₀` scale — shorter is better)

```text
Scale (log10 MiB):                      1M        10M       100M      1G    3.2G
                                        ├─────────┼─────────┼─────────┼─────┤
Headless MCP server (--headless)
  tinyeditor 0.1.0                      ████░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░    2.66 MiB (241 KiB heap · 0% CPU)

Unpacked .app bundle on disk
  tinyeditor 0.1.0                      ██████████░░░░░░░░░░░░░░░░░░░░░░░░░░░   10.07 MiB (9.67 MiB bin · 6.18 MiB DMG)
  Zed 1.32.0                            ███████████████████████░░░░░░░░░░░░░░  181.82 MiB (18.1× larger · 86.75 MiB DMG)
  VS Code 1.149.0                       ████████████████████████████████░░░░░ 1580.85 MiB (157× larger · 3,412 files)

Application heap in use (vmmap, excluding ~80 MiB macOS Retina window IOSurface)
  tinyeditor (+1 live zsh)              ████████████░░░░░░░░░░░░░░░░░░░░░░░░░   15.10 MiB live Rust malloc (22.0M dirty)
  Zed 1.32.0 (0 shells)                 █████████████████░░░░░░░░░░░░░░░░░░░░   55.10 MiB live Rust malloc (3.6× higher)
  VS Code 1.149.0 (1 Renderer)          ███████████████████████████░░░░░░░░░░  545.00 MiB dirty V8 + PartitionAlloc (36×)

Settled desktop physical footprint (kernel phys_footprint across full process tree)
  tinyeditor (+1 live zsh)              █████████████████████░░░░░░░░░░░░░░░░  141.61 MiB (126.83M RSS · 3 procs · 17 thr)
  tinyeditor (+10 live zsh)             ██████████████████████░░░░░░░░░░░░░░░  170.14 MiB (+3.17 MiB/PTY · 0.20% CPU)
  Zed 1.32.0 (0 shells)                 ██████████████████████░░░░░░░░░░░░░░░  176.70 MiB (215.66M RSS · 2 procs · 30 thr)
  VS Code 1.149.0 (AI off, +1 zsh)      ███████████████████████████████░░░░░░ 1238.76 MiB (1,744M RSS · 9 procs · 184 thr)
  VS Code 1.149.0 (default, +1 zsh)     ████████████████████████████████░░░░░ 1403.43 MiB (2,214M RSS · 12 procs · 247 thr)

Settled RAM after 800,000-line 24-bit ANSI color flood (8 PTYs × 100k lines)
  tinyeditor                            ███████████████████████░░░░░░░░░░░░░░  184.00 MiB (+50 MiB retained)
  VS Code                               ███████████████████████████████████░░ 2885.00 MiB (+1,300 MiB retained · 26× more)
```

### 2. Startup, CPU efficiency & frame latency (linear `%` of VS Code / `60 Hz` budget — shorter is better)

```text
Scale (% of VS Code / 16.67 ms 60 Hz):  0%       25%       50%       75%     100%
                                        ├─────────┼─────────┼─────────┼─────────┤
Cold CLI (--version, 5 rounds)    tiny  ██████░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░  15.42 ms ·  5 ms CPU (main 9.67 MiB bin)
                                  Zed   ██████░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░  15.97 ms ·  4 ms CPU (2.66 MiB cli stub)
                                  VSC   █████████████████████████████████████  86.52 ms · 66 ms CPU (5.6× slower)

10-terminal idle CPU              tiny  ▏░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░   0.20% CPU ·  80 threads · 279 FDs
                                  VSC   █████████████████████████████████████  19.78% CPU · 201 threads · 602 FDs (99×)

64 active child workers (8 PTYs)  tiny  █░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░   2.00% CPU · 123 threads
                                  VSC   █████████████████████████████████████  63.40% CPU · 264 threads (31.7×)

2,000-file rewrite watcher CPU    tiny  ████████░░░░░░░░░░░░░░░░░░░░░░░░░░░░░  50.00 ms CPU (+0.7 MiB RSS)
                                  VSC   █████████████████████████████████████ 230.00 ms CPU (+25.8 MiB RSS · 4.6×)

Scroll 4,000-line Rust (40 ticks) tiny  ██░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░   0.89 ms avg · 1.50 ms p95 (9.4× < 120 Hz)
Keystroke under PTY flood (50×)   tiny  ███████████░░░░░░░░░░░░░░░░░░░░░░░░░░   4.71–5.14 ms median · 12.68 ms p95
```

---

## Full measured matrix

| Dimension | `tinyeditor 0.1.0` | `Zed 1.32.0` (`aarch64`) | `VS Code 1.149.0` (`arm64`) | Result |
|---|---:|---:|---:|---|
| **Editor binary** | **`9.67 MiB`** (`10,135,184 B`) | `174.03 MiB` (`zed`) + `2.66M` (`cli`) + `3.41M` (`git`) | `388.81 MiB` (`Electron Framework`) + `5` bins | **`18.0×` smaller than `zed`** |
| **Unpacked `.app` (`du`)** | **`10.07 MiB`** (`9` files) | `181.82 MiB` (`8` files) | `1,580.85 MiB` (`3,412` files) | **`18.1×` vs Zed · `157×` vs VSC** |
| **macOS `.dmg` archive** | **`6.18 MiB`** (`6,477,271 B`) | `86.75 MiB` (`90,961,234 B`) | ~`135+ MiB` | **`14.0×` smaller than Zed** |
| **Helper `.app`s / large dylibs** | **`0` / `0`** | `0` / `0` | `4` helpers / `74` libs (`> 100 KiB`) | Pure macOS system frameworks |
| **Headless MCP server (`--headless`)** | **`2.66 MiB`** (`1` proc, `2` thr, `8` FDs) | Not implemented | Requires GUI / tunnel host | **`241 KiB` live heap · `0%` CPU** |
| **Desktop + workspace (`phys_footprint`)** | **`141.61 MiB`** (`+1` `zsh`) | `176.70 MiB` (`0` shells) | `1,238.76 MiB` (AI off) · `1,403.43 MiB` (default) | **`8.7×–9.9×` lower than VSC** |
| **Desktop + workspace (summed `RSS`)** | **`126.83 MiB`** (`+1` `zsh`) | `215.66 MiB` (`0` shells) | `1,744.36 MiB` (AI off) · `2,213.84 MiB` (default) | **`1.70×` vs Zed · `13.8×–17.5×` vs VSC** |
| **Live app heap (`vmmap`)** | **`15.1 MiB`** (`22.0 MiB` dirty, `36.7k` allocs) | `55.1 MiB` (`74.1 MiB` dirty, `166.7k` allocs) | `545.0 MiB` dirty in `1` Renderer (`300.7M` V8 + `244.3M` PA) | **`3.6×` vs Zed · `36×` vs VSC** |
| **Desktop procs / threads / open FDs** | **`3` / `17` / `77`** (`+1` `zsh`) | `2` / `30` / `141` (`0` shells) | `9–12` / `184–247` / `496–634` (`+1` `zsh`) | **`1.8×` fewer threads vs Zed · `10.8×` vs VSC** |
| **Desktop idle CPU (`6 s` settled)** | **`0.17%`** (`10 ms` / `6 s`) | `0.33%` (`20 ms` / `6 s`) | `7.66%` (`460 ms`) · `8.32%` (`500 ms`) | **`45×–49×` less idle CPU vs VSC** |
| **`10` live interactive `zsh` PTYs** | **`170.14 MiB`** (`0.20%` CPU, `80` thr, `279` FDs) | — | `1,131.33 MiB` (`19.78%` CPU, `201` thr, `602` FDs) | **`+3.17 MiB`/PTY · `99×` less CPU** |
| **`20` live interactive `zsh` PTYs** | **`103–195 MiB`** (`0%` idle CPU) | — | `1,192 MiB` (`10.2%` idle CPU) | **`up to 11.6×` less RAM** |
| **Cold CLI (`--version`, `5` rounds)** | **`15.42 ms`** (`5 ms` CPU, main bin) | `15.97 ms` (`4 ms` CPU, `2.7M` `cli` stub) | `86.52–96.16 ms` (`66 ms` CPU) | **`5.6×` faster · `13.2×` less CPU vs VSC** |
| **Cold CLI (`--keys` vs `cli --help`)** | **`18.34 ms`** (`5 ms` CPU) | `20.22 ms` (`4 ms` CPU) | — | Single binary matches dedicated stub |
| **First rendered desktop frame** | **`105–148 ms`** (`3` launches) | — | Multi-second workbench boot | Instant cold window |
| **Scroll `40` wheel notches (`800`–`4k` lines)** | **`0.68–0.93 ms` avg** (`1.00–1.56 ms` p95) | — | — | **`5.3×–8.3×` faster than `120 Hz` (`8.33 ms`)** |
| **Scroll `1,500`-file tree / Split diff / `3k` PTY** | **`0.60–0.85 ms` avg** (`1.09–1.55 ms` p95) | — | — | **`5.4×–7.6×` faster than `120 Hz` (`8.33 ms`)** |
| **Type `50` keys under PTY flood + search** | **`4.71–5.14 ms` median** (`12.28–12.96 ms` p95) | — | — | **100% inside `60 Hz` (`16.7 ms`)** |
| **`100,000`-file workspace search (`50k` + `50k` ignored)** | **`50/50` hits** (in-process `ripgrep`) | `50/50` hits | `50/50` hits (external `rg` binary) | Exact `.gitignore` parity |

Zed's RSS is 215.7 MiB and tinyeditor's is 126.8 MiB. Zed maps its 174 MiB binary and holds 55.1 MiB of heap before any shell. tinyeditor's binary is 9.67 MiB and its heap is 15.1 MiB with a shell. Both pay about 80 MiB for the macOS window surface, which the heap column leaves out.

Apple M4 Pro, 14 cores, 48 GiB, macOS 25.6, no swap. Same 1,500-file repository and a clean shell. Isolated profiles. Zed's app was copied out of the disk image onto the local volume. VS Code was measured with AI features off and with the default install.

## Reproduce locally

- **Step-by-step runbook & fairness rules:** [`VSCODE_COMPARISSON.md`](./VSCODE_COMPARISSON.md)
- **Automated release budget gate (`<= 10.75 MiB`, `<= 200 ms` 1st frame, `<= 50 ms` idle CPU, `<= 150 MiB` RSS, `0` leaks):** [`../scripts/budget.sh`](../scripts/budget.sh)
- **Automated frame & typing-under-load profiler:** [`../scripts/frame-profile.sh`](../scripts/frame-profile.sh)

[Agent tool acceptance scenarios](AGENT_TOOLS_RFC.md) cover worker permissions, search parity, OCR snapshots, reusable codemods, plans/tasks, compaction and Ask.
