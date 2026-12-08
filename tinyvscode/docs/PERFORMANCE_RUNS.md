# tinyeditor and VS Code on macOS

On December 7, 2026, tinyeditor used about **93% less process-tree resident memory** than VS Code on the
same local workspace. With VS Code's AI features also disabled, the difference was **90%**. The strongest
functional difference was a long-line read through the live editor. Idle CPU was low in both editors
when VS Code's AI features were off.

## December 8, 2026 independent verification run (frozen release binary)

Measured on macOS arm64 (Darwin 25.6.0) against the frozen release binary
(`9,944,176` bytes, SHA-256 `b3d61e5bcc3562f8131fda8dd355a7b2325fc5fed81d1fc5c9d8da6c69f4557e`):

| Metric | Observed value | Budget / Target | Status |
|---|---:|---:|---|
| Release binary size (`budget.sh`) | `9,944,176` bytes (`9.48 MiB`) | `<= 10,000,000` target (`11,010,048` ceiling) | PASS |
| First frame (`budget.sh`) | `181` ms | `<= 200` ms | PASS |
| Idle CPU in 6 s (`budget.sh`) | `0` ms | `<= 50` ms | PASS |
| GUI + shell resident memory (`budget.sh`) | `121,088` KiB (`118.25 MiB`) | `<= 153,600` KiB (`150 MiB`) | PASS |
| Leaked non-daemon child processes (`budget.sh`) | `0` | `0` | PASS |
| Headless `--headless` base RSS (`DISPLAY=""`, `WAYLAND_DISPLAY=""`) | `11,856` KiB (`11.58 MiB`) | `<= 35,840` KiB (`35 MiB`) | PASS |
| Headless `--headless` post-MCP RSS (after 15 calls incl. 5 `wasm_eval`) | `16,528` KiB (`16.14 MiB`) | — | Observed |
| 100k-line (`4+ MiB`) keystroke + `SparseCheckpoints::state_at_line(90_000)` (release) | `0.010` ms median · `0.016` ms p95 | `< 1.0` ms | PASS |
| `wasm_eval` `200M`-fuel infinite-loop trap over live `--mcp` | `75` ms (clean error) | Bounded trap | PASS |
| Dynamic linkage (`otool -L`) | `14` system frameworks/libs, `0` third-party `.dylib` | `0` third-party `.dylib` | PASS |
| Structural gate (`scripts/check-structure.sh`) | `0` Rust files `> 400` lines; all crates inherit workspace lints | `0` violations | PASS |
| Workspace test suite (`cargo test --workspace`) | `551` passed, `0` failed, `9` ignored across `17` test binaries | `0` failures | PASS |

Per-crate counted test results (`cargo test --workspace`): `tiny_agent` (`48`), `tiny_app` / `tinyeditor`
(`289`), `tiny_config` (`26`), `tiny_git` (`20` unit + `15` repo integration), `tiny_lsp` (`73` unit +
`8` ignored `real_servers`), `tiny_notify` (`20`), `tiny_plugin` (`46`), `tiny_search` (`14` + `1`
ignored), and `7` doc-test binaries (`0` failures).

Live `--headless` + `--mcp` end-to-end checks on the frozen binary verified:
- `tools/list` exposes all `10` core tools (`read`, `search`, `edit`, `write`, `context`, `open`, `notify`,
  `diagnostics` with `waitForDiagnosticsMs`, `lsp` with `symbols`/`definition`/`hover`/`references`/`documentSymbols`,
  and `wasm_eval` with `wasmBase64`/`wasmPath`/`inputJson`).
- `edit` and `write` advance `revision` on valid `expectedRevision` compare-and-swap and reject stale
  revisions without mutating disk; `.git/config` and `../` path escapes are rejected.
