# `tinyeditor` benchmarks

Reproducible benchmarks comparing `tinyeditor` (`--headless`, desktop GUI + `--pty-daemon`, `--mcp`, and Tiny Agent CLI) against Visual Studio Code on macOS Apple silicon with isolated state, clean `ZDOTDIR` shells, and zero shared-library double-counting.

![tinyeditor vs Visual Studio Code 1.149.0 all-workload candlestick benchmark](./assets/vscode-comparison-candles.svg)

## Benchmark documents

| Document | Contents |
|---|---|
| [`VSCODE_COMPARISSON_RESULTS_2026-12-08.md`](./VSCODE_COMPARISSON_RESULTS_2026-12-08.md) | Full December 8, 2026 head-to-head results (`tinyeditor` `aa4b6f6e` `9.52 MiB` vs VS Code `1.149.0` `1.54 GiB`): per-round memory footprints, `vmmap` heap attribution, `1→20` PTY scaling, `800k`-line ANSI flood, `64`-worker / `1,600`-spawn storms, `typing-load:50`, and `24`-cycle `--headless` retention. |
| [`VSCODE_COMPARISSON.md`](./VSCODE_COMPARISSON.md) | Step-by-step methodology, fairness controls (`--disable-extensions`, `chat.disableAIFeatures: true` vs default AI, isolated `ZDOTDIR`, macOS physical footprint vs summed RSS), 9 benchmark dimensions, and PID-safe teardown checklist. |
| [`../docs/PERFORMANCE_RUNS.md`](../docs/PERFORMANCE_RUNS.md) | Release-over-release budget gate history (`scripts/budget.sh`) and historical verification runs. |
| [`../docs/RESOURCE_DESIGN.md`](../docs/RESOURCE_DESIGN.md) | Architectural bounds behind the numbers (`PieceBuffer` + `SparseCheckpoints`, `HeadlessLspManager`, `0o600` changeset spills, `200M`-fuel `wasmi` sandbox, and `0 Hz` idle scheduling). |
| [`../scripts/budget.sh`](../scripts/budget.sh) | Automated release gate enforcing binary size (`<= 10.5 MiB`), Frame 1 (`<= 200 ms`), `6 s` idle CPU (`<= 50 ms`), GUI + shell RSS (`<= 150 MiB`), and `0` leaked child processes. |

## Quick reproduction

Run from `tinyvscode/`:

```bash
# 1. Build optimized release binary and run the 5-metric release budget gate
./build.sh
mkdir -p ../.octocode/tmp/tinyeditor-budget
BUDGET_TMP="$PWD/../.octocode/tmp/tinyeditor-budget" sh scripts/budget.sh target/release/tinyeditor

# 2. Run 5 alternating cold-CLI rounds against Visual Studio Code
node ../skills/octocode-debugging/scripts/compare-runs.mjs \
  --rounds 5 --warmup 1 \
  --old '"/Applications/Visual Studio Code.app/Contents/Resources/app/bin/code" --version' \
  --new 'target/release/tinyeditor --agents list'
```

See [`VSCODE_COMPARISSON.md`](./VSCODE_COMPARISSON.md) for the full 9-stage benchmark suite (`100,000`-file search, `1 → 20` PTY scaling, `8 × 100k` ANSI flood, `64`-worker process fan-out, and `typing-load:50`).
