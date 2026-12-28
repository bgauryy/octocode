# Cold hover with 24 concurrent MCP clients

Across eight final-build rounds, **185 of 192 first hovers (96.4%)** and **192 of 192 repeats** matched the reference. Four isolated Rust calls timed out under 16 extra CPU workers. Two Prometheus calls and one Terraform call returned syntax while their Go dependencies loaded. The eight rounds include different workloads and cache states, so these counts describe this test set.

With 24 MCP clients and 16 extra CPU workers, the final build returned all 24 first hovers through shared workspace servers. The full round took **26.84 seconds**, down from **29.53 seconds**. The same build with isolated servers required four Rust retries and took 68.96 seconds. Fresh Go dependency downloads still exceeded the first-call budget.

The shared-server round with no extra workers took 51.9% longer than the baseline. With 12 extra workers it took 9.2% longer, and with empty dependency caches it took 5.9% longer. These single-round differences include background load on the host.

## Shared workspace servers

Twenty-four separate MCP processes sent 24 different hover requests simultaneously against 13 repository snapshots. Each client repeated its request after the last first response. The production server path opened 13 workspace sockets. Four Tokio clients shared one rust-analyzer process. Background prewarm was off. No caller deadline was increased.

The [per-call CSV](production-samples.csv) includes all 1,056 comparison and control samples. Times are in seconds and include failed waits. P95 uses nearest rank. Load is the host’s one-minute load average, separate from the number of extra CPU workers. Each row represents one round. The word “normal” means zero added workers. This was a shared 12-core Mac (32 GiB, macOS arm64, Node 26.4.0, 27 December 2026) with other builds running. All the paired shared-server starts were above the scheduling threshold. These timings cannot isolate a change that only affects idle starts.

| Run | Load at start | Cold matches | Repeat matches | Cold p50 | Cold p95 | Repeat p50 | Repeat p95 | Round |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| old-normal-b | 28.77 | 24/24 | 24/24 | 7.03 | 26.02 | 0.53 | 1.61 | 28.57 |
| final-normal | 26.26 | 24/24 | 24/24 | 7.17 | 40.06 | 0.38 | 2.54 | 43.40 |
| old-load-b | 23.28 | 24/24 | 24/24 | 8.41 | 26.52 | 0.19 | 0.39 | 27.29 |
| final-load | 26.23 | 24/24 | 24/24 | 6.61 | 28.41 | 0.18 | 0.80 | 29.80 |
| old-empty | 25.00 | 23/24 | 24/24 | 7.21 | 47.80 | 0.75 | 1.87 | 89.45 |
| final-empty | 26.40 | 21/24 | 24/24 | 4.97 | 49.53 | 1.21 | 16.33 | 94.76 |
| old-extreme | 38.91 | 24/24 | 24/24 | 8.05 | 28.98 | 0.14 | 0.47 | 29.53 |
| final-extreme | 41.02 | 24/24 | 24/24 | 8.15 | 26.26 | 0.14 | 0.51 | 26.84 |
| final-reuse | 39.21 | 24/24 | 24/24 | 6.83 | 24.22 | 0.52 | 2.72 | 27.80 |

| Median first call (s) | No extra workers | 12 extra workers | Empty dependencies |
|---|---:|---:|---:|
| Tokio | 22.64 → 22.94 | 26.52 → 28.41 | 35.82 → 22.77 |
| Kubernetes | 26.47 → 40.44 | 20.61 → 21.96 | 23.02 → 18.69 |
| VS Code | 6.36 → 8.83 | 8.66 → 6.22 | 7.46 → 4.49 |
| Prometheus | 10.98 → 6.48 | 7.39 → 9.94 | 47.80 → 49.53 |
| Terraform | 10.13 → 6.75 | 8.54 → 9.80 | 49.77 → 49.31 |
| LangChain | 4.94 → 5.71 | 7.15 → 5.04 | 5.32 → 3.86 |
| Django | 7.71 → 7.60 | 8.41 → 7.03 | 6.95 → 5.41 |
| Next.js | 3.92 → 3.49 | 5.11 → 3.35 | 4.43 → 2.14 |
| TypeScript | 3.59 → 2.98 | 3.85 → 2.74 | 2.98 → 1.77 |
| Excalidraw | 2.17 → 2.06 | 1.93 → 1.52 | 1.53 → 1.23 |
| Redis | 3.76 → 3.48 | 3.42 → 3.24 | 3.60 → 3.14 |
| nlohmann/json | 3.68 → 3.12 | 3.29 → 3.30 | 3.40 → 2.99 |
| Lodash | 4.84 → 6.62 | 8.82 → 5.99 | 6.95 → 2.94 |