- `wasm_eval` executes pure zero-import `.wasm` via both `wasmBase64` and `wasmPath`, rejects modules
  declaring `tiny.log` or `wasi_snapshot_preview1.fd_write` imports before instantiation, and terminates
  an infinite-loop module via fuel exhaustion in `75` ms.
- Untrusted `--headless` stays fail-closed (`restricted: true`, `serverStatus: "restricted"` for `lsp`
  `documentSymbols` and `references`); graceful exit removes its socket file (`0` leaked children).

## Versions and build status (December 7 baseline)

| Item | Tested configuration |
|---|---|
| Host | macOS 26.6.2 (Darwin 25.6.0), arm64 |
| tinyeditor | Reproducible `--release --locked` binary (`17cc0ec48`), 10,403,792 bytes, SHA-256 `5a616cfe1a4dd49e8e72474761a522aae344d7a05c530132a2ae7478f048a75a` |
| VS Code | 1.148.0 arm64, commit `661626d0e72f97806550790a98fb87116c9db825` |

Two consecutive `--release --locked` builds produced the identical 10,403,792-byte executable
(`5a616cfe1a4dd49e8e72474761a522aae344d7a05c530132a2ae7478f048a75a`). Against the same source tree and
release binary, all **398 workspace unit/integration tests** plus **2 real language-server integration tests**
(`gopls`, `rust-analyzer`) passed (`400/400`, 0 failures), `cargo clippy --workspace --all-targets -- -D warnings`
reported 0 warnings, and `scripts/check-structure.sh` passed.

## Idle workspace (December 8, 2026 — VS Code 1.149.0 vs tinyeditor `aa4b6f6e` Tiny Agent release)

Measured on macOS arm64 (`Darwin 25.6.0`, 14 CPUs, `normal` memory pressure) against the Tiny Agent +
`opt-level = "z"` release binary (`9,984,640` bytes / `9.52 MiB`, SHA-256
`aa4b6f6e9549140fd334fe5f5350fd7511bb6cca07a32491bfe8d7a7b3f15193` — `144.2 KiB` smaller than the
same-day `33afd2e2` build while embedding `tiny-agent`, `--agents`, `--agent-api`, `--agent-mcp`,
`--share-skills` and `providers.ttf`) and `/Applications/Visual Studio Code.app` (`1.149.0`, commit
`fd90a6deb021003d28f232fd2199a70348aa3d28`, `1.54 GiB` bundle on disk). Each round opened the same Git
workspace (`500` Rust/TypeScript files, `2,000` gitignored files in `venv/` and `node_modules/`, a
`100,000`-line `4.4 MiB` `src/big.rs`, and a `16,388`-byte single-line `wide.log`) with a fresh isolated
profile and isolated `ZDOTDIR`. Both **macOS physical footprint** (`top` MEM / `vmmap` — no
shared-library double-counting) and **summed process-tree RSS** were recorded
([full protocol & tables](../benchmark/VSCODE_COMPARISSON_RESULTS_2026-12-08.md)):

| Configuration | Rounds | Median physical footprint | Median summed tree RSS | Processes / Threads / Open FDs | `vmmap` runtime heap (`DefaultMalloc` vs V8 + PartitionAlloc) |
|---|---:|---:|---:|---:|---|
| `tinyeditor --headless` | 3 | **2.59 MiB** (`2.59 / 2.58 / 2.64`) | **12.06 MiB** (`12.06 / 12.05 / 12.09`) | `1` / `2` / `8` | `265 KiB` live / `544 KiB` dirty `malloc`; `0` V8 / GPU |
| `tinyeditor` GUI + PTY shell | 3 | **129.39 MiB** (`129.38 / 151.44 / 129.39`) | **137.67 MiB** (`137.34 / 137.75 / 137.67`) | `3` / `18` / `79` | `15.0 MiB` live / `17.1 MiB` dirty Rust `malloc` (`62.7 MiB` Metal `IOSurface`) |
| VS Code 1.149.0 (`chat.disableAIFeatures: true`) | 3 | **821.02 MiB** (`1,020.08 / 742.97 / 821.02`) | **1,411.91 MiB** (`1,409.86 / 1,415.86 / 1,411.91`) | `7` / `157` / `425` | Renderer alone: `177.7 MiB` dirty V8 (`Tag 255`) + `133.6 MiB` dirty PartitionAlloc (`Tag 253`) |
| VS Code 1.149.0 (default AI, `--disable-extensions`) | 2 | **1,019.66 MiB** (`1,078.22 / 961.11`) | **1,929.43 MiB** (`1,922.91 / 1,935.94`) | `10` / `275` / `566` | Adds `copilot-runtime` + extra `Code Helper` workers |

