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

## Idle workspace (December 8, 2026 — VS Code 1.149.0 vs tinyeditor `33afd2e2`)

Measured on macOS arm64 (`Darwin 25.6.0`, 14 CPUs, `normal` memory pressure) against `tinyeditor`
(`10,132,336` bytes / `9.66 MiB`, SHA-256 `33afd2e26339ef6b7bc223dda1c49b29f3316467b6729a723ea42e607f45874c`)
and `/Applications/Visual Studio Code.app` (`1.149.0`, commit `fd90a6deb021003d28f232fd2199a70348aa3d28`,
`1.54 GiB` bundle on disk). Each round opened the same Git workspace (`500` Rust/TypeScript files,
`2,000` gitignored files in `venv/` and `node_modules/`, a `100,000`-line `4.4 MiB` `src/big.rs`, and a
`16,388`-byte single-line `wide.log`) with a fresh isolated profile. Both **macOS physical footprint**
(`top` MEM / `vmmap` — no shared-library double-counting) and **summed process-tree RSS** were recorded:

| Configuration | Rounds | Median physical footprint | Median summed tree RSS | Processes / Threads / Open FDs | `vmmap` runtime heap (`DefaultMalloc` vs V8 + PartitionAlloc) |
|---|---:|---:|---:|---:|---|
| `tinyeditor --headless` | 3 | **2.67 MiB** (`2.61 / 2.67 / 2.70`) | **11.61 MiB** (`11.55 / 11.61 / 11.64`) | `1` / `2` / `8` | `320 KiB` dirty `malloc`; `0` V8 / GPU |
| `tinyeditor` GUI + PTY shell | 3 | **158.09 MiB** (`157.42 / 159.72 / 158.09`) | **155.22 MiB** (`150.05 / 156.63 / 155.22`) | `7` / `48` / `205` | `18.4 MiB` live Rust `malloc` (`89.9 MiB` Metal `IOSurface` + `IOAccelerator`) |
| VS Code 1.149.0 (`chat.disableAIFeatures: true`) | 3 | **783.09 MiB** (`783.09 / 780.13 / 821.05`) | **1,420.08 MiB** (`1,420.08 / 1,390.75 / 1,459.20`) | `7` / `153` / `427` | Renderer alone: `194.6 MiB` V8 (`Tag 255`) + `173.5 MiB` PartitionAlloc (`Tag 253`) |
| VS Code 1.149.0 (default AI, `--disable-extensions`) | 2 | **1,225.28 MiB** (`1,214.34 / 1,236.22`) | **1,980.56 MiB** (`1,976.17 / 1,984.95`) | `10` / `221` / `567` | Adds `copilot-runtime` + extra `Code Helper` workers |

Alternating workload runs (`compare-runs.mjs --rounds 5 --warmup 1`):
- **Cold CLI dispatch (`code --version` vs `tinyeditor --keys`):** `109.41 ms` vs **`21.61 ms`** wall (`-80.3%`, `verdict: lower`) and `83 ms` vs **`5 ms`** CPU (`-94.0%`, `verdict: lower`).
- **100,000-file search (`50k` tracked + `50k` ignored `venv/`):** `50/50` matches in every round; `1,081.37 ms` (`rg`) vs `1,183.36 ms` (`tinyeditor --mcp` over JSON-RPC + socket, `verdict: within-spread`).
- **2,000-file rewrite burst (`400` tracked + `1,600` ignored, `8.2 s` window):** **`40 ms`** tree CPU in `tinyeditor` GUI vs **`240 ms`** in VS Code 1.149.0 with AI off (`6.0×` lower).
- **Tail-line MCP edit scaling (`1k`, `10k`, `50k`, `100k` lines):** `40.90 → 67.05 → 67.24 → 65.49 ms` median (`exponent = 0.10`, `nearestPower = 0`).
- **24-cycle `--headless` retention (`search` + `100k`-line `read` + `wasm_eval`):** `16.27 MiB` (`c1`) → `17.64 MiB` (`c10`) → **`17.66 MiB` flat across `c15..c24`** (`latePerCycle = 0.002 MiB/cycle`).

