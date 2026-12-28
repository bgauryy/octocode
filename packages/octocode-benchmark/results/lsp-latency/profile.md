# Cold hover with 48 concurrent MCP clients

**All 384 shared hovers matched on the final build.** Normal-load rounds were faster in both pairs. Extreme round time rose 2.2%, despite lower Octocode CPU and faster first-call p95. Isolated first matches fell from 36 to 34 of 48, and repeat matches fell from 41 to 37. One baseline stall heavily affected the normal-load result. Measurements are from 28 December 2026.

| Shared G–H medians | Normal | Extreme |
|---|---:|---:|
| Both batches, seconds | 62.50 → 30.97 | 37.86 → 38.68 |
| Octocode CPU, seconds | 23.09 → 20.48 | 21.71 → 19.70 |
| Full process tree CPU, seconds | 112.61 → 96.72 | 111.25 → 110.25 |
| Peak summed RSS, GiB | 8.23 → 10.27 | 10.10 → 9.81 |
| Result bytes per round | 66,822.5 → 70,720.5 | 70,515.5 → 70,438 |

Each condition used two shared pairs in opposite orders. In normal G, the baseline took 93.16 seconds with seven Tokio timeouts and four Kubernetes syntax fallbacks on first calls. A process sample caught Kubernetes `go list` still running after 70 seconds. The final build took 33.00 seconds. Normal H had no misses and took 31.83 → 28.95 seconds. Extra bytes include successful answers where the baseline returned errors. With two observations the median is their midpoint. Neither the size of the timing gain nor the RSS difference should be generalized.

Both builds matched all extreme shared hovers. The final build won G and lost H. Rust was last in each extreme round. First p95 fell from 37.95 to 36.17 seconds, but repeat p95 rose from 1.54 to 2.37 seconds. The slowest client in each batch sets the round time.