Alternating workload runs (`compare-runs.mjs --rounds 5 --warmup 1`):
- **Cold CLI dispatch (`code --version` vs `tinyeditor --keys` & `tinyeditor --agents list`):** `97.82 ms` vs **`27.19 ms`** (`--keys`, `-72.2%`) and `96.57 ms` vs **`17.94 ms`** (`--agents list`, `-81.4%`, `5.38×` faster), with `74–76 ms` vs **`5 ms`** CPU (`-93.2%` to `-93.4%`).
- **100,000-file search (`50k` tracked + `50k` ignored `venv/`):** `50/50` matches in every round; `1,018.23 ms` (`rg`) vs **`786.23 ms`** (`tinyeditor --mcp` over JSON-RPC + socket, `-22.8%`, `verdict: lower`).
- **2,000-file rewrite burst (`400` tracked + `1,600` ignored, `8.2 s` window):** **`50 ms`** tree CPU in `tinyeditor` GUI vs **`230 ms`** in VS Code 1.149.0 with AI off (`4.6×` lower).
- **Tail-line MCP edit scaling (`1k`, `10k`, `50k`, `100k` lines):** `41.49 → 44.93 → 48.16 → 47.72 ms` median (`exponent = 0.03`, `r2 = 0.963`, `nearestPower = 0`).
- **24-cycle `--headless` retention (`search` + `100k`-line `read` + executing `wasm_eval`):** `15.59 MiB` (`c1`) → `16.06 MiB` (`c10`) → **`16.20 MiB`** (`c24`, `latePerCycle = 0.012 MiB/cycle`; `12.69 → 13.14 MiB` without `wasmi`).

### Terminal scaling, 800k-line ANSI flood & heavy process load (December 8, 2026)

Measured with an isolated `ZDOTDIR` (`/bin/zsh -f -i` on real `/dev/ttys*` PTYs) across `tinyeditor` GUI +
`--pty-daemon` (`aa4b6f6e`) and VS Code `1.149.0` (`chat.disableAIFeatures: true`, `--disable-extensions`) + `pty-host`:

