# LSP latency under CPU contention

The [64-client comparison](fleet.md) measures shared and isolated servers on 13 repositories. It also tests closing each independent client after its own pair of calls. [Per-call data](fleet-samples.csv) · [Reproduce](fleet.md#how-to-reproduce)

The [48-client profile](profile.md) measures complete hovers, whole rounds, reply bytes, memory and CPU time. It traces Cargo metadata and the first Rust hover separately. The [retry audit](profile.md#which-hovers-need-a-retry) checks when an agent can keep the first answer. [Per-call data](profile-samples.csv) · [Reproduction steps](profile.md#how-to-reproduce)

The [40-client comparison](surge.md) checks first hovers, retries and round time on 13 repositories under normal and extreme CPU load. [Per-call data](surge-samples.csv) · [Reproduction steps](surge.md#how-to-reproduce)

The [32-client benchmark](burst.md) compares cold and repeat hovers across 13 repositories. It includes empty caches, a local Go module mirror and a separate prewarm check. [Per-call data](burst-samples.csv) · [Reproduction steps](burst.md#how-to-reproduce)

The earlier [24-client comparison](production.md) measures shared and isolated servers, fresh and reused dependency caches, and up to 16 extra CPU workers. It counts first answers separately from retries.

The [20-session comparison](scale.md) covers 13 repositories, empty dependency caches and the [CLI and MCP grammar checks](grammars.mjs).

See the [follow-up across 12 real repositories](repositories.md) for the 16-session comparison, including the effects on Go, TypeScript, Python, C and C++.

On this macOS host, all 36 cold hovers under sustained load returned the expected signature with the change. All 36 hit the caller deadline before it. The eight-session workload finished in a median **12.15 s**, down from **64.28 s**, with the same deadlines.

## Paired results

[Per-call measurements](samples.csv) from 27 December 2026. The table shows median round duration and response times for the first hover. Baseline timeouts measure the wait for an error. They provide no successful hover latency.

| Sessions | CPU workers | Rounds per build | Round before → after | First hover median before → after | First hover p95 after | Exact replies before → after |
|---:|---:|---:|---:|---:|---:|---:|
| 1 | 0 | 3 | 2.79 → 2.78 s | 2.74 → 2.73 s | 2.78 s | 18/18 → 18/18 |
| 8 | 24 | 3 | 64.28 → 12.15 s | timeout → 10.83 s | 11.97 s | 120/144 → 144/144 |
| 12 | 24 | 1 | 97.70 → 34.07 s | timeout → 12.12 s | 33.28 s | 60/72 → 72/72 |

Two of the twelve first hovers in the largest round took 31.0 and 33.3 s. The largest round ran once. The p95 uses nearest rank, so with twelve samples it is the maximum.

### Warm calls

In the short eight-session runs, the median definition rose from 26.2 to 47.9 ms and the repeated hover from 12.3 to 29.6 ms. References fell from 65.3 to 52.5 ms. At twelve sessions, references rose from 184.2 to 202.6 ms. Warm timings varied between runs.

We also ran the driver with eight sessions and 24 CPU workers for 40 additional definition and hover pairs, after then before. The following measurements exclude the six startup calls. All 1,280 extra replies matched the reference. This separate follow-up suggests no persistent warm slowdown on this fixture.

| Request | Samples per build | Median before → after | p95 before → after |
|---|---:|---:|---:|
| Definition | 320 | 59.5 → 37.4 ms | 184.0 → 96.5 ms |
| Repeated hover | 320 | 67.6 → 35.0 ms | 221.8 → 144.7 ms |

## Method

Each scripted agent used a separate Octocode MCP process, memory store, Cargo workspace, and rust-analyzer instance. The sessions sent the same six requests in lockstep. First came hover on the declaration, then file diagnostics, hover on a call, definition, references, and hover on the declaration again. The CSV calls this last stage `cached` to identify the repeated input. It does not assert a cache hit. We compared the complete parsed JSON for each call to the corresponding successful call from an unloaded baseline. The repeated hover returned the original signature, diagnostics reported a clean file, definition found line 1, and references found the declaration and both calls.

The timer starts after MCP initialization and before the first LSP call. It includes server startup and excludes client teardown. Round duration includes the wait for the slowest session at each stage. In particular, the first diagnostic after a timed-out hover can include unfinished indexing. The eight-session order was before/after, after/before, before/after. The other trials ran before/after. CPU workers ran throughout timed calls. The one-minute load sample at the start can lag the actual workload. Other machine activity was uncontrolled.

The host had 12 logical CPUs and 32 GiB RAM, macOS 26.5.2 on arm64, Node 26.4.0, and rust-analyzer 1.99.0. Both binaries were native development builds. Their SHA-256 digests were

| Build | SHA-256 |
|---|---|
| Before | `f54b5d431e79a08495fb0c2492398ae465a515267b1202d56d5bbc9bb0047b71` |
| After | `f016053e6ffdc4cbb8ad58a99e61262e6556bc0ba354c0c8750db29758a61147` |

## Why this helps

rust-analyzer [schedules range highlighting](https://github.com/rust-lang/rust-analyzer/blob/master/crates/rust-analyzer/src/main_loop.rs) as latency sensitive. Its [macOS scheduling policy](https://github.com/rust-lang/rust-analyzer/blob/master/crates/stdx/src/thread/intent.rs) distinguishes that work from ordinary requests. On a saturated host, a cold foreground launch can use the position of the real request to start semantic processing without waiting for background cache priming. The optional request cannot supply a tool answer. See [configuration and overrides](../../../../docs/CONFIGURATION.md).

This measures small independent projects. Large workspaces, prewarmed servers, other operating systems, and model reasoning time are outside this comparison.

## Repeating a round

Run [the driver](run.mjs) from this directory with a frozen native binary, the session count, the number of CPU workers and optionally the number of additional warm definition/hover pairs. It emits JSON with all replies and timings. Use the same installed rust-analyzer and Rust standard library sources for both builds. Start with one session and zero workers. **24 workers can saturate this machine.** Run the load cases on a host reserved for benchmarking.

```sh
node run.mjs "$BINARY" 1 0
node run.mjs "$BINARY" 8 24
node run.mjs "$BINARY" 12 24
node run.mjs "$BINARY" 8 24 40
```
