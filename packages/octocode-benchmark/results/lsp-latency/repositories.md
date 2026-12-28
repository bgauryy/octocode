# Cold hover across 12 repositories

**All 192 replies matched the reference.** With 16 concurrent MCP sessions and 12 extra CPU workers, the slowest part of the workload improved. Cold p95 fell **24.6%** and median round time fell **16.6%**. Median cold latency rose **4.1%**. [Per-call measurements](repository-samples.csv) include every run in this comparison.

| Extra workers | Pairs | Cold median | Cold p95 | Repeat median | Repeat p95 | Median round |
|---:|---:|---:|---:|---:|---:|---:|
| 0 | 1 | 6.87 → 7.05 s | 24.41 → 23.03 s | 108 → 125 ms | 503 → 193 ms | 24.91 → 23.23 s |
| 12 | 2 | 7.55 → 7.86 s | 47.50 → 35.81 s | 157 → 169 ms | 474 → 463 ms | 44.85 → 37.41 s |

The table compares before → after. P95 uses nearest rank. With only 16 cold calls per build in the first row it is the maximum. With 32 in the second it is the second slowest. The loaded maximum fell from 47.68 to 38.07 seconds. The loaded rounds ran after/before (36.29 and 48.10 seconds) and before/after (41.61 and 38.54 seconds). The pair without extra workers ran before/after. Its starting load rose from 9.30 to 24.29, crossing the scheduling threshold. Treat these as observations on one shared machine.

## Median first response in seconds

| Repository | 16 agents | 16 agents + 12 CPU workers |
|---|---:|---:|
| Tokio | 24.37 → 23.02 | 44.25 → 34.05 |
| Kubernetes | 15.95 → 15.15 | 17.79 → 18.63 |
| VS Code | 7.34 → 7.43 | 8.38 → 9.15 |
| Prometheus | 5.38 → 7.19 | 6.68 → 7.61 |
| Terraform | 6.40 → 6.69 | 7.12 → 7.19 |
| LangChain | 5.47 → 4.70 | 6.93 → 5.93 |
| Django | 7.38 → 6.92 | 8.58 → 7.93 |
| Next.js | 3.92 → 3.38 | 4.99 → 4.16 |
| TypeScript | 2.44 → 2.15 | 4.04 → 2.92 |
| Excalidraw | 1.11 → 1.26 | 1.99 → 1.60 |
| Redis | 3.50 → 3.04 | 4.01 → 3.24 |
| nlohmann/json | 3.41 → 2.99 | 3.47 → 3.05 |

On a busy Mac, the foreground Rust server queues the semantic point and hover on one request worker. A sample of the parallel version showed the range request blocked on trait resolution already running in the hover worker. The change can serialize warm requests on the same server. Go-based servers leave CPU capacity for other sessions. A preliminary three-worker TypeScript setting put the loaded VS Code median at 12.00 seconds. Giving native TypeScript half the cores recovered much of the loss. The final defaults favor the slowest requests. All three Go repositories and VS Code had slower loaded medians. See [scheduling and overrides](../../../../docs/CONFIGURATION.md).

A separate regression run of the [small Rust fixture](README.md) used the final build with 12 sessions, 24 CPU workers and four extra warm pairs. All 168 replies matched the single-session reference across hover, diagnostics, definitions and references. The slowest first hover was 12.48 seconds. This run is excluded from the repository comparison.

## What was measured

On 27 December 2026, 16 scripted agents ran in separate native MCP processes, each with a fresh Octocode home, in-memory store and real language server. The [16 declarations](repositories.mjs) span 12 [pinned repositories](../../local/README.md) with 171,854 tracked entries. Sessions targeting the same repository read the same exported snapshot. No model or agent reasoning time is included.

Each round started after MCP initialization, with LSP prewarm off. All agents asked for hover together. Once every first call finished, all repeated the same call together. Each timing includes the MCP round trip. Round time includes both barriers and excludes process cleanup. The 12 extra CPU workers, when enabled, ran throughout the timed calls. The one-minute host load at startup is recorded in the CSV. The scheduler uses this lagging sample at each foreground launch. Other host activity was uncontrolled.

Cold here means a fresh language server. Toolchain caches and the OS file cache were shared. In a separate first-use run on the original binary, nine cold replies were semantic, three Tokio calls timed out and four Go calls fell back to syntax. After dependency setup all 16 reference hovers succeeded. The paired results do not measure download time or claim to fix empty-cache startup.

[The comparator](compare.mjs) requires a real hover at the expected source line with the named symbol in the checked reference. It compares the entire hover, including markup and coordinates, for each corresponding request. Errors, syntax or text fallback, partial results and diagnostics at the anchor fail. The CSV also records whole-reply equality and diagnostic state separately. Some snapshots reported errors away from the anchor, notably in Python, Next.js, Excalidraw and the C++ header. This checks consistency with the reference and the selected declarations. It cannot establish the correctness of every inferred type or a clean project build.

The host had 12 logical CPUs and 32 GiB RAM on arm64 macOS 26.5.2. Tools included Node 26.4.0, rust-analyzer 1.99.0, gopls 0.24.0, Go 1.27.3, tsgo 7.0.0-dev.20260707.2, basedpyright 1.40.1 and Apple clangd 21.0.0. Both binaries were native development builds.

| Build | SHA-256 |
|---|---|
| Before | `f016053e6ffdc4cbb8ad58a99e61262e6556bc0ba354c0c8750db29758a61147` |
| After | `0caf028891f8c4ee0fe76fb349a25b5f7f26536d41e948095afb86a8748c2669` |

## Reproduce

Run from the repository root. Supply frozen native binary paths in `BEFORE` and `AFTER`. Check the installed revisions against the [fixture list](../../local/README.md) first. These commands read committed files and leave working copies untouched. The empty Git directories mark snapshot roots. Use a host with spare memory and CPU capacity. The loaded rounds can saturate a workstation.

```sh
set -eo pipefail
suite=packages/octocode-benchmark/results/lsp-latency
mkdir -p .octocode/tmp
out=$(mktemp -d "$PWD/.octocode/tmp/lsp-comparison.XXXXXX")
for repo in rust huge-go huge-ts go terraform langchain python nextjs typescript tsx c cpp
do
  mkdir -p "$out/repos/$repo/.git"
  git -C "packages/octocode-benchmark/local/repos/$repo" archive HEAD |
    tar -xf - -C "$out/repos/$repo"
done
run_hover_round() {
  node "$suite/run.mjs" "$1" --repos "$2" "$out/repos" > "$out/$3.json"
}
run_hover_round "$BEFORE" 0 setup
run_hover_round "$BEFORE" 0 reference
run_hover_round "$BEFORE" 0 before-natural
run_hover_round "$AFTER" 0 after-natural
run_hover_round "$AFTER" 12 after-a
run_hover_round "$BEFORE" 12 before-a
run_hover_round "$BEFORE" 12 before-b
run_hover_round "$AFTER" 12 after-b
node "$suite/compare.mjs" "$out/reference.json" \
  "$out"/{before-natural,after-natural,after-a,before-a,before-b,after-b}.json > "$out/results.csv"
```
