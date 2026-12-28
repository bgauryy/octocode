# Cold hover with 64 concurrent MCP clients

**The final build matched all 768 shared calls. Isolated clients still missed 13 first calls and one repeat.** Across 13 repositories on the same host, median round time increased by 0.88 seconds at normal load and fell by 0.77 seconds with 16 extra CPU workers. Peak isolated RSS increased by 4.82 GiB in one pair. The target of full accuracy without a latency or memory regression remains unmet.

## Final gate build

The [final call log](gate-samples.csv) compares the same baseline with the executable that passed all 18 local gates and 1,383 live checks. It includes the [directory cache test isolation](../../../octocode-native/crates/engine/src/search/trigram_index/tests.rs) and [graph lease coalescing](../../../octocode-native/crates/tool-graph/src/ast_graph/store/snapshots.rs) added after the larger comparison. Neither change targets language-server startup. The comparison uses the same serial reference, source exports, server configuration and comparator. Normal and extreme each have three adjacent pairs in alternating order. The isolated schedule has one pair. Wall time and peak RSS are medians across runs. The p95 columns pool calls by condition. Do not pool these rows into the earlier experiment or assume that each pair had identical background load.

| Condition | First | Repeat | First p95 (s) | Repeat p95 (s) | Wall (s) | RSS (GiB) | CPU (s) | Native CPU (s) | Bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| normal | 192/192 → 192/192 | 192/192 → 192/192 | 15.69 → 15.35 | 1.59 → 1.13 | 17.03 → 17.91 | 12.33 → 12.10 | 99.85 → 96.23 | 26.04 → 24.21 | 83,791 → 83,878 |
| extreme | 192/192 → 192/192 | 192/192 → 192/192 | 25.91 → 25.62 | 0.86 → 0.68 | 27.27 → 26.50 | 13.47 → 12.81 | 99.31 → 92.07 | 21.89 → 21.08 | 83,822 → 83,822 |
| isolated | 50/64 → 51/64 | 57/64 → 63/64 | 57.21 → 56.44 | 49.06 → 44.46 | 110.24 → 110.63 | 19.21 → 24.03 | 720.88 → 695.64 | 72.11 → 76.24 | 70,653 → 76,436 |

Each shared build matched all 42 Tokio and 24 Kubernetes cold hovers across the two loads. The final build finished sooner in two of three pairs in each shared condition. The normal median still rose because the middle observations came from different pairs. The isolated comparison had different starting load and memory pressure. Five of seven final Tokio first calls reported a Cargo cache wait, compared with six at baseline. All seven fell back in both builds. One final Rust repeat timed out. All four Kubernetes first calls reported package loading, then recovered. Two VS Code first calls timed out. RSS includes shared pages, and swapping can reduce the observed sum. The results do not establish a causal change in physical memory demand. These are scripted MCP processes with populated toolchain caches. They do not measure a fresh Cargo home or model cost.

### First matches and median seconds by project

| Project | normal | extreme | isolated |
| --- | ---: | ---: | ---: |
| rust | 21/21 (14.50) → 21/21 (15.04) | 21/21 (25.81) → 21/21 (25.15) | 0/7 (54.46) → 0/7 (54.67) |
| huge-go | 12/12 (14.36) → 12/12 (15.23) | 12/12 (15.45) → 12/12 (15.68) | 0/4 (60.61) → 0/4 (60.90) |
| huge-ts | 18/18 (5.67) → 18/18 (5.65) | 18/18 (7.09) → 18/18 (7.40) | 3/6 (52.88) → 4/6 (49.63) |
| go | 21/21 (5.38) → 21/21 (5.46) | 21/21 (5.62) → 21/21 (5.50) | 7/7 (29.79) → 7/7 (29.11) |
| terraform | 15/15 (5.52) → 15/15 (5.33) | 15/15 (5.67) → 15/15 (5.74) | 5/5 (34.01) → 5/5 (34.09) |
| langchain | 9/9 (4.80) → 9/9 (4.81) | 9/9 (5.69) → 9/9 (5.75) | 3/3 (16.12) → 3/3 (17.82) |
| python | 27/27 (7.13) → 27/27 (6.92) | 27/27 (9.07) → 27/27 (9.64) | 9/9 (18.00) → 9/9 (19.37) |
| nextjs | 15/15 (2.93) → 15/15 (3.23) | 15/15 (3.88) → 15/15 (3.17) | 5/5 (14.79) → 5/5 (16.35) |
| typescript | 3/3 (2.25) → 3/3 (2.30) | 3/3 (2.78) → 3/3 (2.58) | 1/1 (9.95) → 1/1 (10.75) |
| tsx | 3/3 (1.69) → 3/3 (1.31) | 3/3 (1.83) → 3/3 (1.88) | 1/1 (5.10) → 1/1 (5.84) |
| c | 21/21 (1.36) → 21/21 (1.21) | 21/21 (1.18) → 21/21 (1.41) | 7/7 (3.95) → 7/7 (4.30) |
| cpp | 6/6 (1.37) → 6/6 (1.23) | 6/6 (1.23) → 6/6 (1.20) | 2/2 (2.49) → 2/2 (3.59) |
| javascript | 21/21 (5.33) → 21/21 (5.30) | 21/21 (6.64) → 21/21 (7.09) | 7/7 (34.96) → 7/7 (27.28) |