### Terminal scaling, 800k-line ANSI flood & heavy process load (December 8, 2026)

Measured with an isolated `ZDOTDIR` (`/bin/zsh -f -i` on real `/dev/ttys*` PTYs) across `tinyeditor` GUI +
`--pty-daemon` and VS Code `1.149.0` (`chat.disableAIFeatures: true`, `--disable-extensions`) + `pty-host`:

| Terminal / process workload | `tinyeditor` GUI + `--pty-daemon` | VS Code 1.149.0 (AI off) + `pty-host` | Ratio / delta |
|---|---:|---:|---|
| `1` live interactive `/bin/zsh` PTY (footprint / RSS / FDs) | **149.38 MiB** / **135.73 MiB** / `79` (`0.0%` CPU) | 1,125.99 MiB / 1,546.94 MiB / `495` (`17.6%` CPU) | **7.54×** lower footprint (**11.40×** lower RSS) |
| `5` live interactive `/bin/zsh` PTYs (footprint / RSS / FDs) | **136.33 MiB** / **149.30 MiB** / `171` (`0.0%` CPU) | 1,113.20 MiB / 1,601.47 MiB / `540` (`11.1%` CPU) | **8.17×** lower footprint (**10.73×** lower RSS) |
| `10` live interactive `/bin/zsh` PTYs (footprint / RSS / FDs) | **146.22 MiB** / **161.03 MiB** / `286` (`0.0%` CPU) | 1,197.44 MiB / 1,652.56 MiB / `603` (`12.2%` CPU) | **8.19×** lower footprint (**10.26×** lower RSS) |
| `20` live interactive `/bin/zsh` PTYs (footprint / RSS / FDs) | **172.59 MiB** / **196.45 MiB** / `516` (`0.0%` CPU) | 1,439.95 MiB / 1,800.38 MiB / `725` (`13.6%` CPU) | **8.34×** lower footprint (**+1.22** vs **+16.52 MiB/PTY**) |
| `8 × 100,000`-line (`81.63 MiB`) 24-bit ANSI RGB + Unicode flood | **2,307.5 ms** (`346,696` lines/s, `7,300 ms` CPU, **156.41 MiB** settled RSS) | 3,310.1 ms (`241,685` lines/s, `9,420 ms` CPU, 2,595.83 MiB settled RSS) | **1.43×** faster drain; **+22.1 MiB** vs **+942.8 MiB** retained RSS |
| `64` concurrent ticking child workers across `8` PTYs | **449.25 MiB** footprint / `123` threads / **4.3% CPU** | 1,499.00 MiB footprint / `268` threads / 73.1% CPU | **3.34×** lower footprint; **17.0×** lower CPU |
| `1,600` rapid fork+exec spawns across `8` PTYs | `2,501.4 ms` (`640/s`), **550 ms** editor+PTY CPU, `0` zombies | `2,376.8 ms` (`673/s`), 1,420 ms editor+PTY CPU, `0` zombies | **2.58×** lower editor+PTY CPU; **`0/5` grandchild survivors** on `TAG_KILL` |
| Keystroke-to-frame under `54,382`-chunk PTY flood + `200`-file search | **5.71 ms median**, **13.45 ms p95**, **15.08 ms slowest** (`50` keys) | — | Every frame inside `16.67 ms` (60 Hz) budget |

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

| Metric | Dec 7 release | Dec 7 Lean-native | Dec 8 Rust & Wasm efficiency | Dec 8 frozen RFC verification | Budget ceiling |
|---|---:|---:|---:|---:|---:|
| Executable | 10,403,792 bytes | 10,536,176 bytes | 10,867,552 bytes | **9,944,176 bytes** | 11,010,048 bytes |
| First frame (UI entry) | 187 ms | 194 ms | 170 ms | **181 ms** | 200 ms |
| Editor CPU over 6 idle seconds | 0 ms | 0 ms | 0 ms | **0 ms** | 50 ms |
| Editor RSS with a shell open | 116,096 KiB | 120,496 KiB | 121,520 KiB | **121,088 KiB** | 153,600 KiB |
| Leaked non-daemon child processes | — | — | 0 | **0** | 0 |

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
