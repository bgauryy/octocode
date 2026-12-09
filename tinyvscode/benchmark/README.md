# `tinyeditor` benchmarks

Measured on Apple silicon (`Darwin 25.6.0`, 14 CPUs, `16 KiB` pages, normal memory pressure, `0` swap) following [`VSCODE_COMPARISSON.md`](./VSCODE_COMPARISSON.md) with isolated profiles and a clean `ZDOTDIR` (`/bin/zsh -f -i`).

## Summary — `tinyeditor` (`6c429712`, 10-crate V3) vs Visual Studio Code `1.149.0`

Tested against the 10-crate release executable (`10,674,160 B` / `10.18 MiB`, SHA-256 `6c4297127a3298e0870cd70df1d574b8aecb679f973b7a8005a8823502bea496`, `opt-level = "z"`, full LTO, stripped symbols) and Visual Studio Code `1.149.0` (`fd90a6deb021003d28f232fd2199a70348aa3d28`, `1,580.85 MiB` bundle, `--disable-extensions`).

![tinyeditor vs Visual Studio Code 1.149.0 all-workload candlestick benchmark](./assets/vscode-comparison-candles.svg)

| Metric | `tinyeditor` (`10.18 MiB`) | VS Code `1.149.0` (`1.54 GiB`) | Ratio / Advantage |
|---|---:|---:|---|
| **App size on disk** | **`10.18 MiB`** (`1` native binary, `0` extra `.dylib`s) | `1,580.85 MiB` (`Code.app` + helpers) | **`155×` smaller** |
| **Headless MCP host (`--headless`)** | **`2.69 MiB`** footprint (`12.39 MiB` RSS, `2` threads, `8` FDs) | Requires GUI / tunnel host | **`241 KiB` live `malloc` heap** |
| **Settled GUI + 1 PTY (`130 ms` Frame 1)** | **`134.89 MiB`** footprint (`118.52 MiB` RSS, `14` threads, `0.0%` CPU) | `990.03 MiB` AI-off / `1,060.19 MiB` default AI (`1,540–2,043 MiB` RSS) | **`7.3×–7.9×` lower footprint · `13×–17×` lower RSS** |
| **Runtime heap (`vmmap --summary`)** | **`14.6 MiB`** live (`21.1 MiB` dirty) Rust `malloc` | `195.4 MiB` V8 + `146.9 MiB` PartitionAlloc (`Renderer` alone) | **`16.2×` smaller dirty runtime heap** |
| **Cold CLI (`--keys` vs `code --version`, `5` rounds)** | **`17.74 ms`** wall · **`5 ms` CPU** | `96.58 ms` wall · `75 ms` CPU | **`5.4×` faster · `15×` lower CPU** |
| **`1 → 20` live `/dev/ttys*` `zsh` PTYs (footprint)** | **`68.55 → 102.77 MiB`** (`0.0%` CPU, `+1.80 MiB/PTY`) | `755.99 → 1,192.34 MiB` (`10.2%` CPU, `+22.97 MiB/PTY`) | **`11.6×` lower footprint at 20 PTYs** |
| **`1 → 20` live `/dev/ttys*` `zsh` PTYs (summed RSS)** | **`125.70 → 182.59 MiB`** (`+2.99 MiB/PTY`, `640 ms` CPU) | `1,566.55 → 1,729.45 MiB` (`+8.57 MiB/PTY`, `9,220 ms` CPU) | **`9.5×` lower RSS · `14.4×` less CPU** |
| **`8 × 100k` 24-bit ANSI RGB + Unicode flood** | **`+50.06 MiB`** retained (`184.09 MiB` RSS, `5.55 s` CPU) | `+1,299.52 MiB` retained (`2,885.13 MiB` RSS, `9.45 s` CPU) | **`26×` less flood RAM retained (`15.7×` lower RSS)** |
| **`64` ticking child workers / `1,600` spawns (`8` PTYs)** | **`439.27 MiB`** fp (`2.0%` CPU) · **`560 ms`** spawn CPU (`0` zombies) | `1,428.39 MiB` fp (`63.4%` CPU) · `1,810 ms` spawn CPU (`0` zombies) | **`3.25×` lower footprint · `31.7×` lower CPU** |
| **`100,000`-file search (`50k` tracked + `50k` `venv/`)** | `50/50` hits in `1,294.2 ms` (live `--mcp` JSON-RPC round-trip) | `50/50` hits in `1,023.7 ms` (bare `@vscode/ripgrep` `rg --count`) | Exact hit & `.gitignore` parity in-process |

![Live tinyeditor release window on the benchmark Git repository](./assets/tinyeditor-bench-ws.png)

## Frame, hot-path, and release gate checks

| Check | Result |
|---|---|
| Whole frame across 7 scenes (`App::ui` + tessellation + GPU submit) | **`0.49–3.59 ms`** avg (`0.31–1.00 ms` GPU/tessellation share; wheel scroll **`0.51–0.75 ms`** avg) |
| Typing `50` keys under `51,749`-chunk PTY flood + `5` searches (`typing-load:50`) | **`6.95 ms`** median (`800` lines) · **`5.14 ms`** median / **`12.28 ms`** p95 (`100,000` lines) |
| Tail-line MCP `edit` scaling (`1k → 100k` lines) & `PieceBuffer` middle edits (`8 MiB`) | **`exponent = 0.03`** (`O(1)`) · **`8.0 us/edit`** in-memory |
| `6`-cycle GUI & `24`-cycle `--headless` (+ `v1` Wasm `workbench`) retention | GUI plateaus at `132,448 KiB` · `--headless` plateaus at **`23.80 → 23.89 MiB` RSS** (`8` FDs) |
| [`scripts/budget.sh`](../scripts/budget.sh) release gate (`BUDGET_INPUT=isolated`) | **`10,674,160 B`** (`<= 11,010,048`) · **`138–180 ms`** Frame 1 (`<= 200`) · **`0 ms`** idle CPU (`<= 50`) · **`104–114 MiB`** RSS (`<= 150 MiB`) · **`0`** leaked procs |

## Quick reproduction

See [`VSCODE_COMPARISSON.md`](./VSCODE_COMPARISSON.md) for the full 9-stage methodology and fairness controls, and [`../docs/ARCHITECTURE.md`](../docs/ARCHITECTURE.md) for the architectural bounds.

```bash
./build.sh --locked
mkdir -p ../.octocode/tmp/tinyeditor-budget
BUDGET_TMP="$PWD/../.octocode/tmp/tinyeditor-budget" BUDGET_INPUT=isolated sh scripts/budget.sh target/release/tinyeditor

node ../skills/octocode-debugging/scripts/compare-runs.mjs \
  --rounds 5 --warmup 1 \
  --old '"/Applications/Visual Studio Code.app/Contents/Resources/app/bin/code" --version' \
  --new 'target/release/tinyeditor --keys'
```