### Final runs in order

| Run | First | Repeat | First p95 (s) | Repeat p95 (s) | Wall (s) | RSS (GiB) | CPU (s) | Native CPU (s) | Bytes | Load |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| base-normal-d | 64/64 | 64/64 | 15.69 | 2.25 | 18.84 | 12.33 | 100.74 | 26.41 | 83,791 | 21.27 |
| release-normal-d | 64/64 | 64/64 | 15.35 | 1.75 | 17.91 | 12.06 | 96.23 | 24.21 | 84,102 | 22.44 |
| release-extreme-d | 64/64 | 64/64 | 26.58 | 0.71 | 27.32 | 13.66 | 97.78 | 21.22 | 83,822 | 22.35 |
| base-extreme-d | 64/64 | 64/64 | 29.60 | 1.16 | 31.88 | 13.47 | 103.58 | 23.75 | 83,543 | 42.08 |
| base-isolated-d | 50/64 | 57/64 | 57.21 | 49.06 | 110.24 | 19.21 | 720.88 | 72.11 | 70,653 | 68.86 |
| release-isolated-d | 51/64 | 63/64 | 56.44 | 44.46 | 110.63 | 24.03 | 695.64 | 76.24 | 76,436 | 105.05 |
| release-normal-e | 64/64 | 64/64 | 16.78 | 1.43 | 19.07 | 12.34 | 96.88 | 24.68 | 83,878 | 108.00 |
| base-normal-e | 64/64 | 64/64 | 15.96 | 1.05 | 17.03 | 12.47 | 99.85 | 26.04 | 84,102 | 90.68 |
| base-extreme-e | 64/64 | 64/64 | 25.81 | 0.84 | 27.27 | 14.42 | 99.31 | 21.89 | 83,822 | 72.61 |
| release-extreme-e | 64/64 | 64/64 | 25.15 | 0.65 | 26.50 | 12.81 | 90.90 | 21.08 | 83,822 | 73.97 |
| base-normal-f | 64/64 | 64/64 | 12.98 | 2.33 | 16.13 | 12.22 | 97.53 | 22.86 | 83,791 | 73.93 |
| release-normal-f | 64/64 | 64/64 | 15.04 | 0.66 | 15.96 | 12.10 | 95.31 | 20.87 | 83,878 | 58.04 |
| release-extreme-f | 64/64 | 64/64 | 24.53 | 0.65 | 25.67 | 12.64 | 92.07 | 20.28 | 83,822 | 54.87 |
| base-extreme-f | 64/64 | 64/64 | 23.70 | 0.69 | 25.24 | 12.01 | 85.37 | 20.63 | 83,822 | 64.67 |