With 12 CPU workers the median first reply improved, but the last repeat arrived later. Kubernetes dominated the no-extra-worker round. Its two first calls took 40.06 and 40.82 seconds. The Rust foreground worker change cannot explain that delay.

Each fresh-cache run used a separate empty Cargo home and Go module cache. Network fetches were included. The Go build cache and toolchain installations remained available. On the final build both Prometheus calls returned full answers 65.86 seconds after the start. Terraform took 94.76 seconds. Its retry alone took 45.23 seconds. The full empty round was 5.31 seconds slower than the baseline. Downloads, concurrent disk work and background load varied, so the cause of that difference remains unproven.

The final reuse round kept the Cargo home and Go modules populated by the empty run, set `CARGO_NET_OFFLINE=true` and started new servers. All 24 first calls matched and the round took 27.80 seconds. This combines two changes and cannot attribute the gain to offline mode alone. Use offline Cargo only when dependencies are available. An unlocked project can resolve different versions offline.

## Isolated sessions

Each session used a separate memory store, temporary directory and language server. This forces repeated indexing of the same workspace. The first three runs used no extra workers. The last two added 16. The baseline started at a different load, so these are stress observations.

| Run | Load at start | Cold matches | Repeat matches | Cold p50 | Cold p95 | Repeat p50 | Repeat p95 | Round |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| control | 7.18 | 20/24 | 20/24 | 17.99 | 51.18 | 1.37 | 30.66 | 100.64 |
| final-burst | 11.11 | 24/24 | 24/24 | 14.09 | 46.80 | 0.25 | 0.68 | 47.70 |
| final-isolated | 22.79 | 24/24 | 24/24 | 12.17 | 43.80 | 0.26 | 0.77 | 44.98 |
| old-a | 32.84 | 18/24 | 23/24 | 23.32 | 51.03 | 0.43 | 49.03 | 101.41 |
| final-isolated-load | 33.72 | 20/24 | 24/24 | 12.05 | 49.26 | 0.60 | 13.42 | 68.96 |

The baseline control and final burst started below 12 on the one-minute load average. All four baseline Tokio hovers timed out twice. All four final cold hovers matched in 46.57–46.96 seconds. The load can change between the first measurement and a server launch. These runs do not record the scheduling decision of each server.