Use one session or a [shared server](../../../octocode-native/README.md#warm-tool-server) for compatible work in a trusted workspace. Preserve isolation across trust boundaries.

With independent servers the final build returned syntax on seven Tokio and four Kubernetes first calls. Three VS Code first hovers timed out and recovered. The seven Tokio and four Kubernetes retries timed out. Octocode cannot share captures across independent server instances. This was one isolated pair with different starting loads (14.29 and 38.32), run far apart. The observed regression remains unresolved.

## Before and after

Times are in seconds and include failed waits. Each arrow compares baseline → candidate. These tables use G–H and one isolated comparison. First and repeat percentiles pool calls in each condition and use nearest rank for p95. Round time is the median wall time from sending the first batch to the last repeat.

| Setting | First matches | Repeat matches | First p50 | First p95 | Repeat p50 | Repeat p95 | Round |
|---|---:|---:|---:|---:|---:|---:|---:|
| Shared, normal | 85/96 → 96/96 | 96/96 → 96/96 | 9.92 → 6.72 | 49.59 → 27.72 | 0.69 → 0.33 | 4.44 → 3.89 | 62.50 → 30.97 |
| Shared, extreme | 96/96 → 96/96 | 96/96 → 96/96 | 9.44 → 9.12 | 37.95 → 36.17 | 0.51 → 0.57 | 1.54 → 2.37 | 37.86 → 38.68 |
| Isolated, extreme | 36/48 → 34/48 | 41/48 → 37/48 | 30.33 → 32.57 | 55.27 → 58.97 | 4.39 → 3.42 | 49.11 → 49.36 | 105.43 → 109.76 |

## By repository

| Median first response | Shared, normal | Shared, extreme | Isolated, extreme |
|---|---:|---:|---:|
| Tokio | 39.69 → 23.82 | 35.89 → 36.15 | 53.43 → 51.55 |
| Kubernetes | 36.60 → 26.95 | 25.76 → 28.24 | 55.39 → 59.36 |
| VS Code | 9.75 → 6.73 | 8.40 → 9.15 | 53.62 → 51.12 |
| Prometheus | 11.89 → 7.82 | 8.31 → 8.61 | 30.29 → 30.86 |
| Terraform | 12.02 → 8.23 | 8.49 → 8.46 | 30.38 → 33.63 |
| LangChain | 7.71 → 6.00 | 6.38 → 7.65 | 20.93 → 21.64 |
| Django | 10.94 → 7.20 | 10.85 → 10.31 | 19.29 → 19.56 |
| Next.js | 5.80 → 3.33 | 4.88 → 5.76 | 15.65 → 15.85 |
| TypeScript | 3.56 → 2.56 | 3.76 → 4.23 | 11.46 → 9.57 |
| Excalidraw | 2.29 → 1.62 | 2.21 → 2.48 | 5.72 → 5.76 |
| Redis | 1.85 → 1.23 | 1.78 → 2.03 | 3.82 → 4.56 |
| nlohmann/json | 1.79 → 1.23 | 1.62 → 1.99 | 3.03 → 3.78 |
| Lodash | 9.19 → 6.81 | 8.90 → 9.34 | 37.81 → 41.19 |

## Which hovers need a retry?

For an unchanged source and a hover-only question, keep a complete semantic answer. Retry an unresolved lookup once in the same session after progress when the server reports indexing or a retryable timeout with continuing activity. Read the source while waiting. An idle timeout or a generic retry hint alone does not establish activity. A syntax fallback never confirms the type. For diagnostics, request diagnostics explicitly.

We replayed the first reply for **2,160 lookups in 45 rounds** across all builds and conditions. The [comparator](compare.mjs) assigns `retrySignal` from the first reply alone. It checks `partialReasons` for `languageServerIndexing`, or a retryable timeout with the [transport’s explicit busy message](../../../octocode-native/crates/lsp/src/transport/connection.rs). This last check is specific to the measured builds. The reference and second answer are used only for scoring.

| First reply | Lookups | Repeats selected | Verified initially | Verified after one repeat |
|---|---:|---:|---:|---:|
| No retry signal | 2,074 | 0 | 2,074 | 2,074 |
| Indexing | 59 | 59 | 0 | 24 |
| Busy timeout | 27 | 27 | 0 | 27 |
| Total | 2,160 | 86 | 2,074 | 2,125 |

The replay retained the same 2,125 successful hovers as repeating every call, with 35 still unresolved. Calls fell from 4,320 to 2,246 (48.0% fewer). Compact result bytes fell from 3,090,031 to 1,614,056 (47.8% fewer). Across the shared rounds 25 of 25 retries recovered. In isolated rounds 26 of 61 recovered. These counts describe lookups, including repeated anchors on one host. They are not independent experiments.

**The boundary is the requested evidence.** All 2,074 skipped hovers matched on repeat, but 196 full replies changed in diagnostic metadata. In 149 cases the repeat revealed document errors away from the anchor. Skipping a repeat would miss that information. The replay cannot predict live latency, CPU, cost or the effect of changing the load on other requests. The live benchmark still repeats every query and counts every failed wait.

To check the calculation, group the CSV by `label` and `i`. Always include the cold row. Include the repeat only for `indexing` or `busyTimeout`. Sum `resultBytes` on the included rows and count each group with at least one `ok` once.

## Intermediate build with cancellation guard

D–F compare the same baseline with the intermediate build before moving the queue to the client. This build passed the hover checks but failed the repository memory rule because the pending queue was global. The queue now lives on the owning client.

| Setting | First matches | Repeat matches | First p50 | First p95 | Repeat p50 | Repeat p95 | Round |
|---|---:|---:|---:|---:|---:|---:|---:|
| Shared, normal | 144/144 → 144/144 | 144/144 → 144/144 | 5.29 → 5.63 | 13.45 → 17.34 | 0.45 → 0.35 | 2.03 → 1.54 | 15.67 → 16.17 |
| Shared, extreme | 144/144 → 144/144 | 144/144 → 144/144 | 6.58 → 8.16 | 25.72 → 32.88 | 0.39 → 0.27 | 0.99 → 0.87 | 26.71 → 34.10 |
| Isolated, extreme | 36/48 → 37/48 | 41/48 → 43/48 | 30.33 → 25.16 | 55.27 → 55.60 | 4.39 → 1.26 | 49.11 → 49.03 | 105.43 → 104.79 |

## Cargo cache experiment

These paired runs compare online → offline resolution on the same intermediate binary with shared language servers. Each setting ran twice per load in opposite orders. The offline runs set `CARGO_NET_OFFLINE=true`. No other environment override changed. In the first extreme pair the initial load exceeded 130. Seven Tokio first calls timed out under each setting. All recovered on repeat. The system and network were shared, so timing differences can include noise.

| Setting | First matches | Repeat matches | First p50 | First p95 | Repeat p50 | Repeat p95 | Round |
|---|---:|---:|---:|---:|---:|---:|---:|
| Normal | 96/96 → 96/96 | 96/96 → 96/96 | 7.43 → 7.31 | 24.41 → 22.30 | 0.74 → 0.61 | 2.21 → 2.80 | 31.46 → 31.82 |
| Extreme | 89/96 → 89/96 | 96/96 → 96/96 | 10.86 → 9.18 | 49.44 → 49.60 | 0.58 → 0.49 | 2.90 → 10.41 | 44.28 → 49.63 |

## Earlier runs before the cancellation guard

Rounds A–C used the watcher batching change without the cancellation guard. The earlier isolated candidate overlapped a focused test build. These measurements are excluded from the final comparison. All three comparisons use the same isolated baseline.

| Setting | First matches | Repeat matches | First p50 | First p95 | Repeat p50 | Repeat p95 | Round |
|---|---:|---:|---:|---:|---:|---:|---:|
| Shared, normal | 144/144 → 144/144 | 144/144 → 144/144 | 5.65 → 5.69 | 16.35 → 13.64 | 0.51 → 0.53 | 2.25 → 1.39 | 15.00 → 15.61 |
| Shared, extreme | 144/144 → 144/144 | 144/144 → 144/144 | 7.15 → 7.50 | 27.61 → 26.94 | 0.31 → 0.27 | 1.64 → 0.60 | 29.41 → 27.57 |
| Isolated, extreme | 36/48 → 36/48 | 41/48 → 47/48 | 30.33 → 28.72 | 55.27 → 58.30 | 4.39 → 1.64 | 49.11 → 46.78 | 105.43 → 107.62 |

## All rounds

The [per-call CSV](profile-samples.csv) includes all 4,320 comparison calls in run order. Initial load is the one-minute load average. The `base` and `client` labels denote the baseline and final client-owned queue. The isolated baseline uses `old-isolated`. Labels beginning with `old` also identify the baseline. For `final` labels, A–C and `final-isolated` denote the first candidate. D–F, `final-isolated-fix` and `final-offline` use the intermediate build with the cancellation guard. The separate `cache` pairs also use that intermediate build. Offline measurements are excluded from the default comparison.

| Round | Initial load | First matches | Repeat matches | First p50 | First p95 | Repeat p50 | Repeat p95 | Round time |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| old-isolated | 14.29 | 36/48 | 41/48 | 30.33 | 55.27 | 4.39 | 49.11 | 105.43 |
| old-normal-a | 78.83 | 48/48 | 48/48 | 8.80 | 21.71 | 0.35 | 2.52 | 25.48 |
| old-extreme-a | 63.35 | 48/48 | 48/48 | 9.61 | 47.69 | 0.30 | 1.76 | 49.71 |
| final-normal-a | 18.06 | 48/48 | 48/48 | 5.69 | 12.70 | 0.54 | 2.16 | 15.81 |
| final-extreme-a | 16.24 | 48/48 | 48/48 | 7.31 | 26.75 | 0.25 | 0.62 | 27.57 |
| final-extreme-b | 26.45 | 48/48 | 48/48 | 6.42 | 25.12 | 0.31 | 0.58 | 25.70 |
| old-extreme-b | 27.20 | 48/48 | 48/48 | 6.58 | 26.24 | 0.22 | 0.73 | 27.49 |
| final-normal-b | 26.65 | 48/48 | 48/48 | 5.13 | 14.72 | 0.53 | 0.74 | 15.61 |
| old-normal-b | 26.79 | 48/48 | 48/48 | 5.50 | 12.22 | 0.70 | 2.18 | 15.00 |
| old-normal-c | 22.88 | 48/48 | 48/48 | 5.16 | 11.84 | 0.58 | 2.25 | 14.69 |
| final-normal-c | 23.96 | 48/48 | 48/48 | 6.12 | 13.00 | 0.46 | 1.58 | 14.92 |
| old-extreme-c | 31.98 | 48/48 | 48/48 | 6.91 | 27.57 | 0.32 | 1.64 | 29.41 |
| final-extreme-c | 32.21 | 48/48 | 48/48 | 8.33 | 27.36 | 0.21 | 0.63 | 28.21 |
| final-isolated | 35.11 | 36/48 | 47/48 | 28.72 | 58.30 | 1.64 | 46.78 | 107.62 |
| old-normal-d | 20.33 | 48/48 | 48/48 | 5.41 | 12.53 | 0.58 | 2.11 | 15.67 |
| final-normal-d | 18.51 | 48/48 | 48/48 | 4.43 | 11.56 | 0.46 | 2.08 | 14.28 |
| final-extreme-d | 18.77 | 48/48 | 48/48 | 6.66 | 27.44 | 0.19 | 0.56 | 28.09 |
| old-extreme-d | 26.57 | 48/48 | 48/48 | 6.15 | 25.53 | 0.36 | 0.75 | 26.45 |
| old-extreme-e | 32.51 | 48/48 | 48/48 | 7.20 | 25.69 | 0.33 | 0.71 | 26.71 |
| final-extreme-e | 45.65 | 48/48 | 48/48 | 7.59 | 38.98 | 0.26 | 0.67 | 39.84 |
| final-normal-e | 37.44 | 48/48 | 48/48 | 7.61 | 19.12 | 0.27 | 0.57 | 19.75 |
| old-normal-e | 31.23 | 48/48 | 48/48 | 5.31 | 15.91 | 0.37 | 0.67 | 16.74 |
| final-normal-f | 27.72 | 48/48 | 48/48 | 5.57 | 13.40 | 0.51 | 1.88 | 16.17 |
| old-normal-f | 24.78 | 48/48 | 48/48 | 4.84 | 12.33 | 0.51 | 2.16 | 14.98 |
| old-extreme-f | 30.77 | 48/48 | 48/48 | 7.69 | 34.13 | 0.42 | 1.31 | 35.81 |
| final-extreme-f | 30.01 | 48/48 | 48/48 | 9.50 | 32.04 | 0.38 | 1.21 | 34.10 |
| final-isolated-fix | 30.63 | 37/48 | 43/48 | 25.16 | 55.60 | 1.26 | 49.03 | 104.79 |
| final-offline | 72.07 | 36/48 | 37/48 | 30.80 | 56.80 | 3.95 | 49.78 | 109.49 |
| cache-extreme-online | 132.36 | 41/48 | 48/48 | 12.88 | 49.44 | 0.78 | 3.30 | 52.77 |
| cache-extreme-local | 143.43 | 41/48 | 48/48 | 14.75 | 49.60 | 0.70 | 10.62 | 60.51 |
| cache-normal-local | 130.50 | 48/48 | 48/48 | 8.65 | 41.29 | 0.60 | 3.57 | 44.88 |
| cache-normal-online | 123.90 | 48/48 | 48/48 | 9.54 | 39.55 | 0.83 | 2.38 | 42.12 |
| cache-normal-online2 | 123.37 | 48/48 | 48/48 | 7.25 | 17.71 | 0.54 | 2.21 | 20.81 |
| cache-normal-local2 | 96.74 | 48/48 | 48/48 | 6.19 | 16.04 | 0.62 | 1.87 | 18.76 |
| cache-extreme-local2 | 78.84 | 48/48 | 48/48 | 8.33 | 37.66 | 0.41 | 0.66 | 38.75 |
| cache-extreme-online2 | 63.71 | 48/48 | 48/48 | 9.14 | 34.12 | 0.29 | 0.91 | 35.78 |
| base-normal-g | 32.04 | 37/48 | 48/48 | 12.23 | 49.89 | 0.75 | 42.27 | 93.16 |
| client-normal-g | 36.80 | 48/48 | 48/48 | 8.89 | 28.10 | 0.40 | 4.09 | 33.00 |
| client-extreme-g | 33.97 | 48/48 | 48/48 | 11.09 | 36.04 | 0.81 | 2.71 | 38.86 |
| base-extreme-g | 54.48 | 48/48 | 48/48 | 9.56 | 37.95 | 0.52 | 1.33 | 40.14 |
| base-extreme-h | 49.73 | 48/48 | 48/48 | 7.36 | 33.56 | 0.50 | 1.62 | 35.59 |
| client-extreme-h | 47.05 | 48/48 | 48/48 | 7.21 | 36.17 | 0.56 | 2.31 | 38.50 |
| client-normal-h | 45.48 | 48/48 | 48/48 | 6.52 | 27.70 | 0.33 | 1.22 | 28.95 |
| base-normal-h | 41.21 | 48/48 | 48/48 | 7.07 | 29.77 | 0.46 | 1.62 | 31.83 |
| client-isolated | 38.32 | 34/48 | 37/48 | 32.57 | 58.97 | 3.42 | 49.36 | 109.76 |

## What the client does

On a cold native semantic request, Octocode finds the project and server, acquires a lease and waits for workspace readiness. It opens the file, synchronizes watched changes where registered, and sends the position query. For an eligible macOS Rust launch it first queues one optional semantic-token range. Only the actual hover supplies the answer. On timeout, syntax can still locate a declaration. Check `partialReasons` and `lsp.level` before treating a result as semantic. Keep the session open, read source while indexing continues and retry once after progress. See [server lifecycle](../../../octocode-native/docs/engine/LSP_SERVER_LIFECYCLE.md#readiness-and-diagnostics).

The candidate lets readers queued on the same client with identical walk inputs share a fresh watched-file snapshot. Admission closes under the synchronization lock before the first filesystem read. Each participant discards earlier observations. Waiters receive the capture after notification and commit. A waiting leader that drops out can be replaced. If a file event has entered the writer queue and the client cannot commit its snapshot, the corrected build retires the connection. The [cancellation test](../../../octocode-native/crates/lsp/src/client/tests/protocol.rs) blocks a write after the first byte and verifies that an uncertain server is never reused. The [regression test](../../../octocode-native/crates/tool-lsp/src/lsp_search/tests/watching_server.rs) observed three walks before and two after for two scopes. It also checks that a later edit forces another walk. Separate language servers cannot reuse this work.

A traced baseline request for Tokio’s `sleep` took 12.36 seconds. One rust-analyzer started Cargo metadata for both Tokio and the toolchain library, twice each. The first fetch ran from 0.17 to 2.90 seconds. The first file scan finished at 4.85 seconds, followed by another fetch through 6.11 seconds. The server became quiescent at 6.13 seconds. Octocode sent the document open at 6.33 seconds and the hint and hover 17 ms later. Both replies arrived around 12.24 seconds. Definition and diagnostic requests followed. The first scan alone would have signalled readiness too early.

In the isolated baseline, seven independent Rust servers reported fetching at the first deadline, five explicitly waiting on Cargo’s package-cache lock. Four Kubernetes servers were loading packages. One VS Code hover timed out. The Tokio archive has no lockfile. [Cargo offline mode](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html) can change dependency resolution. [Narrowing the Go workspace](https://go.dev/gopls/settings#expandworkspacetomodule) can change analysis scope. The isolated offline stress check matched 36/48 first calls and 37/48 repeats in 109.49 seconds. The host’s one-minute load average started at 72.07 and exceeded 150 during the run. The server reported contention on the package-cache lock even offline. This is a separate stress observation. It cannot isolate an offline effect.

The default comparison preserves both settings, server readiness, diagnostics and the original deadlines.

## Measurement

The [workload](repositories.mjs) adds eight declarations to the [40-client run](surge.md). Each of 48 separate MCP clients queries a distinct declaration in one of 13 [snapshots](../../local/README.md). All first hovers run together. After the last response, every client repeats its original query in the same session. The wall clock covers both batches, including failed waits, excluding MCP initialization and teardown. These are scripted protocol clients. No model runs in the loop.

A serial baseline with 48 verified first hovers and identical repeats provides the reference. The [comparator](compare.mjs) requires the full hover including markup and coordinates. Errors, syntax fallbacks, partial answers and diagnostics at the anchor fail. Whole-reply equality is recorded separately because unrelated diagnostics can arrive asynchronously. Matching checks the selected statements against the reference. It cannot establish project-wide type correctness.

All rounds start with fresh servers, prewarm off and populated toolchain caches. Shared runs require 13 workspace sockets. Isolated runs use private temporary directories and memory storage. Normal adds no CPU workers. Extreme adds 16 continuously busy workers on a 12-core Apple Silicon Mac with 32 GiB RAM, macOS 26.5.2 and Node 26.4.0. Runs use the same committed source exports, excluding local changes. The binaries are development builds of 20.4.0+9b50d904. Results on this shared host include unrelated work and variable network waits. See the [separate release footprint audit](../../../octocode-native/docs/DEPENDENCY_AUDIT.md#default-npm-install-2026-12-28).

| Frozen development build | SHA-256 |
|---|---|
| Baseline | `e088d0f8899635b69a519910e17ad3cbd20e58dd0bb717dd8ec4aaf133714f19` |
| Before cancellation guard | `698e66cd62d82c4ff08b16515de4f99b8327dc5546ef03c63390a58b2a5c98c1` |
| Intermediate with cancellation guard | `4bf064b7210f1129651efce02d582c5a46a4fe338c97206305f727295f409bf9` |
| Final client-owned queue | `50f71bd01c5864e086b1fd2678f2ca2b33fbdf44a6670c2fe1913f29d4465cf1` |

## Single-client profiles

The [profiling harness](../../../../skills-dev/octocode-dev/docs/PROFILING.md) measured one cold hover per binary, then sampled another process for busy CPU. Each row compares the baseline and intermediate build with the cancellation guard. Peak footprint and instructions cover only Octocode. Both answers kept the same length.

| Repository and symbol | Wall seconds | Busy CPU seconds | Instructions (billions) | Peak MB | Answer bytes |
|---|---:|---:|---:|---:|---:|
| Tokio `sleep` | 12.01 → 11.80 | 0.1 → 0.1 | 1.491 → 1.477 | 22.8 → 22.9 | 2,083 |
| Kubernetes `getContainerEtcHostsPath` | 14.31 → 8.54 | 1.3 → 1.1 | 9.204 → 9.113 | 60.9 → 61.1 | 134 |

Opening files, reading directories and checking metadata accounted for 44.1% of the sampled Kubernetes baseline self time. The much larger wall-time difference includes server startup and other system activity. One client cannot exercise waiter sharing. These two probes locate work and cannot establish a speedup.

## Resource measurements

[Sampling script](measure.py) · The monitor follows the private executable and descendants from process startup through teardown roughly every half second. The driver and its CPU workers are excluded. Summed resident memory can count shared pages more than once and omit swapped pages. It measures neither unique memory nor the host’s peak usage. CPU seconds sum the highest observed reading per PID and can miss short-lived work. Octocode CPU is a subset of that total. The first three baseline runs used a monitor that could lose CPU readings when a process exited, so their CPU columns are omitted. Reply bytes count compact UTF-8 JSON results, excluding transport framing.

| Run | Samples | Peak RSS (GiB) | CPU (s) | Octocode CPU (s) | Reply bytes |
|---|---:|---:|---:|---:|---:|
| old-isolated | 125 | 13.16 | — | — | 57,571 |
| old-normal-a | 47 | 12.04 | — | — | 70,789 |
| old-extreme-a | 92 | 13.67 | — | — | 70,621 |
| final-normal-a | 30 | 12.27 | 88.84 | 19.93 | 70,789 |
| final-extreme-a | 52 | 12.25 | 94.95 | 18.54 | 70,509 |
| final-extreme-b | 48 | 12.84 | 88.72 | 16.47 | 70,522 |
| old-extreme-b | 52 | 12.08 | 96.16 | 23.03 | 70,621 |
| final-normal-b | 31 | 11.81 | 85.65 | 20.67 | 70,652 |
| old-normal-b | 28 | 11.60 | 82.62 | 20.86 | 70,565 |
| old-normal-c | 27 | 11.97 | 88.28 | 22.37 | 70,565 |
| final-normal-c | 29 | 12.44 | 81.79 | 19.26 | 70,565 |
| old-extreme-c | 56 | 11.08 | 82.96 | 18.88 | 70,708 |
| final-extreme-c | 54 | 14.13 | 94.48 | 17.57 | 70,410 |
| final-isolated | 132 | 14.63 | 566.46 | 54.19 | 63,164 |
| old-normal-d | 31 | 11.78 | 91.56 | 23.4 | 70,789 |
| final-normal-d | 28 | 11.86 | 83.97 | 19.2 | 70,565 |
| final-extreme-d | 54 | 12.81 | 87.27 | 16.11 | 70,596 |
| old-extreme-d | 52 | 12.06 | 90.19 | 22.51 | 70,410 |
| old-extreme-e | 51 | 11.67 | 86.2 | 20.83 | 70,410 |
| final-extreme-e | 76 | 13.31 | 105.97 | 19.91 | 70,621 |
| final-normal-e | 37 | 11.88 | 87.33 | 16.79 | 70,466 |
| old-normal-e | 32 | 11.67 | 89.44 | 24.67 | 70,509 |
| final-normal-f | 32 | 11.91 | 83.25 | 18.82 | 70,565 |
| old-normal-f | 29 | 11.62 | 85.13 | 21.3 | 70,652 |
| old-extreme-f | 67 | 12.23 | 108.47 | 20.55 | 70,522 |
| final-extreme-f | 66 | 11.80 | 114.41 | 21.21 | 70,522 |
| final-isolated-fix | 135 | 14.46 | 562.11 | 54.95 | 59,172 |
| final-offline | 119 | 17.16 | 468.85 | 52.06 | 58,364 |
| cache-extreme-online | 94 | 13.56 | 107.9 | 18.77 | 60,127 |
| cache-extreme-local | 103 | 10.95 | 104.61 | 18.42 | 60,127 |
| cache-normal-local | 76 | 12.13 | 107.11 | 19.36 | 70,466 |
| cache-normal-online | 70 | 11.76 | 102.58 | 18.94 | 70,690 |
| cache-normal-online2 | 40 | 11.68 | 83.91 | 19.22 | 70,652 |
| cache-normal-local2 | 35 | 11.49 | 82.7 | 18.29 | 70,565 |
| cache-extreme-local2 | 72 | 13.18 | 95.96 | 17.52 | 70,410 |
| cache-extreme-online2 | 67 | 12.52 | 97.18 | 18.2 | 70,522 |
| base-normal-g | 155 | 7.59 | 121.19 | 22.75 | 63,024 |
| client-normal-g | 62 | 10.02 | 100.35 | 20.94 | 70,565 |
| client-extreme-g | 73 | 9.81 | 110.63 | 18.89 | 70,466 |
| base-extreme-g | 77 | 9.96 | 120.23 | 22.96 | 70,410 |
| base-extreme-h | 67 | 10.23 | 102.26 | 20.47 | 70,621 |
| client-extreme-h | 72 | 9.80 | 109.87 | 20.51 | 70,410 |
| client-normal-h | 52 | 10.52 | 93.1 | 20.02 | 70,876 |
| base-normal-h | 57 | 8.86 | 104.03 | 23.43 | 70,621 |
| client-isolated | 133 | 11.65 | 486.93 | 53.97 | 57,265 |

## How to reproduce

Run the [snapshot export](repositories.md#reproduce) through the archive loop, adding `javascript` to the repository list. Check revisions against the [fixture pins](../../local/README.md). Use a macOS host with enough memory and installed language servers. Set `BEFORE` and `AFTER` to private frozen native pins. Match the original CLI working directory and toolchain caches on each build. An isolated burst can cause substantial system-wide swapping.

```bash
unset CARGO_NET_OFFLINE GOPROXY
node "$suite/run.mjs" "$BEFORE" --profile 0 "$out/repos" --reference > "$out/reference.json"
profile_round() {
  local label=$1 bin=$2 workers=$3
  shift 3
  python3 "$suite/measure.py" "$out/metrics-$label.json" node "$suite/run.mjs" \
    "$bin" --profile "$workers" "$out/repos" "$@" > "$out/$label.json"
}
profile_round old-isolated "$BEFORE" 16
profile_round base-normal-g "$BEFORE" 0 --pooled
profile_round client-normal-g "$AFTER" 0 --pooled
profile_round client-extreme-g "$AFTER" 16 --pooled
profile_round base-extreme-g "$BEFORE" 16 --pooled
profile_round base-extreme-h "$BEFORE" 16 --pooled
profile_round client-extreme-h "$AFTER" 16 --pooled
profile_round client-normal-h "$AFTER" 0 --pooled
profile_round base-normal-h "$BEFORE" 0 --pooled
profile_round client-isolated "$AFTER" 16
node "$suite/compare.mjs" --retry-audit "$out/reference.json" "$out"/{old,base,client}-*.json > "$out/samples.csv"
```

These commands reproduce the main comparison. Use the same `--retry-audit` option with all raw rounds to calculate the historical replay. The CSV retains the decision signals and result lengths.

To repeat the cache check, run shared rounds with and without `CARGO_NET_OFFLINE=true` on the same binary in both orders. For a single-client profile, run the command below for each pin in a separate output directory. For Kubernetes, use `huge-go`, `pkg/kubelet/kubelet.go`, line 277 and `getContainerEtcHostsPath`.

```bash
node skills-dev/octocode-dev/scripts/dev.mjs profile lspSearch \
  '{"queries":[{"operation":"hover","path":"tokio/src/time/sleep.rs","line":123,"symbolName":"sleep"}]}' \
  --bin "$AFTER" --cwd "$out/repos/rust" --phase first --reps 1 --secs 1 --out "$out/tokio-after"
```

For empty dependency caches and Go proxy controls, see the [32-client comparison](burst.md). For grammar checks on a development build use [the CLI and MCP smoke test](grammars.mjs).