The final executable reports `20.4.0+7b217d33`, SHA-256 `43a275a0a8c0c28884f663684cd6cda0c814b328a944eb169c85a171eada7065`. To reproduce these pairs, use the [setup below](#how-to-reproduce) with this pin as `AFTER` and a fresh output directory. Replace the sequence of round calls with the following before running the comparator.

```bash
fleet_round base-normal-d "$BEFORE" 0 --pooled
fleet_round release-normal-d "$AFTER" 0 --pooled
fleet_round release-extreme-d "$AFTER" 16 --pooled
fleet_round base-extreme-d "$BEFORE" 16 --pooled
fleet_round base-isolated-d "$BEFORE" 16
fleet_round release-isolated-d "$AFTER" 16
fleet_round release-normal-e "$AFTER" 0 --pooled
fleet_round base-normal-e "$BEFORE" 0 --pooled
fleet_round base-extreme-e "$BEFORE" 16 --pooled
fleet_round release-extreme-e "$AFTER" 16 --pooled
fleet_round base-normal-f "$BEFORE" 0 --pooled
fleet_round release-normal-f "$AFTER" 0 --pooled
fleet_round release-extreme-f "$AFTER" 16 --pooled
fleet_round base-extreme-f "$BEFORE" 16 --pooled
```

## Earlier candidate under concurrent build load

**The candidate missed the performance target.** All 384 shared repeats matched. Eight Kubernetes cold calls fell back under normal load, and all 21 extreme Tokio cold calls timed out. Median wall time grew in both conditions. In the adjacent normal pair both builds matched 64/64 twice and wall time fell from 44.42 to 36.33 seconds. The adjacent extreme pair also finished sooner (57.07 → 50.94 seconds) with seven matching failures per build. Isolated peak sampled RSS fell by 0.69 GiB in one pair while both accuracy and latency worsened. This is insufficient evidence of a memory fix.

The [call log](fleet-samples.csv) scores each first hover and its repeat separately against the same serial reference. Use [the shared workspace server](../../../octocode-native/README.md#warm-tool-server) for compatible clients in a trusted workspace. Keep isolated clients separate across trust boundaries. If a query returns syntax while loading, read the declaration and keep the session for a semantic retry after progress.

## Results

Arrows compare frozen baseline → candidate for the same schedule. Normal and extreme use one server per repository. Isolated runs use private servers with 16 extra CPU workers. The comparison reuses the five frozen baseline runs from the second experiment. The release candidate ran afterward during other builds, checks and provider tests. A third shared pair (C) in each condition ran adjacently. The normal pair finished between gate runs. Another gate run started just before the extreme pair and overlapped the final isolated measurement. Its host build reported waiting on the Cargo package cache. These orders and the changing background load limit causal conclusions.

| Condition | First | Repeat | First p95 (s) | Repeat p95 (s) | Wall (s) | RSS (GiB) | CPU (s) | Native CPU (s) | Bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| normal | 192/192 → 184/192 | 192/192 → 192/192 | 33.25 → 49.49 | 2.92 → 7.26 | 39.53 → 61.29 | 12.19 → 10.22 | 122.49 → 118.66 | 25.04 → 23.92 | 83,823 → 86,552 |
| extreme | 178/192 → 171/192 | 192/192 → 192/192 | 49.55 → 49.71 | 7.39 → 9.18 | 57.07 → 59.02 | 11.40 → 11.99 | 137.89 → 119.65 | 24.33 → 23.22 | 73,260 → 73,260 |
| isolated | 45/64 → 42/64 | 53/64 → 52/64 | 55.59 → 59.35 | 49.34 → 51.08 | 113.39 → 120.47 | 16.23 → 15.54 | 649.83 → 648.19 | 65.47 → 68.28 | 74,967 → 83,911 |

Times include failures. First and repeat p95 pool the responses for each condition using nearest rank. The other columns are medians across rounds. Wall time spans first dispatch through the last repeat. CPU is sampled across Octocode and its descendants, with Octocode's contribution also shown separately. Bytes count the result objects serialized as compact UTF-8 JSON. The private schedule has one run per build.

## First matches by repository

Counts are verified first responses. Parentheses show the median first-call time in seconds, including misses. The repository keys map to the [pinned checkouts](../../local/README.md). `rust` is Tokio, `huge-go` is Kubernetes and `huge-ts` is VS Code.

| Project | normal | extreme | isolated |
| --- | ---: | ---: | ---: |
| rust | 21/21 (28.67) → 21/21 (23.30) | 7/21 (49.55) → 0/21 (49.71) | 0/7 (54.86) → 0/7 (56.37) |
| huge-go | 12/12 (32.37) → 4/12 (49.95) | 12/12 (35.39) → 12/12 (39.24) | 0/4 (60.02) → 0/4 (67.19) |
| huge-ts | 18/18 (10.72) → 18/18 (8.58) | 18/18 (10.06) → 18/18 (12.24) | 0/6 (53.27) → 0/6 (56.22) |
| go | 21/21 (9.58) → 21/21 (11.80) | 21/21 (10.03) → 21/21 (12.12) | 7/7 (41.87) → 2/7 (40.18) |
| terraform | 15/15 (10.61) → 15/15 (11.86) | 15/15 (9.95) → 15/15 (12.04) | 3/5 (43.05) → 5/5 (55.00) |
| langchain | 9/9 (7.61) → 9/9 (7.00) | 9/9 (7.79) → 9/9 (8.48) | 3/3 (24.09) → 3/3 (30.86) |
| python | 27/27 (11.54) → 27/27 (10.42) | 27/27 (11.28) → 27/27 (13.18) | 9/9 (22.28) → 9/9 (30.55) |
| nextjs | 15/15 (5.70) → 15/15 (4.64) | 15/15 (5.57) → 15/15 (6.07) | 5/5 (18.37) → 5/5 (24.96) |
| typescript | 3/3 (4.00) → 3/3 (3.80) | 3/3 (4.87) → 3/3 (4.79) | 1/1 (13.46) → 1/1 (17.84) |
| tsx | 3/3 (2.67) → 3/3 (2.53) | 3/3 (2.89) → 3/3 (2.89) | 1/1 (9.10) → 1/1 (7.49) |
| c | 21/21 (2.13) → 21/21 (1.99) | 21/21 (2.09) → 21/21 (2.50) | 7/7 (6.09) → 7/7 (6.02) |
| cpp | 6/6 (1.93) → 6/6 (2.03) | 6/6 (2.13) → 6/6 (1.93) | 2/2 (5.05) → 2/2 (4.85) |
| javascript | 21/21 (10.72) → 21/21 (8.58) | 21/21 (10.80) → 21/21 (12.51) | 7/7 (46.87) → 7/7 (55.48) |

## Profile and limitations

A [single-client profile](profile.md#how-to-reproduce) of the baseline Tokio hover timed out after 49.83 seconds. It cannot serve as a successful cost baseline. The release candidate completed the same request in 20.64 seconds with 1.41 billion Octocode instructions and a 22.5 MB footprint. A separate process sample during Rust startup showed name resolution in rust-analyzer. For Kubernetes, the single-client profile reported 27.21 → 19.63 seconds and 9.30 → 9.19 billion Octocode instructions. Filesystem enumeration and metadata reads appeared in the Kubernetes profile. The running gopls child invoked `go list` across the staging modules. These are individual observations under varying load. They exclude the server's work from the native instruction count.

For the release candidate the [small-cap correction](../../../octocode-native/crates/lsp/src/config/defaults.rs) reserves a third of a small configured budget instead of forcing a 1 GiB minimum. The [ambient planner](../../../octocode-native/crates/tool-lsp/src/lsp_search/prewarm.rs) rejects ineligible heavy servers before computing launch identity. Neither intervention explains a default-cap test with prewarm disabled. The [parser cache](../../../octocode-native/crates/syntax/src/grammar/hot_trees.rs) now reuses admitted source digests across structural matching and syntax inspection. The dedicated regression test and full prefilter differential corpus passed.

The first worker-count experiment’s isolated baseline recorded nine messages waiting for Cargo’s package-cache lock across the two batches. [Cargo serializes package resolution](https://doc.rust-lang.org/nightly/nightly-rustc/cargo/util/cache_lock/index.html#types-of-locking). Separate build directories do not separate the package cache. Tokio's source archive has no lockfile. Forcing [offline mode](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html#manifest-options) can change dependency resolution. We kept the normal dependency path and the existing caller deadline. Kubernetes reported package loading on all four first calls and repeats of that exploratory isolated baseline.

The [driver](run.mjs) opens 64 independent MCP processes, each targeting a different [declaration](repositories.mjs) across 13 clean source exports. Sixteen additional anchors bring the prior [48-client profile](profile.md) to 64. These are scripted MCP clients. No model tokens, costs or reasoning scores are inferred. The [comparator](compare.mjs) requires all 64 serial first hovers and repeats to agree on the full semantic hover including markup, symbol and coordinates. It fails partial results, syntax fallbacks, timeouts, mismatches and errors at the anchor. It records unrelated diagnostic differences separately. It enforces the barrier between batches except for independent clients, where it checks ordering within each client and, for queues, across each repository.

All runs start fresh language servers with prewarming off and populated toolchain caches. The host is a 12-core Apple Silicon Mac with 32 GiB RAM, macOS 26.5.2 and Node 26.4.0. Other jobs shared the machine. Normal adds no workers. Extreme adds 16 continuously busy workers. The last column below is the one-minute system load average at dispatch. An isolated run can trigger substantial swapping. The published-Core synchronization check overlapped the first normal pair in the second experiment. [Sampling](measure.py) follows each unique binary pin and its descendants approximately every half second through teardown. Summed RSS includes shared pages and misses swapped memory, brief processes and peaks between samples. It is unsuitable as a measure of total physical demand. Wall time excludes MCP initialization and final cleanup. Independent client shutdown can overlap calls.

## Individual runs

| Run | First | Repeat | First p95 (s) | Repeat p95 (s) | Wall (s) | RSS (GiB) | CPU (s) | Native CPU (s) | Bytes | Load |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| base-normal-a | 64/64 | 64/64 | 33.26 | 5.24 | 39.53 | 12.73 | 122.49 | 24.44 | 83,599 | 49.29 |
| base-extreme-a | 64/64 | 64/64 | 48.79 | 2.28 | 51.15 | 11.40 | 132.17 | 24.33 | 83,655 | 47.75 |
| base-extreme-b | 57/64 | 64/64 | 50.17 | 12.70 | 63.59 | 12.01 | 137.89 | 23.48 | 73,204 | 48.35 |
| base-normal-b | 64/64 | 64/64 | 29.23 | 2.92 | 33.07 | 12.19 | 105.37 | 25.04 | 84,015 | 46.69 |
| base-isolated | 45/64 | 53/64 | 55.59 | 49.34 | 113.39 | 16.23 | 649.83 | 65.47 | 74,967 | 28.43 |
| release-normal-a | 60/64 | 64/64 | 50.31 | 9.96 | 61.29 | 10.22 | 119.39 | 23.92 | 86,608 | 40.79 |
| release-extreme-a | 57/64 | 64/64 | 50.37 | 18.29 | 69.56 | 11.99 | 118.60 | 23.22 | 73,428 | 42.50 |
| release-extreme-b | 57/64 | 64/64 | 49.71 | 9.18 | 59.02 | 12.04 | 119.65 | 21.62 | 73,148 | 81.34 |
| release-normal-b | 60/64 | 64/64 | 49.79 | 10.41 | 61.41 | 9.64 | 118.07 | 23.82 | 86,552 | 60.72 |
| base-normal-c | 64/64 | 64/64 | 40.97 | 2.52 | 44.42 | 10.65 | 130.12 | 25.64 | 83,823 | 48.17 |
| release-normal-c | 64/64 | 64/64 | 28.07 | 7.26 | 36.33 | 12.91 | 118.66 | 25.44 | 84,015 | 48.10 |
| release-extreme-c | 57/64 | 64/64 | 49.41 | 1.39 | 50.94 | 9.50 | 140.56 | 23.51 | 73,260 | 38.36 |
| base-extreme-c | 57/64 | 64/64 | 49.55 | 7.38 | 57.07 | 10.25 | 140.05 | 24.58 | 73,260 | 64.57 |
| release-isolated | 42/64 | 52/64 | 59.35 | 51.08 | 120.47 | 15.54 | 648.19 | 68.28 | 83,911 | 67.78 |

| Development executable | SHA-256 |
|---|---|
| Baseline | `50f71bd01c5864e086b1fd2678f2ca2b33fbdf44a6670c2fe1913f29d4465cf1` |
| Candidate | `477ad38db618a4dccc5e176356d09f927749ea80471ca17b211c734ed039aea6` |

The baseline reports `20.4.0+9b50d904` and the candidate reports `20.4.0+7b217d33`. The suffix identifies the embedded contract. The latter uses a local Core build with four additional parser choices. The development builds include optional grammars. These measurements cover the full change set, including dependency and parser updates. They cannot isolate a single change or predict release binary performance.

## Why the worker change was rejected

The [first trial](worker-samples.csv) kept the same caller deadlines and reduced worker counts on busy macOS hosts from six to three for gopls and from nine to six for native TypeScript. Across four shared pairs, median extreme wall time rose from 31.59 to 41.64 seconds. All seven missed extreme first calls were Rust hovers. The final candidate restores the original worker counts. The trial executable was `59457c54af74e1e431cf320c52a7cd3d6ef90e838f3453161232abc2b2a079f5`.

| Condition | First | Repeat | First p95 (s) | Repeat p95 (s) | Wall (s) | RSS (GiB) | CPU (s) | Native CPU (s) | Bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| normal | 249/256 → 256/256 | 256/256 → 256/256 | 23.15 → 23.43 | 1.56 → 0.95 | 23.77 → 21.91 | 12.53 → 12.17 | 97.17 → 91.21 | 22.30 → 22.11 | 83,819.00 → 83,834.50 |
| extreme | 256/256 → 249/256 | 256/256 → 256/256 | 31.01 → 39.87 | 1.09 → 2.39 | 31.59 → 41.64 | 13.38 → 12.70 | 108.18 → 104.11 | 22.48 → 21.99 | 83,778.50 → 83,819.00 |
| isolated | 43/64 → 48/64 | 50/64 → 53/64 | 55.64 → 54.04 | 49.73 → 49.08 | 110.56 → 105.48 | 13.06 → 17.69 | 611.72 → 649.15 | 66.27 → 69.75 | 82,249 → 73,221 |
| independent | 53/64 → 53/64 | 64/64 → 63/64 | 49.92 → 49.96 | 28.29 → 31.54 | 91.94 → 98.49 | 19.05 → 19.36 | 430.07 → 392.06 | 59.73 → 57.94 | 80,953 → 76,549 |

In the independent schedule all 64 private clients dispatch together, repeat after their own response and close immediately. Both builds recovered the four Kubernetes hovers, while the trial still missed one Tokio repeat. The barrier schedule keeps every server alive through both batches. Independent shutdown did not reduce peak RSS here.

A separate baseline-only `--by-repo` experiment initialized all 64 private clients and serialized their work within each repository. Up to 13 requested hovers concurrently. It took 634.24 seconds with 50 first and 55 repeat matches. Load exceeded 200, a local test build overlapped and the driver priority was lowered mid-run. Treat this as an interrupted comparison. The rejected binary was withdrawn before the paired run. The CSV’s endMs includes the queue. Request duration excludes it. The comparator checks the order of each client’s requests and rejects same-repository overlap in this schedule.

<details>
<summary>Trial measurements and commands</summary>

| Run | First | Repeat | First p95 (s) | Repeat p95 (s) | Wall (s) | RSS (GiB) | CPU (s) | Native CPU (s) | Bytes | Load |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| old-normal-a | 57/64 | 64/64 | 49.36 | 11.75 | 61.63 | 10.77 | 145.52 | 24.97 | 73,260 | 28.78 |
| old-extreme-a | 64/64 | 64/64 | 47.52 | 1.17 | 49.06 | 9.75 | 135.62 | 23.06 | 83,655 | 31.22 |
| old-isolated | 43/64 | 50/64 | 55.64 | 49.73 | 110.56 | 13.06 | 611.72 | 66.27 | 82,249 | 38.14 |
| new-extreme-a | 57/64 | 64/64 | 49.24 | 4.40 | 54.47 | 14.83 | 120.35 | 23.60 | 73,260 | 39.27 |
| new-normal-a | 64/64 | 64/64 | 16.37 | 1.03 | 18.26 | 12.10 | 89.26 | 23.18 | 83,791 | 39.25 |
| new-normal-b | 64/64 | 64/64 | 13.75 | 0.96 | 15.58 | 13.10 | 93.16 | 23.38 | 83,878 | 50.00 |
| new-extreme-b | 64/64 | 64/64 | 27.28 | 0.67 | 28.29 | 13.77 | 97.44 | 22.14 | 83,847 | 38.67 |
| old-extreme-b | 64/64 | 64/64 | 31.25 | 0.77 | 34.15 | 14.53 | 119.66 | 23.32 | 83,822 | 38.14 |
| old-normal-b | 64/64 | 64/64 | 16.56 | 1.98 | 19.23 | 12.40 | 98.47 | 23.50 | 83,791 | 38.97 |
| new-isolated | 48/64 | 53/64 | 54.04 | 49.08 | 105.48 | 17.69 | 649.15 | 69.75 | 73,221 | 48.28 |
| new-independent | 53/64 | 63/64 | 49.96 | 31.54 | 98.49 | 19.36 | 392.06 | 57.94 | 76,549 | 74.36 |
| old-independent | 53/64 | 64/64 | 49.92 | 28.29 | 91.94 | 19.05 | 430.07 | 59.73 | 80,953 | 116.61 |
| old-normal-c | 64/64 | 64/64 | 22.84 | 0.64 | 23.80 | 13.05 | 95.87 | 21.10 | 83,934 | 112.44 |
| new-normal-c | 64/64 | 64/64 | 35.32 | 0.83 | 36.16 | 9.00 | 108.63 | 21.04 | 83,543 | 84.16 |
| old-extreme-c | 64/64 | 64/64 | 26.55 | 1.18 | 27.84 | 13.36 | 96.70 | 21.90 | 83,735 | 59.19 |
| new-extreme-c | 64/64 | 64/64 | 39.87 | 2.38 | 44.01 | 9.14 | 106.73 | 21.84 | 83,934 | 52.57 |
| new-extreme-d | 64/64 | 64/64 | 36.26 | 3.01 | 39.28 | 11.64 | 101.49 | 20.47 | 83,791 | 51.51 |
| old-extreme-d | 64/64 | 64/64 | 27.87 | 1.15 | 29.02 | 13.40 | 87.38 | 19.67 | 84,015 | 45.28 |
| new-normal-d | 64/64 | 64/64 | 23.42 | 1.26 | 25.55 | 12.25 | 84.97 | 21.00 | 83,878 | 49.52 |
| old-normal-d | 64/64 | 64/64 | 21.33 | 1.53 | 23.73 | 12.66 | 87.54 | 20.02 | 83,847 | 48.51 |
| old-queue | 50/64 | 55/64 | 70.48 | 50.30 | 634.24 | 8.48 | 522.95 | 76.98 | 71,024 | 58.42 |

Run the same setup below with the trial binary as `AFTER` in a separate output directory. Replace the sequence of `fleet_round` calls with these and run the comparator.

```bash
fleet_round old-normal-a "$BEFORE" 0 --pooled
fleet_round old-extreme-a "$BEFORE" 16 --pooled
fleet_round old-isolated "$BEFORE" 16
fleet_round new-extreme-a "$AFTER" 16 --pooled
fleet_round new-normal-a "$AFTER" 0 --pooled
fleet_round new-normal-b "$AFTER" 0 --pooled
fleet_round new-extreme-b "$AFTER" 16 --pooled
fleet_round old-extreme-b "$BEFORE" 16 --pooled
fleet_round old-normal-b "$BEFORE" 0 --pooled
fleet_round new-isolated "$AFTER" 16
fleet_round new-independent "$AFTER" 16 --independent
fleet_round old-independent "$BEFORE" 16 --independent
fleet_round old-normal-c "$BEFORE" 0 --pooled
fleet_round new-normal-c "$AFTER" 0 --pooled
fleet_round old-extreme-c "$BEFORE" 16 --pooled
fleet_round new-extreme-c "$AFTER" 16 --pooled
fleet_round new-extreme-d "$AFTER" 16 --pooled
fleet_round old-extreme-d "$BEFORE" 16 --pooled
fleet_round new-normal-d "$AFTER" 0 --pooled
fleet_round old-normal-d "$BEFORE" 0 --pooled
fleet_round old-queue "$BEFORE" 16 --by-repo
```

</details>

## Why the garbage collection change was rejected

A [second experiment](gc-samples.csv) restored worker counts and let native TypeScript use Go’s default collection target on busy macOS hosts. Native TypeScript’s sampled private peak rose from 6.78 to 8.06 GiB. All processes together rose from 16.23 to 20.27 GiB. Median VS Code first hovers went from 8.45 to 10.90 seconds at normal load and 10.49 to 12.71 seconds at extreme load. This did not justify changing the default. The trial pin was `dd1edba68f37a3eeaddab5f04ad65504f26c84dfb8e42b56989637ebb0cb26f9`.

| Condition | First | Repeat | First p95 (s) | Repeat p95 (s) | Wall (s) | RSS (GiB) | CPU (s) | Native CPU (s) | Bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| normal | 128/128 → 124/128 | 128/128 → 128/128 | 33.25 → 31.98 | 2.92 → 2.57 | 36.30 → 42.98 | 12.46 → 11.51 | 113.93 → 112.52 | 24.74 → 24.66 | 83,807.00 → 85,271.00 |
| extreme | 121/128 → 121/128 | 128/128 → 128/128 | 50.17 → 51.54 | 12.65 → 4.03 | 57.37 → 53.31 | 11.71 → 11.62 | 135.03 → 133.87 | 23.91 → 25.11 | 78,429.50 → 78,731.50 |
| isolated | 45/64 → 47/64 | 53/64 → 56/64 | 55.59 → 53.53 | 49.34 → 49.19 | 113.39 → 110.00 | 16.23 → 20.27 | 649.83 → 629.18 | 65.47 → 65.97 | 74,967 → 70,530 |

<details>
<summary>Trial measurements and commands</summary>

| Run | First | Repeat | First p95 (s) | Repeat p95 (s) | Wall (s) | RSS (GiB) | CPU (s) | Native CPU (s) | Bytes | Load |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| final-normal-a | 60/64 | 64/64 | 50.19 | 12.42 | 63.81 | 10.65 | 123.79 | 25.13 | 86,664 | 54.35 |
| base-normal-a | 64/64 | 64/64 | 33.26 | 5.24 | 39.53 | 12.73 | 122.49 | 24.44 | 83,599 | 49.29 |
| final-extreme-a | 57/64 | 64/64 | 51.55 | 4.05 | 55.73 | 11.56 | 140.67 | 26.06 | 73,148 | 44.27 |
| base-extreme-a | 64/64 | 64/64 | 48.79 | 2.28 | 51.15 | 11.40 | 132.17 | 24.33 | 83,655 | 47.75 |
| base-extreme-b | 57/64 | 64/64 | 50.17 | 12.70 | 63.59 | 12.01 | 137.89 | 23.48 | 73,204 | 48.35 |
| final-extreme-b | 64/64 | 64/64 | 49.35 | 1.49 | 50.88 | 11.68 | 127.07 | 24.16 | 84,315 | 50.38 |
| base-normal-b | 64/64 | 64/64 | 29.23 | 2.92 | 33.07 | 12.19 | 105.37 | 25.04 | 84,015 | 46.69 |
| final-normal-b | 64/64 | 64/64 | 19.07 | 2.22 | 22.14 | 12.36 | 101.25 | 24.19 | 83,878 | 35.13 |
| base-isolated | 45/64 | 53/64 | 55.59 | 49.34 | 113.39 | 16.23 | 649.83 | 65.47 | 74,967 | 28.43 |
| final-isolated | 47/64 | 56/64 | 53.53 | 49.19 | 110.00 | 20.27 | 629.18 | 65.97 | 70,530 | 132.27 |

Here `final` is the trial label from the experiment. The release candidate uses the `release` prefix in a separate file. The five baseline rounds are the same measurements in both comparisons. Count each once. Repeat the main setup with the trial binary as `AFTER` in a separate output directory.

```bash
fleet_round final-normal-a "$AFTER" 0 --pooled
fleet_round base-normal-a "$BEFORE" 0 --pooled
fleet_round final-extreme-a "$AFTER" 16 --pooled
fleet_round base-extreme-a "$BEFORE" 16 --pooled
fleet_round base-extreme-b "$BEFORE" 16 --pooled
fleet_round final-extreme-b "$AFTER" 16 --pooled
fleet_round base-normal-b "$BEFORE" 0 --pooled
fleet_round final-normal-b "$AFTER" 0 --pooled
fleet_round base-isolated "$BEFORE" 16
fleet_round final-isolated "$AFTER" 16
```

</details>

## How to reproduce

Export [the snapshot archives](repositories.md#reproduce) including `javascript`. All 13 HEADs matched the documented pins. Local edits in 12 inputs were excluded. Use the same installed language servers, cache state and host. Set `BEFORE` and `AFTER` to private frozen binary paths, and `out` to a fresh directory under `.octocode/tmp` with the archives under `repos/`. Run from the repository root.

```bash
set -e
suite=packages/octocode-benchmark/results/lsp-latency
unset CARGO_NET_OFFLINE GOPROXY
node "$suite/run.mjs" "$BEFORE" --fleet 0 "$out/repos" --reference > "$out/reference.json"
node "$suite/compare.mjs" "$out/reference.json" "$out/reference.json" > "$out/self.csv"
fleet_round() {
  local label=$1 bin=$2 workers=$3
  shift 3
  python3 "$suite/measure.py" "$out/$label-metrics.json" node "$suite/run.mjs" \
    "$bin" --fleet "$workers" "$out/repos" "$@" > "$out/$label.json"
  reports+=("$out/$label.json")
}
reports=()
fleet_round base-normal-a "$BEFORE" 0 --pooled
fleet_round base-extreme-a "$BEFORE" 16 --pooled
fleet_round base-extreme-b "$BEFORE" 16 --pooled
fleet_round base-normal-b "$BEFORE" 0 --pooled
fleet_round base-isolated "$BEFORE" 16
fleet_round release-normal-a "$AFTER" 0 --pooled
fleet_round release-normal-b "$AFTER" 0 --pooled
fleet_round release-extreme-a "$AFTER" 16 --pooled
fleet_round release-extreme-b "$AFTER" 16 --pooled
fleet_round base-normal-c "$BEFORE" 0 --pooled
fleet_round release-normal-c "$AFTER" 0 --pooled
fleet_round release-extreme-c "$AFTER" 16 --pooled
fleet_round base-extreme-c "$BEFORE" 16 --pooled
fleet_round release-isolated "$AFTER" 16
node "$suite/compare.mjs" --retry-audit "$out/reference.json" "${reports[@]}" > "$out/samples.csv"
```

Use the [single-request profile command](profile.md#how-to-reproduce) for each binary and repository. A successful tool execution alone cannot establish hover correctness. Only the benchmark comparator scores matches.