All four isolated Tokio calls in the final 16-worker trial reached the caller deadline while the server was still active. They returned matching hovers on the first retry, 60.93–68.96 seconds after the batch started. Use the same MCP session for the retry. When the trust boundary permits, keep the workspace, executable and temporary directory consistent so parallel agents can reuse the [warm server](../../../octocode-native/README.md#warm-tool-server). Unix clients with incompatible environments or sandboxes can fall back to separate servers. Windows clients run in process.

## Controls and excluded experiments

| Run | Load at start | Cold matches | Repeat matches | Cold p50 | Cold p95 | Repeat p50 | Repeat p95 | Round |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| old-normal | 22.34 | 24/24 | 24/24 | 6.33 | 18.79 | 0.31 | 1.02 | 19.81 |
| new-normal | 22.99 | 24/24 | 24/24 | 6.07 | 17.79 | 0.25 | 0.49 | 18.29 |
| new-load | 26.16 | 24/24 | 24/24 | 8.46 | 26.88 | 0.18 | 0.43 | 27.50 |
| old-load | 26.73 | 24/24 | 24/24 | 8.31 | 26.96 | 0.23 | 0.63 | 27.63 |
| new-empty | 21.92 | 21/24 | 24/24 | 9.34 | 49.52 | 0.45 | 1.30 | 83.12 |
| new-offline | 22.10 | 24/24 | 24/24 | 6.78 | 17.81 | 0.27 | 1.43 | 20.46 |
| children-empty | 22.59 | 17/24 | 23/24 | 10.16 | 49.51 | 1.17 | 7.67 | 98.55 |
| contended | 109.19 | 7/24 | 15/24 | 69.21 | 77.86 | 61.85 | 90.49 | 176.39 |

The first populated-cache pairs ran in the opposite order, before the fix for a missed CPU sample. The earlier candidate also ran with empty dependencies and with an explicitly offline populated Cargo cache. The offline probe kept Go online. The `children-empty` experiment allowed Go commands spawned by gopls to use all 12 cores. Four cold Tokio calls timed out and Terraform still returned syntax on repeat. The change was rejected. The `contended` baseline started at a load of 109 during unrelated builds, with no additional synthetic workers. It was unsuitable as a reference.

The [24 anchors](repositories.mjs) extend the [20-session benchmark](scale.md) with Tokio, VS Code, Prometheus and Django declarations. These are scripted protocol clients. No model inference time or billing is included.

| Native build | SHA-256 |
|---|---|
| Baseline (old, control, contended) | `dd3543787597f6e61b109a0ad0693f2da210557a5068c9a9cc63f7661f6821e3` |
| Intermediate (new) | `8fdf4e98fefda4a42eaa1ed9933a12b3326123ccbbb90b1475a204549ae16604` |
| Final and children experiment | `d0ea674ae7ba0586d7f06e983b774157a09fb81919f3e6e1aa13037e452eb7fd` |

## How to reproduce

Use frozen native executables in `BEFORE` and `AFTER`. Run the [snapshot preparation](repositories.md#reproduce) through the export loop, adding `javascript` to its list. Use the [pinned revisions](../../local/README.md) and populated toolchain caches. Run from the repository root. The empty rounds download dependencies into new directories and need several GiB of free disk space. Keep the Go build cache and installed toolchains available.

```bash
unset CARGO_NET_OFFLINE
run_pooled_round() {
  node "$suite/run.mjs" "$1" --stress "$2" "$out/repos" --pooled > "$out/$3.json"
}
run_empty_round() {
  mkdir "$out/$2-cargo" "$out/$2-gomod"
  CARGO_HOME="$out/$2-cargo" GOMODCACHE="$out/$2-gomod" run_pooled_round "$1" 0 "$2"
}
node "$suite/run.mjs" "$BEFORE" --stress 0 "$out/repos" --reference > "$out/reference.json"
run_pooled_round "$AFTER" 0 final-normal
run_pooled_round "$BEFORE" 0 old-normal-b
run_pooled_round "$BEFORE" 12 old-load-b
run_pooled_round "$AFTER" 12 final-load
run_empty_round "$BEFORE" old-empty
run_empty_round "$AFTER" final-empty
node "$suite/run.mjs" "$AFTER" --stress 0 "$out/repos" > "$out/final-isolated.json"
node "$suite/run.mjs" "$AFTER" --stress 16 "$out/repos" > "$out/final-isolated-load.json"
run_pooled_round "$AFTER" 16 final-extreme
run_pooled_round "$BEFORE" 16 old-extreme
CARGO_NET_OFFLINE=true CARGO_HOME="$out/final-empty-cargo" GOMODCACHE="$out/final-empty-gomod" \
  run_pooled_round "$AFTER" 0 final-reuse
node "$suite/compare.mjs" "$out/reference.json" \
  "$out"/{final-normal,old-normal-b,old-load-b,final-load,old-empty,final-empty,final-isolated,final-isolated-load,final-extreme,old-extreme,final-reuse}.json > "$out/results.csv"
```

To reproduce the isolated burst, start the same isolated zero-worker command on each binary when the one-minute load average is below the logical core count. Record both starting loads. The first control and final burst were separated in time.

`--reference` sends the requests sequentially. The comparator checks each named declaration and requires identical complete cold and repeat hovers from the reference. It rejects missing samples, changed anchors and overlapping batches. Each candidate row is scored against the full hover including markup and coordinates. The `exact` column compares the entire response including diagnostics. A syntax fallback, partial answer, anchor error or timeout always counts as a miss. The benchmark tests agreement with the reference on these declarations. It does not establish semantic correctness for arbitrary projects.

`--pooled` uses a private temporary directory on Unix, checks the number of workspace sockets and drains only those servers. Omit the flag to isolate each agent with a separate in-memory store. `ms` measures a single call. `endMs` measures time since the cold batch started, including the wait for other agents before the repeat. Earlier probes lack some timing and server fields. Empty cells mean unrecorded. The timer excludes MCP initialization and cleanup.
