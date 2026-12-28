# Cold hover with 32 concurrent MCP clients

**With populated caches and shared servers, 315 of 320 first hovers and 320 of 320 repeats matched the serial reference.** Five Tokio calls timed out together in one extreme round. The baseline returned all 320 first hovers. No caller deadlines were changed.

- **Normal** — Both builds returned all 160 first answers and 160 repeats. Median round time rose 9.3% from 20.07 to 21.93 seconds. Median Kubernetes latency rose 2.24 seconds while Tokio fell 1.04 seconds.
- **Extreme** — First-call p95 fell 20.7% from 45.34 to 35.94 seconds. Median round time rose 6.1% from 33.95 to 36.01 seconds. All five Tokio timeouts recovered on retry. With 160 calls, p95 excludes the slowest eight.
- **C and C++** — Normal median first latency fell from 3.55 to 1.68 seconds for Redis and from 3.28 to 1.52 seconds for nlohmann/json. Both also improved by more than a second under extreme load.

The [Go prewarm check](#go-prewarm-check) improved from one to three correct dependency hovers across three policies. Background prewarm is disabled for the concurrent rounds, so these measure separate effects.

- **Isolated, extreme** — Median first latency fell from 26.44 to 22.20 seconds, but both builds missed five Tokio and three Kubernetes first hovers. The final build had four Tokio timeouts and four syntax fallbacks. The baseline had eight fallbacks. One Tokio call still timed out on repeat on each build.
- **Empty caches** — Both builds returned syntax on three Prometheus and two Terraform calls. All five matched on retry. The full round fell 18.2% from 77.48 to 63.37 seconds. A single pair includes variable network and host load.
- **Local Go mirror** — The final build returned 30/32 first hovers, up from 24. Only the two Terraform calls still needed a retry. All 32 repeats matched.
- **Cache reuse** — Reusing the newly populated caches returned 32/32 correct first hovers and 32/32 repeats in 24.24 seconds. This final-only round has no paired baseline.

Across the 13 comparable rounds per build, first matches rose from 395 to 396 out of 416. Repeats rose from 413 to 415. Including the final-only cache reuse check gives 428/448 first matches and 447/448 repeat matches. These totals describe this mix of cases. The baseline ran earlier, with different host loads. The timings do not establish a causal speedup.

## Before and after

Times are in seconds, including failed waits. Each arrow compares baseline → final. The two shared populated-cache rows combine five rounds per build. Percentiles use all calls in that group, with nearest rank for p95. Round time is the median wall time from dispatch to the last repeat. The other rows each compare a single pair.

| Setting | First matches | Repeat matches | First p50 | First p95 | Repeat p50 | Repeat p95 | Round |
|---|---:|---:|---:|---:|---:|---:|---:|
| Shared, normal | 160/160 → 160/160 | 160/160 → 160/160 | 7.07 → 7.38 | 17.71 → 18.48 | 0.40 → 0.57 | 2.69 → 2.29 | 20.07 → 21.93 |
| Shared, extreme | 160/160 → 155/160 | 160/160 → 160/160 | 9.15 → 8.96 | 45.34 → 35.94 | 0.28 → 0.41 | 2.58 → 1.11 | 33.95 → 36.01 |
| Isolated, extreme | 24/32 → 24/32 | 31/32 → 31/32 | 26.44 → 22.20 | 50.98 → 51.96 | 0.42 → 1.32 | 43.36 → 44.85 | 100.32 → 101.10 |
| Empty caches | 27/32 → 27/32 | 32/32 → 32/32 | 7.28 → 6.92 | 49.38 → 49.23 | 0.60 → 0.90 | 28.09 → 14.14 | 77.48 → 63.37 |
| Empty, local Go mirror | 24/32 → 30/32 | 30/32 → 32/32 | 10.85 → 7.70 | 50.48 → 49.25 | 2.73 → 0.59 | 49.04 → 11.99 | 99.52 → 61.25 |

## By repository

| Median first response | Shared, normal | Shared, extreme | Isolated, extreme | Empty caches | Empty, local Go mirror |
|---|---:|---:|---:|---:|---:|
| Tokio | 17.38 → 16.34 | 32.72 → 34.70 | 49.86 → 49.84 | 28.59 → 30.24 | 39.18 → 29.58 |
| Kubernetes | 16.24 → 18.48 | 19.40 → 22.49 | 50.98 → 51.96 | 19.87 → 27.16 | 50.40 → 28.75 |
| VS Code | 7.01 → 7.45 | 9.34 → 9.74 | 35.29 → 26.88 | 7.27 → 5.79 | 10.91 → 6.86 |
| Prometheus | 6.58 → 7.04 | 7.68 → 8.40 | 26.37 → 21.15 | 49.35 → 49.23 | 50.48 → 39.41 |
| Terraform | 6.53 → 7.13 | 7.43 → 8.39 | 25.73 → 22.20 | 49.39 → 49.23 | 50.37 → 49.25 |
| LangChain | 6.29 → 6.52 | 7.00 → 7.70 | 17.13 → 15.26 | 5.23 → 5.25 | 7.56 → 5.49 |
| Django | 7.93 → 8.25 | 9.16 → 9.66 | 18.85 → 16.24 | 7.27 → 6.92 | 9.41 → 7.70 |
| Next.js | 3.70 → 4.07 | 5.59 → 5.85 | 16.63 → 13.69 | 4.01 → 3.23 | 5.79 → 4.44 |
| TypeScript | 2.93 → 3.02 | 4.19 → 4.04 | 12.21 → 6.96 | 3.09 → 2.68 | 3.85 → 3.24 |
| Excalidraw | 2.03 → 2.09 | 2.08 → 2.19 | 5.56 → 3.17 | 1.71 → 1.91 | 2.40 → 1.81 |
| Redis | 3.55 → 1.68 | 3.61 → 1.86 | 8.03 → 2.69 | 3.52 → 1.39 | 3.75 → 1.50 |
| nlohmann/json | 3.28 → 1.52 | 3.36 → 1.60 | 5.66 → 2.41 | 3.49 → 1.21 | 3.87 → 1.24 |
| Lodash | 6.77 → 7.34 | 9.31 → 10.10 | 31.07 → 25.08 | 5.84 → 5.71 | 9.27 → 6.41 |

## All rounds

The [per-call CSV](burst-samples.csv) includes all 3,136 comparison calls in run order. Initial load is the one-minute load average. The names beginning with `old` identify the baseline, `new` the one-worker experiment, `three` the three-worker experiment and `final` the retained build. The `flags-empty` control used the baseline with a Go build flag.

| Round | Initial load | First matches | Repeat matches | First p50 | First p95 | Repeat p50 | Repeat p95 | Round time |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| old-normal | 14.27 | 32/32 | 32/32 | 6.85 | 16.90 | 0.46 | 2.31 | 19.56 |
| old-extreme | 17.93 | 32/32 | 32/32 | 9.16 | 32.73 | 0.24 | 0.84 | 33.95 |
| old-empty | 18.30 | 27/32 | 32/32 | 7.28 | 49.38 | 0.60 | 28.09 | 77.48 |
| flags-empty | 23.58 | 27/32 | 32/32 | 6.69 | 49.41 | 0.78 | 39.76 | 89.18 |
| old-isolated | 17.73 | 24/32 | 31/32 | 26.44 | 50.98 | 0.42 | 43.36 | 100.32 |
| new-normal | 23.52 | 32/32 | 32/32 | 6.64 | 25.54 | 0.34 | 0.82 | 26.47 |
| new-extreme | 28.83 | 27/32 | 32/32 | 9.75 | 49.21 | 0.65 | 5.55 | 54.78 |
| new-empty | 35.67 | 30/32 | 30/32 | 7.18 | 49.29 | 0.66 | 49.02 | 98.32 |
| new-mirror | 27.71 | 27/32 | 30/32 | 8.12 | 50.06 | 1.28 | 49.05 | 99.11 |
| old-mirror | 23.66 | 24/32 | 30/32 | 10.85 | 50.48 | 2.73 | 49.04 | 99.52 |
| old-extreme-b | 25.13 | 32/32 | 32/32 | 12.54 | 46.87 | 0.31 | 2.70 | 50.07 |
| new-extreme-b | 32.66 | 32/32 | 32/32 | 10.29 | 44.83 | 0.44 | 1.07 | 46.21 |
| new-normal-b | 40.18 | 32/32 | 32/32 | 7.45 | 21.02 | 0.76 | 2.59 | 24.68 |
| old-normal-b | 36.50 | 32/32 | 32/32 | 8.83 | 17.38 | 0.65 | 2.92 | 21.01 |
| new-isolated | 36.68 | 24/32 | 27/32 | 22.10 | 52.29 | 0.81 | 50.01 | 102.38 |
| three-normal | 26.96 | 32/32 | 32/32 | 7.00 | 17.07 | 0.50 | 1.70 | 19.59 |
| old-normal-c | 27.16 | 32/32 | 32/32 | 6.26 | 14.56 | 0.62 | 2.73 | 17.65 |
| three-extreme | 22.82 | 32/32 | 32/32 | 9.62 | 42.42 | 0.31 | 0.99 | 44.19 |
| old-extreme-c | 28.80 | 32/32 | 32/32 | 10.21 | 45.50 | 0.38 | 2.71 | 48.21 |
| three-extreme-b | 44.07 | 27/32 | 32/32 | 11.15 | 49.32 | 0.83 | 3.49 | 52.85 |
| three-normal-b | 48.51 | 32/32 | 32/32 | 7.22 | 20.78 | 0.56 | 2.45 | 23.33 |
| three-normal-c | 42.80 | 32/32 | 32/32 | 8.53 | 18.39 | 0.49 | 1.77 | 21.41 |
| three-extreme-c | 40.39 | 32/32 | 32/32 | 9.53 | 36.57 | 0.37 | 1.09 | 37.74 |
| three-isolated | 41.65 | 24/32 | 31/32 | 25.28 | 50.76 | 0.82 | 45.69 | 99.78 |
| three-empty | 69.98 | 27/32 | 30/32 | 8.21 | 49.28 | 0.74 | 49.03 | 98.34 |
| three-mirror | 33.26 | 27/32 | 32/32 | 9.59 | 49.58 | 0.82 | 41.32 | 90.90 |
| three-reuse | 23.65 | 32/32 | 32/32 | 9.15 | 44.88 | 0.63 | 1.29 | 46.50 |
| old-normal-d | 39.76 | 32/32 | 32/32 | 9.57 | 20.22 | 0.56 | 2.71 | 23.84 |
| three-normal-d | 40.20 | 32/32 | 32/32 | 5.54 | 17.54 | 0.18 | 0.59 | 18.15 |
| three-normal-e | 33.99 | 32/32 | 32/32 | 5.43 | 15.73 | 0.28 | 0.58 | 16.32 |
| old-normal-e | 30.28 | 32/32 | 32/32 | 5.46 | 17.48 | 0.19 | 2.59 | 20.07 |
| old-extreme-d | 27.12 | 32/32 | 32/32 | 6.93 | 24.96 | 0.22 | 2.58 | 27.61 |
| three-extreme-d | 27.91 | 32/32 | 32/32 | 6.65 | 23.97 | 0.27 | 0.71 | 25.27 |
| three-extreme-e | 28.07 | 32/32 | 32/32 | 7.03 | 23.67 | 0.26 | 0.60 | 24.40 |
| old-extreme-e | 34.99 | 32/32 | 32/32 | 8.65 | 26.80 | 0.20 | 2.56 | 29.45 |
| final-normal | 14.79 | 32/32 | 32/32 | 7.45 | 18.48 | 0.61 | 2.59 | 21.93 |
| final-extreme | 16.83 | 32/32 | 32/32 | 10.29 | 34.70 | 0.27 | 0.74 | 36.01 |
| final-extreme-b | 28.07 | 32/32 | 32/32 | 9.88 | 35.94 | 0.42 | 0.96 | 37.11 |
| final-normal-b | 36.15 | 32/32 | 32/32 | 7.35 | 21.80 | 0.58 | 3.42 | 26.21 |
| final-normal-c | 33.76 | 32/32 | 32/32 | 9.00 | 20.90 | 0.52 | 2.25 | 23.18 |
| final-extreme-c | 31.93 | 32/32 | 32/32 | 9.23 | 34.33 | 0.41 | 0.76 | 35.29 |
| final-extreme-d | 35.42 | 27/32 | 32/32 | 9.65 | 49.18 | 0.49 | 9.88 | 59.96 |
| final-normal-d | 37.99 | 32/32 | 32/32 | 7.29 | 16.39 | 0.50 | 2.29 | 19.61 |
| final-normal-e | 34.55 | 32/32 | 32/32 | 6.35 | 14.05 | 0.43 | 1.87 | 16.37 |
| final-extreme-e | 29.74 | 32/32 | 32/32 | 8.19 | 32.81 | 0.32 | 1.36 | 34.79 |
| final-empty | 36.15 | 27/32 | 32/32 | 6.92 | 49.23 | 0.90 | 14.14 | 63.37 |
| final-mirror | 29.20 | 30/32 | 32/32 | 7.70 | 49.25 | 0.59 | 11.99 | 61.25 |
| final-reuse | 28.10 | 32/32 | 32/32 | 8.98 | 22.09 | 0.51 | 2.03 | 24.24 |
| final-isolated | 30.19 | 24/32 | 31/32 | 22.20 | 51.96 | 1.32 | 44.85 | 101.10 |

## What changed

- The client checks for an existing initial file snapshot after acquiring the synchronization lock. Concurrent late registrations can share that baseline. A request that needs a fresh pre-read check must still capture current files.
- With background indexing explicitly off, clangd can start on the first open without an extra silent startup wait. Active indexing still drains.
- On macOS, foreground rust-analyzer keeps a single main request worker but retains server control of its separate Rayon pool. Both tested pool limits were dropped. The [configuration guide](../../../../docs/CONFIGURATION.md#language-servers-lsp-serversjson) explains the policy.
- An offline Go prewarm no longer takes the shared server slot when an explicitly configured module cache is known to be empty or cannot safely be checked. An explicit lookup keeps its configured proxy policy. A partially populated cache can still lack required modules.

### Go prewarm check

A separate MCP probe read a Go file and hovered over `cmp.Diff` with a new module cache and a local Go proxy. It verified that Go extracted `github.com/google/go-cmp` v0.7.0 and compared the full hover against the successful control with prewarm off.

| Policy | Baseline | Final |
|---|---|---|
| Off | Match | Match |
| Targeted | No module, no hover | Match |
| All | No module, no hover | Match |

The two failures reported `documentAnalysisErrors`. The 32-client benchmark disables prewarm and measures the separate cost of filling caches and indexing large projects.

## Method and limits

Thirty-two separate MCP processes each issued a different [hover](repositories.mjs) across 13 pinned repository snapshots. After the slowest first reply, each client repeated the same request once in the same session. A serial reference checked both responses at each anchor. The [comparator](compare.mjs) requires a matching full semantic hover, including content and coordinates. Timeouts, syntax fallbacks, partial replies and errors at the anchor count as misses. Diagnostic metadata elsewhere can differ. The CSV records whole-reply equality separately. This tests agreement on the selected declarations. It cannot establish correctness across the entire project.

Shared runs verified 13 workspace server sockets. Isolated runs used independent memory stores and temporary directories, so five Tokio clients indexed the same checkout separately. Reuse compatible servers in the same [trusted workspace](../../../octocode-native/README.md#warm-tool-server) when possible. Keep isolation across trust boundaries. If a timeout reports active work, retry once in the same session after progress. Inspect the source and report any remaining semantic gap.

Normal means no added CPU workers. Extreme adds 16 continuously computing workers. The shared 12-core Apple silicon Mac had 32 GiB RAM, Node 26.4.0 and unrelated builds running on 27–28 December 2026. Starting load varied. These are observations on one machine. The clients are scripted and measure protocol latency without model inference or billing.

Each empty round used a fresh `CARGO_HOME` and `GOMODCACHE` with the existing Go build cache and installed toolchains. Module caches grew to about 3.9 GiB. Mirror runs used the Go proxy files from `old-empty`. Checksum lookups and Cargo could still use the network. The reuse round used the caches from `final-empty` with Cargo offline and Go online.

### Builds and controls

| Native build | SHA-256 |
|---|---|
| Baseline from the [24-client benchmark](production.md) | `d0ea674ae7ba0586d7f06e983b774157a09fb81919f3e6e1aa13037e452eb7fd` |
| Single Rayon worker | `495c55baaeade7d2e37166bfea51d4c915489180b545775025323b11ba344ff4` |
| Three Rayon workers | `9d1b6945b7b9e70382086325060529fec1193078e135fb21b7cc6653aa6acf2e` |
| Final | `38a2cd8ddbf6ecbabeb74cf71e2d5cafafe7b3d4aba631de262c4ef0fb5dc6b7` |

The single-worker experiment missed five first Tokio hovers in a shared extreme round and all five isolated Tokio repeats. A three-worker pool also missed five first Tokio hovers in one shared extreme round. It returned 155/160 first matches versus 160/160 on the baseline. Median extreme round time rose from 33.95 to 37.74 seconds. The `flags-empty` experiment set gopls `initializationOptions.buildFlags` to `["-p=3"]`. It kept all five cold Go fallbacks and took 89.18 seconds versus 77.48 seconds. These experiments are excluded from the before-and-after totals.

## How to reproduce

Supply frozen native executables in `BEFORE` and `AFTER`. From the repository root run the [snapshot export loop](repositories.md#reproduce) with `javascript` added to the list. Verify all 13 [revisions](../../local/README.md) first. Use a Unix host with the language servers installed, populated toolchain caches, a short checkout path for sockets and room for multiple 4 GiB module caches. Keep rounds serial. Load workers run continuously through both batches.

```bash
unset CARGO_NET_OFFLINE GOPROXY
run_shared_round() {
  node "$suite/run.mjs" "$1" --burst "$2" "$out/repos" --pooled > "$out/$3.json"
}
run_empty_round() {
  mkdir "$out/$2-cargo" "$out/$2-gomod"
  CARGO_HOME="$out/$2-cargo" GOMODCACHE="$out/$2-gomod" run_shared_round "$1" 0 "$2"
}
node "$suite/run.mjs" "$BEFORE" --burst 0 "$out/repos" --reference > "$out/reference.json"
for label in old final
do
  bin=$BEFORE
  if [ "$label" = final ]; then bin=$AFTER; fi
  run_shared_round "$bin" 0 "$label-normal"
  run_shared_round "$bin" 16 "$label-extreme"
  node "$suite/run.mjs" "$bin" --burst 16 "$out/repos" > "$out/$label-isolated.json"
  run_empty_round "$bin" "$label-empty"
  mirror="$out/old-empty-gomod/cache/download"
  GOPROXY="file://$mirror" run_empty_round "$bin" "$label-mirror"
done
CARGO_NET_OFFLINE=true CARGO_HOME="$out/final-empty-cargo" \
  GOMODCACHE="$out/final-empty-gomod" run_shared_round "$AFTER" 0 final-reuse
node "$suite/compare.mjs" "$out/reference.json" "$out"/{old,final}-*.json > "$out/samples.csv"
node "$suite/go-prewarm.mjs" "$AFTER" "$out/repos" "$mirror" 1400
```

Repeat the populated shared rounds with distinct labels and alternate the order. The [prewarm probe](go-prewarm.mjs) exits nonzero on a missed dependency. Run it on the baseline too. The 1,400 ms lead simulates source reading between a file fetch and a hover. For targeted prewarm, the probe first activates LSP with a Python hover.