| Terminal / process workload | `tinyeditor` GUI + `--pty-daemon` | VS Code 1.149.0 (AI off) + `pty-host` | Ratio / delta |
|---|---:|---:|---|
| `1` live interactive `/bin/zsh` PTY (footprint / RSS / FDs) | **144.39 MiB** / **136.98 MiB** / `79` (`0.0%` CPU) | 1,056.99 MiB / 1,534.66 MiB / `490` (`9.3%` CPU) | **7.32×** lower footprint (**11.20×** lower RSS) |
| `5` live interactive `/bin/zsh` PTYs (footprint / RSS / FDs) | **152.31 MiB** / **149.95 MiB** / `171` (`0.5%` CPU) | 1,170.11 MiB / 1,641.36 MiB / `540` (`9.8%` CPU) | **7.68×** lower footprint (**10.95×** lower RSS) |
| `10` live interactive `/bin/zsh` PTYs (footprint / RSS / FDs) | **285.05 MiB** / **165.63 MiB** / `286` (`0.0%` CPU) | 1,210.50 MiB / 1,672.92 MiB / `601` (`16.6%` CPU) | **4.25×** lower footprint (**10.10×** lower RSS) |
| `20` live interactive `/bin/zsh` PTYs (footprint / RSS / FDs) | **297.28 MiB** / **196.61 MiB** / `516` (`0.0%` CPU) | 1,414.66 MiB / 1,780.13 MiB / `727` (`12.2%` CPU) | **4.76×** lower footprint (**+3.14** vs **+12.92 MiB RSS/PTY**) |
| `8 × 100,000`-line (`81.64 MiB`) 24-bit ANSI RGB + Unicode flood | **2,177.5 ms** (`367,394` lines/s, `7,910 ms` CPU, **159.20 MiB** settled RSS) | 2,850.3 ms (`280,672` lines/s, `8,530 ms` CPU, 2,898.92 MiB settled RSS) | **1.31×** faster drain; **+23.95 MiB** vs **+1,243.45 MiB** retained RSS |
| `64` concurrent ticking child workers across `8` PTYs | **439.27 MiB** footprint / `123` threads / **2.0% CPU** | 1,428.39 MiB footprint / `264` threads / 63.4% CPU | **3.25×** lower footprint; **31.7×** lower CPU |
| `1,600` rapid fork+exec spawns across `8` PTYs | **2,250.1 ms** (`711/s`), **560 ms** editor+PTY CPU, `0` zombies | 2,418.2 ms (`662/s`), 1,810 ms editor+PTY CPU, `0` zombies | **3.23×** lower editor+PTY CPU; **`0/5` grandchild survivors** on `TAG_KILL` |
| Keystroke-to-frame under `51,496`-chunk PTY flood + `5` searches | **5.35 ms median**, **13.60 ms p95**, **14.18 ms slowest** (`50` keys) | — | Every frame inside `16.67 ms` (60 Hz) budget |

## Idle workspace (December 7 baseline)

Both editors opened the same local Git folder. It contained 400 source fixtures, 1,600 ignored files under
`venv/`, and a long text file. Each launch used a fresh profile. VS Code launched with user extensions
disabled and automatic updates off. Its built-in Copilot runtime appeared in the first two process trees.
A third launch set `chat.disableAIFeatures` to `true`.

| Editor configuration | Runs | Median tree RSS per run | Processes | Sampled CPU time over about 8 s |
|---|---:|---:|---:|---:|
| tinyeditor with PTY daemon and shell | 3 | 138.8 / 142.5 / 143.0 MiB | 3 | 0.01 / 0.00 / 0.00 s |
| VS Code with built-in AI setting at default | 2 | 2,149.7 / 2,134.0 MiB | 11 | 0.60 / 0.43 s |
| VS Code with AI features disabled | 1 | 1,493.9 MiB | 8 | 0.01 s |

Sampling began 18 seconds after launch. Each of nine snapshots summed the root process and its live
descendants. RSS is the median of those sums within a run. Shared pages can count more than once.
CPU uses differences in process CPU time between snapshots and can miss short-lived helpers. A displayed
zero means the sampler saw no increment at its resolution. These short runs leave long-session leaks,
committed memory, battery life and keystroke latency unmeasured.

## Search and file changes

| Workload | Observed result | Interpretation |
|---|---|---|
| Live MCP search over 100,000 synthetic files, half under `venv/` | With `venv/` ignored, all 50 expected matches returned in 0.66 s. Removing that ignore rule returned all 100 in 1.53 s. | Ignore rules reduced the work and preserved the expected results. VS Code's bundled `rg` executable found the same counts. Its standalone invocation exercises a different path from either editor's search UI. |
| Rewrite 400 source files and 1,600 ignored files once | Over the following 8.1-second window including the writes, the surviving tinyeditor processes accrued 0.00 s of sampled CPU. VS Code with AI disabled accrued 0.68 s. | One short burst per editor. The measurement excludes processes that exited between the endpoints. Focus and short-lived Git work can affect the outcome. |

