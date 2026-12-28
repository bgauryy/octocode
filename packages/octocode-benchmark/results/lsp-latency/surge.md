# Cold hover with 40 concurrent MCP clients

**All 400 shared first hovers and all 400 repeats matched on both builds.** Under extreme CPU load with isolated servers, six Rust timeouts on repeat fell to zero. The candidate still returned syntax on all six isolated Tokio first calls. Whole-round latency remains open.

| What changed | Result |
|---|---|
| Shared, normal | Median round time rose 8.2% from 18.55 to 20.07 seconds. Rust was the last first response in four of five candidate rounds. |
| Shared, extreme | Median round time rose 0.8% from 28.87 to 29.09 seconds. First-call p95 rose from 33.23 to 38.96 seconds. |
| Isolated, extreme | First-call p50 fell 14.9% from 25.56 to 21.74 seconds. Both builds missed six Tokio and four Kubernetes first hovers. All ten recovered on the candidate. The baseline recovered only the four Kubernetes hovers. |

For parallel lookups in a trusted workspace, use a [shared workspace server](../../../octocode-native/README.md#warm-tool-server) where permitted. Preserve isolation across trust boundaries. When the server reports active indexing, keep the same session open and retry after progress. A syntax fallback leaves the semantic claim unverified.

## Before and after

Times are in seconds and include failed waits. Each arrow compares baseline → candidate. First and repeat percentiles pool calls in each condition and use nearest rank for p95. Round time is the median wall time from sending the first batch to the last repeat.

| Setting | First matches | Repeat matches | First p50 | First p95 | Repeat p50 | Repeat p95 | Round |
|---|---:|---:|---:|---:|---:|---:|---:|
| Shared, normal | 200/200 → 200/200 | 200/200 → 200/200 | 6.61 → 7.05 | 18.68 → 19.29 | 0.37 → 0.42 | 0.86 → 1.43 | 18.55 → 20.07 |
| Shared, extreme | 200/200 → 200/200 | 200/200 → 200/200 | 7.84 → 8.28 | 33.23 → 38.96 | 0.24 → 0.37 | 0.73 → 1.19 | 28.87 → 29.09 |
| Isolated, extreme | 30/40 → 30/40 | 34/40 → 40/40 | 25.56 → 21.74 | 53.19 → 51.55 | 1.32 → 0.92 | 49.58 → 34.28 | 102.87 → 100.73 |

## By repository

| Median first response | Shared, normal | Shared, extreme | Isolated, extreme |
|---|---:|---:|---:|
| Tokio | 17.61 → 18.67 | 28.13 → 28.37 | 52.38 → 50.37 |
| Kubernetes | 14.77 → 15.55 | 18.15 → 18.04 | 53.19 → 51.56 |
| VS Code | 6.70 → 7.53 | 8.46 → 8.19 | 40.11 → 24.68 |
| Prometheus | 6.12 → 6.49 | 6.79 → 7.11 | 24.20 → 20.12 |
| Terraform | 6.39 → 6.50 | 7.33 → 7.23 | 26.60 → 22.47 |
| LangChain | 5.72 → 5.95 | 7.22 → 6.91 | 17.84 → 15.22 |
| Django | 7.76 → 8.48 | 9.62 → 9.21 | 18.55 → 15.63 |
| Next.js | 4.11 → 4.07 | 5.05 → 4.00 | 14.02 → 12.54 |
| TypeScript | 3.23 → 3.02 | 3.35 → 2.75 | 9.48 → 8.11 |
| Excalidraw | 2.26 → 1.86 | 2.15 → 1.69 | 3.93 → 4.56 |
| Redis | 1.82 → 1.57 | 1.57 → 1.41 | 3.28 → 4.16 |
| nlohmann/json | 1.57 → 1.41 | 1.51 → 1.30 | 2.63 → 3.23 |
| Lodash | 6.51 → 7.12 | 8.73 → 8.39 | 29.27 → 24.05 |

## All rounds

The [per-call CSV](surge-samples.csv) includes all 2,400 comparison calls in run order. Initial load is the one-minute load average. Labels beginning with `old` identify the baseline and `final` the candidate. The `control` and `trial` labels refer to the separate Go experiment below.

| Round | Initial load | First matches | Repeat matches | First p50 | First p95 | Repeat p50 | Repeat p95 | Round time |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| old-normal-a | 17.92 | 40/40 | 40/40 | 5.92 | 17.61 | 0.21 | 0.89 | 18.55 |
| old-extreme-a | 16.01 | 40/40 | 40/40 | 8.46 | 28.13 | 0.20 | 0.61 | 28.87 |
| old-isolated | 20.59 | 30/40 | 34/40 | 25.56 | 53.19 | 1.32 | 49.58 | 102.87 |
| final-normal-a | 20.80 | 40/40 | 40/40 | 7.38 | 20.88 | 0.33 | 0.98 | 21.98 |
| final-extreme-a | 22.75 | 40/40 | 40/40 | 9.44 | 38.96 | 0.67 | 1.48 | 40.55 |
| final-extreme-b | 31.90 | 40/40 | 40/40 | 9.85 | 40.27 | 0.41 | 0.99 | 41.80 |
| old-extreme-b | 36.49 | 40/40 | 40/40 | 8.79 | 33.87 | 0.32 | 0.86 | 34.98 |
| final-normal-b | 39.02 | 40/40 | 40/40 | 6.50 | 18.67 | 0.69 | 1.24 | 20.32 |
| old-normal-b | 34.56 | 40/40 | 40/40 | 7.61 | 18.68 | 0.26 | 0.60 | 19.32 |
| old-normal-c | 32.35 | 40/40 | 40/40 | 6.60 | 16.23 | 0.42 | 0.68 | 16.97 |
| final-normal-c | 28.77 | 40/40 | 40/40 | 7.52 | 15.56 | 0.77 | 2.38 | 18.95 |
| old-extreme-c | 29.76 | 40/40 | 40/40 | 9.83 | 33.23 | 0.27 | 0.65 | 34.30 |
| final-extreme-c | 32.45 | 40/40 | 40/40 | 8.19 | 25.42 | 0.48 | 0.84 | 26.26 |
| final-isolated | 35.00 | 30/40 | 40/40 | 21.74 | 51.55 | 0.92 | 34.28 | 100.73 |
| final-normal-d | 2.92 | 40/40 | 40/40 | 6.20 | 19.29 | 0.22 | 0.67 | 20.07 |
| old-normal-d | 9.96 | 40/40 | 40/40 | 5.43 | 16.77 | 0.31 | 0.73 | 17.64 |
| old-normal-e | 12.70 | 40/40 | 40/40 | 7.21 | 19.93 | 0.46 | 1.10 | 21.17 |
| final-normal-e | 19.62 | 40/40 | 40/40 | 7.47 | 17.53 | 0.36 | 0.56 | 18.13 |
| final-extreme-d | 19.73 | 40/40 | 40/40 | 7.14 | 28.37 | 0.35 | 0.64 | 29.09 |
| old-extreme-d | 23.36 | 40/40 | 40/40 | 5.84 | 19.37 | 0.24 | 0.58 | 20.02 |
| old-extreme-e | 25.78 | 40/40 | 40/40 | 5.50 | 21.17 | 0.21 | 0.57 | 21.78 |
| final-extreme-e | 25.59 | 40/40 | 40/40 | 6.36 | 20.94 | 0.20 | 0.58 | 21.83 |
| trial-normal | 23.40 | 40/40 | 40/40 | 5.16 | 12.25 | 0.45 | 1.30 | 13.95 |
| trial-extreme | 23.95 | 40/40 | 40/40 | 5.50 | 21.15 | 0.25 | 0.55 | 21.85 |
| control-extreme | 24.71 | 40/40 | 40/40 | 5.73 | 21.83 | 0.25 | 0.59 | 22.50 |
| control-normal | 27.88 | 40/40 | 40/40 | 4.88 | 12.89 | 0.22 | 0.55 | 13.52 |
| control-normal-b | 24.22 | 40/40 | 40/40 | 4.92 | 13.96 | 0.32 | 0.79 | 14.84 |
| trial-normal-b | 23.95 | 40/40 | 40/40 | 4.96 | 16.15 | 0.41 | 0.61 | 16.95 |
| control-extreme-b | 21.47 | 40/40 | 40/40 | 6.80 | 21.66 | 0.27 | 0.57 | 22.34 |
| trial-extreme-b | 23.18 | 40/40 | 40/40 | 5.97 | 21.75 | 0.22 | 0.56 | 22.43 |

## Changes under test

- The Rust client claims the optional semantic-token hint and queues it under one lock, then releases the lock before waiting. A competing hover cannot overtake the hint between those two steps. When the queue is full or the request budget is spent, the client skips the hint. The real request alone supplies evidence.
- Hovers skip saved-symbol readiness probes and response collection. Only eligible outlines, workspace symbols and definitions use that cache.
- Fingerprinting reuses the path and stamp allocations and avoids redundant pruning work for identical roots. Tests compare the digest with the previous encoding, including prefix paths, Unicode and duplicate entries.

The ordering regression reproduced in a controlled test before the fix. The timing comparison also includes the cache and fingerprint changes. It cannot isolate the contribution of each change. Rust worker counts, deadlines, dependencies and diagnostics stayed in place. Turning off Cargo auto-reload in a separate diagnostic run returned zero valid first hovers on the six Tokio requests. That setting was rejected.

## Method

Forty separate MCP processes called `lspSearch` on 40 distinct [declarations](repositories.mjs) in 13 exported repositories. The `--surge` workload extends `--burst` with eight requests. Six clients targeted Tokio and four targeted Kubernetes. All clients sent one cold hover at the same time. Once the slowest finished, all clients repeated the request exactly once in the same session. Wall time includes both batches, excluding MCP initialization and teardown.

A separate serial baseline verified each declaration and required identical first and repeat hovers. The [comparator](compare.mjs) checks full hover equality, including markup and coordinates. A timeout, syntax fallback, partial answer or error at the anchor counts as a miss. The CSV separately records exact whole-response equality because diagnostics elsewhere can vary. These are scripted protocol clients. No language model ran in these rounds.

The shared runs used 13 workspace server sockets. Isolated clients had private temporary directories and memory stores. All used populated dependency caches with background prewarm off. Normal added no CPU workers. Extreme added 16 continuous CPU workers on the same 12-core Apple silicon Mac with 32 GiB RAM and Node 26.4.0. All measurements used the same 13 [revisions](../../local/README.md). No source edits in the original checkouts entered the snapshots.

Rounds A–C and the isolated pair ran first. Rounds D–E followed after a break on the same machine on 28 December 2026, starting at a lower load. Median comparisons include all five shared rounds per build per load. The isolated pair ran once. The host also ran unrelated work, so timing differences are observations on this machine.

| Frozen native build | SHA-256 |
|---|---|
| Baseline from the [32-client run](burst.md) | `38a2cd8ddbf6ecbabeb74cf71e2d5cafafe7b3d4aba631de262c4ef0fb5dc6b7` |
| Candidate | `e088d0f8899635b69a519910e17ad3cbd20e58dd0bb717dd8ec4aaf133714f19` |

## Go worker experiment

Eight additional candidate runs used a private home configuration with the same `gopls serve` command. The `.go` server entry set `env.GOMAXPROCS` to `"6"` for the control and `"4"` for the trial. The driver wrote the entry to each shared home before starting MCP. All 640 calls matched. The normal rounds took 13.52 and 14.84 seconds with six workers versus 13.95 and 16.95 with four. Under extreme load the trial was faster in one round and slower in the other. We kept the existing [scheduling defaults](../../../../docs/CONFIGURATION.md#language-servers-lsp-serversjson). The experiment is excluded from the build comparison.

## How to reproduce

Use the [snapshot export](repositories.md#reproduce) through the archive loop with `javascript` added. Check the [pinned commits](../../local/README.md) first. Use a Unix host with enough memory to run 40 MCP clients, the language servers on PATH and populated toolchain caches. Set `BEFORE` and `AFTER` to frozen native executables. Run from the repository root.

```bash
unset CARGO_NET_OFFLINE GOPROXY
node "$suite/run.mjs" "$BEFORE" --surge 0 "$out/repos" --reference > "$out/reference.json"
run_surge() {
  local label=$1 bin=$2 workers=$3
  shift 3
  node "$suite/run.mjs" "$bin" --surge "$workers" "$out/repos" "$@" > "$out/$label.json"
}
run_surge old-normal-a "$BEFORE" 0 --pooled
run_surge old-extreme-a "$BEFORE" 16 --pooled
run_surge old-isolated "$BEFORE" 16
run_surge final-normal-a "$AFTER" 0 --pooled
run_surge final-extreme-a "$AFTER" 16 --pooled
run_surge final-isolated "$AFTER" 16
node "$suite/compare.mjs" "$out/reference.json" "$out"/{old,final}-*.json > "$out/samples.csv"
```

Run one round at a time. Repeat the pooled runs with distinct suffixes in both orders before comparing. The [32-client comparison](burst.md) covers fresh caches, proxy behavior and the [Go prewarm check](go-prewarm.mjs).