The large fixture contained one matching file per 1,000 and empty files elsewhere. It tests traversal and
ignore behavior. Searching a dataset containing gigabytes of text is a different workload.
[Search implementation and cancellation](RESOURCE_DESIGN.md#git-refresh-search-and-language-servers)

## Editor and agent checks

| Check | Observed result | Scope |
|---|---|---|
| Read a long line | Live `tinyeditor --mcp` returned all 8,199 UTF-8 bytes, including the final marker and newline, and supplied `nextLine` for line two. The installed Copilot formatter kept the first 2,000 characters and added a truncation warning. | tinyeditor was exercised through its running window. The comparison executed the formatter from the installed VS Code bundle in isolation. |
| Cancellable agent search | On a 6,000-file workspace, MCP `notifications/cancelled` stopped `tiny_search` after 376 files visited before cancellation and 2 after (`9 µs` worker join, `0` remaining workers); abrupt client socket disconnect stopped after 405 files before and 4 after (`5 µs` join, `0` remaining workers). | Propagates across both `serve_unix` window sockets and `tinyeditor --mcp` concurrent stdio proxy. |
| Hover, completion and Escape | Live `clangd` completion placed popup bounds `[661.0, 101.0]–[1015.0, 335.0]` strictly above active line `[356.0, 337.0]–[1272.0, 356.0]` (`0` px overlap); `Escape` dismissed the top popup and kept editor focus (`id_6978`, `caret=409`). Stacked hover + signature + completion verified in tight 800×190 viewport. | Exercises single and three-layer popup stacks plus focus recovery when editor focus was surrendered. |
| Markdown preview scroll restoration | On a 260-section `guide.md`, editing and saving restored `line=27, byte=1382` from `before_y=3000.0` to `after_y=3000.0`; switching away to `bench_load.c` and back preserved `line=29, byte=1423` (`before_y=984.0` → `after_y=984.0`). | Tracks `[data-source-line]` / `[data-source-byte]` anchors and pixel offsets across live `WKWebView` reloads, resizes and tab switches. |
| Responsive typing under load | Across 80 paced keystrokes while scanning 4,000 C files (`7` runs, `4,001` matches), streaming `30,005` PTY output chunks, and syncing `clangd` (`80` `didChange` edits + `5` suggest triggers), keystroke-to-visible-frame latency measured **0.58 ms median**, **0.85 ms p95**, and **1.18 ms slowest** (max full UI frame `6.88 ms`). | End-to-end wall time from background keystroke wakeup to completed UI frame on macOS arm64. |
| Long-session resource control | Across 6 open/edit/search/abandon/close cycles (13 files incl. a 1.5 MiB edited buffer + 4,000-file search per cycle), settled RSS went `128,672 → 129,056 → 132,032 → 132,448 → 132,512 → 132,576 KiB` (`0` live search workers, `0` open LSP docs); persistent session `117745622411375` (`zsh` PID `26744`) stayed attached while detached helper `117745622411376` was reaped. | Verifies parked `History` buffer drop, `egui` tab-state purge, abandoned search stop, and daemon orphan reaping. |
| Language servers and terminals | Real Go (`gopls`), Rust (`rust-analyzer`) and C (`clangd`) checks passed. A cleanup test stopped a server's child processes; persistent daemon terminals survived across cycles while unreferenced helpers were reaped. | Long-running TypeScript, Python and C# memory use, remote disconnects and remote update compatibility remain unmeasured. |

Windows touchpad behavior, terminal redraw after sleep, and sidebar restoration across monitors also
remain untested in this comparison. [Implementation details and platform scope](RESOURCE_DESIGN.md#editor-behavior-and-platform-scope)

## Release budget history

The project's budget check opens a small scratch Git repository with a shell. Its RSS and CPU readings
cover the **editor PID**. The comparison above sums the **process tree**. [Budget script](../scripts/budget.sh)

| Metric | Dec 7 release | Dec 7 Lean-native | Dec 8 Rust & Wasm efficiency | Dec 8 frozen RFC verification | Dec 8 Tiny Agent (`aa4b6f6e`) | Budget ceiling |
|---|---:|---:|---:|---:|---:|---:|
| Executable | 10,403,792 bytes | 10,536,176 bytes | 10,867,552 bytes | 9,944,176 bytes | **9,984,640 bytes** | 11,010,048 bytes |
| First frame (UI entry) | 187 ms | 194 ms | 170 ms | 181 ms | **198 ms** (`176 ms` median) | 200 ms |
| Editor CPU over 6 idle seconds | 0 ms | 0 ms | 0 ms | 0 ms | **0 ms** | 50 ms |
| Editor RSS with a shell open | 116,096 KiB | 120,496 KiB | 121,520 KiB | 121,088 KiB | **125,440 KiB** | 153,600 KiB |
| Leaked non-daemon child processes | — | — | 0 | 0 | **0** | 0 |

The December 8 Rust & Wasm efficiency release binary (`10,867,552` bytes, SHA-256
`85bb3a7a1a4ee7d68cc50b7508b9e237762a236366eaec8cbd7adc7596c68126`) added multi-root workspaces,
warm parked-workspace MCP/LSP routing, integrated ACP agent chat & sandboxes, sparse 256-line `Viewer`
checkpoints (`256×` smaller worst-case index, zero-copy `Arc<String>`), Radar guest-buffer reclamation
(`30 → 30` Wasm pages across `1,100` calls vs `30 → 156` pre-fix, signed under `author:5a4854c7fa594e99`),
zero-copy host reply decoding, fair `logic()`/`ui()` message scheduling, cached UTF-8 bracket/tag scans,
shared `Arc` diagnostics, `deflate-flate2-zlib-rs` (`zopfli` removed), and full startup presentation milestones:

| Startup workload (`TINYEDITOR_TIMING=1`, release) | UI entry (`first frame`) | End of Frame 1 (`first ui pass`) | GPU swap (`first presentation`) | `workspace ready` | `first explorer load` |
|---|---:|---:|---:|---:|---:|
| Scratch Git repo (`SourceControl`, Explorer hidden) | 136 ms | 143 ms | 166 ms | 167 ms | not loaded (`0` reads) |
| Welcome (`--welcome`, Explorer hidden) | 155 ms | 159 ms | 182 ms | 182 ms | not loaded (`0` reads) |
| Monorepo (`octocode`, Explorer hidden) | 139 ms | 142 ms | 167 ms | 221 ms | not loaded (`0` reads) |
| Scratch Git repo + on-demand `Cmd+Shift+E` | 143 ms | 149 ms | 176 ms | 176 ms | 2,901 ms (on key press) |

To repeat this check, start in `tinyvscode/` on macOS with an existing release binary. Keep the pointer
outside the window while it runs. The command prints the five readings and exits with failure if any
exceeds its ceiling.

```sh
mkdir -p ../.octocode/tmp/tinyeditor-budget
BUDGET_TMP="$PWD/../.octocode/tmp/tinyeditor-budget" sh scripts/budget.sh target/release/tinyeditor
```

### Earlier project measurements

The previous README recorded a separate Apple M4 Pro run at **10.47 MiB** for the executable, about
**185 ms** to first frame and about **125 MB** resident with a shell. A `vmmap` sample at 2560 × 1600
attributed about 78 MB to graphics surfaces and 20 MB to the app heap. In its 100,000-file workload,
5,000 files had changes, a source file was 2 MB, and a log was 25 MB. It reported frames under 11 ms
(0.2 ms average), a 0.3-second working-tree read and a 1.5–2.7-second search for a word in 3,000 files.
That record gives no binary digest or VS Code baseline.
