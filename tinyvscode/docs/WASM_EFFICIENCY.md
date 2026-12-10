# Wasm efficiency and resource review

Reviewed on 10 December 2026 against the local implementation and wasmi 2.0.5. Keep the existing engine for now: the measured small-module calls are inexpensive. The follow-up fixes plugin file reads to enforce their existing limit during the read. Resource-budget policy and engine selection remain unchanged.

## Measured execution

The new [opt-in release profiler](../crates/tiny-plugin/src/tests/profile.rs) runs real binary Wasm through the production evaluator and a shipped plugin. Inputs and outputs are asserted; timings are observations, not CI thresholds. The isolated run uses one test thread so other tests cannot churn the shared module cache.

| Path | Median | p95 |
|---|---:|---:|
| Forty distinct small pure modules, first evaluation | 6.833 µs | 16.750 µs |
| Cached pure module, fresh Store per invocation, 2,000 calls | 1.416 µs | 1.542 µs |
| Same module with 60 KiB copied input, 1,000 calls | 2.333 µs | 2.542 µs |
| Persistent summary plugin, 2,000 calls | 4.875 µs | 6.333 µs |
| Read manifest/module, instantiate, call and drop, 100 cycles | 93.625 µs | 105.000 µs |

The persistent guest stayed at 18 linear-memory pages, or 1,179,648 bytes. Existing buffer-reuse checks also passed: 100 warm-up calls followed by 1,000 repeated calls on shipped examples. The release suite passed 60 unit tests, including the profiler, and four integration tests. Focused strict Clippy passed. Logs are under `.octocode/tmp/wasm-efficiency/` in the parent checkout; final timing evidence is `profile-isolated.log`.

These are engine/host-boundary measurements, not UI E2E, hardware-independent guarantees, disk-cold benchmarks, heavy numerical-kernel throughput, or proof of zero host leaks. The cold-module fixture is deliberately tiny; the 60 KiB fixture copies input but does not parse it. No filesystem cache was flushed. Guest page stability does not establish flat process RSS or file-descriptor counts.

Run from `tinyvscode` using the shared build queue:

```bash
OCTOCODE_LANE=wasm-efficiency node ../packages/octocode-native/scripts/build-slot.cjs -- cargo test --release -p tiny-plugin profile_real_wasm_calls_and_lifetimes -- --ignored --nocapture --test-threads=1
```

## Existing strengths

- [Persistent plugins](../crates/tiny-plugin/src/running.rs) cache typed exports and memory handles. Each plugin owns its Store; repeated calls avoid export lookup and signature checks.
- [Pure evaluation](../crates/tiny-plugin/src/eval_pure.rs) shares an Engine/Linker and compiled-module cache, but creates a fresh Store for each request. Keep that isolation unless reset semantics are proved equivalent.
- [Host calls](../crates/tiny-plugin/src/linker.rs) reuse scratch strings and discard oversized scratch allocations instead of retaining them indefinitely.
- [Workers](../crates/tiny-core/src/plugin_host/worker/mod.rs) execute away from the UI, refuse a full 64-job queue, coalesce replaceable state and tag replies by generation.
- [Package hashing](../crates/tiny-plugin/src/sig.rs) reuses one 64 KiB streaming buffer. There is no reason to load an entire package into RAM to hash it.

## Findings and proposed order

The read-bound fix is implemented; the remaining rows are proposed work.

| Priority | Finding | Proposed change and proving check |
|---|---|---|
| 1 | Both Store builders limit memory bytes and table count, but omit `table_elements`. Wasmi leaves elements unlimited by default. | Establish a shared resource budget covering table elements and linear memory; test initial oversized tables, growth refusal and recovery after a refused call. Avoid a guessed cap disconnected from the product's memory budget. |
| Fixed | `runtime::read_bounded` previously checked path metadata, then called unrestricted `fs::read`. | Open once, inspect that handle for early rejection, then read at most the limit plus one sentinel byte. A deterministic stream test checks exact-limit success, zero limits and over-limit rejection without consuming the rest of the stream. Existing oversized-manifest coverage exercises the file loader. |
| 2 | Each compiled-module cache caps entry count at 16, not aggregate retained bytes. Concurrent misses can compile and insert duplicate content. | Add byte accounting and recheck the key at insertion. Measure compiled-memory amplification; encoded byte count alone is not a precise compiled-heap budget. Test concurrent same-key loads and mixed-size churn. |
| 2 | The worker queue bounds job count, while jobs and replaceable state own variable-sized strings. | Account for queued payload bytes at admission, preserve explicit refusal, and keep latest-wins state where semantically valid. Test large selections and stop/reload while saturated. |
| 2 | `PluginWorker::stop` signals rather than joins; a running guest/host call can finish later. Fuel is not a wall-clock deadline for blocking host I/O. | Trace cancellation through host operations and expose completion acknowledgement. Test stop during a blocked host call; never join a blocked worker on the UI thread. |
| 3 | Packaged hook loading verifies the package tree before reading the selected module on each call. | Measure package verification separately. Cache only with an immutable, verified package identity and reliable invalidation; a path/mtime shortcut must not bypass tamper checks. |

The first table finding follows the actual builders in [Running](../crates/tiny-plugin/src/running.rs) and [eval_pure](../crates/tiny-plugin/src/eval_pure.rs), plus the [wasmi limit contract](https://docs.rs/wasmi/latest/wasmi/struct.StoreLimitsBuilder.html), whose opened page identifies version 2.0.5. Memory limits apply per linear memory, and table-element limits are separate. This is not a total process-heap limit.

## Rust, GC and OS choices

**Build settings: benchmark the workload before changing size policy.** The [host release profile](../Cargo.toml) already uses `lto = "fat"`, one codegen unit, stripped symbols and `panic = "abort"`; `tiny-plugin` favors size with `opt-level = "z"`. Shipped Rust guests, such as [summary](../examples/plugin-summary/Cargo.toml), use `opt-level = "s"`, LTO and stripping. Compare `s`/`z` with speed-oriented builds on substantial guest workloads before changing defaults. A `wasm-opt` pass is another candidate, not a measured improvement here: validate the exact optimized artifact, retain ABI/import checks and sign only the final bytes.

**Ownership before GC tuning.** Rust manages ordinary host allocations through ownership and destructors; adding a garbage collector is not the remedy for retained caches, queues or `Arc` cycles. Wasmi's Store owns runtime data. A persistent guest still needs correct guest-side buffer reuse; freeing a guest allocation for reuse does not mean its committed linear-memory pages shrink. Track live resources and retention across load/use/unload, separately from allocator RSS. [Rust ownership](https://doc.rust-lang.org/book/ch04-01-what-is-ownership.html), [wasmi Store](https://docs.rs/wasmi/latest/wasmi/struct.Store.html).

**Reads: preserve bounded, reusable buffers.** Use buffering for repeated small reads, not as a blanket wrapper around resident byte slices or a single bulk read. The standard library explicitly excludes those cases from BufReader's benefits. Preserve the bounded-read fix above and profile signed-package reads before introducing another buffering layer. [BufReader](https://doc.rust-lang.org/std/io/struct.BufReader.html).

**Mapping: reserve it for a proven immutable workload.** File-backed mmap is not a safe default for editor files that other programs can change. The mapping API requires an unsafe contract around external modification. Immutable content-addressed artifacts are a better experiment, but still require lifetime and platform checks. Keep the current crate's safe-Rust boundary. [memmap2 safety](https://docs.rs/memmap2/latest/memmap2/struct.MmapOptions.html).

**OS advice: measure per platform.** Linux sequential/read-ahead advice can help large scans, but it is advisory and can harm random access or competing workloads. Keep it outside shared cross-platform assumptions; no Linux result was measured on this Mac. Existing streaming reads already let the OS page cache work. [Linux file advice](https://www.man7.org/linux/man-pages/man2/fadvise64.2.html).

**JIT, pooling and copy-on-write: an experiment, not an automatic upgrade.** Wasmtime supports pre-instantiation, pooling and CoW memory initialization. Pooling reserves resources up front and retains them for reuse. Its strongest case is repeated large instances or sustained CPU-heavy kernels; these tiny-module measurements do not establish a benefit. Compare release size, cold start, peak RSS, teardown and realistic compute throughput before adding a second engine. [Wasmtime fast instantiation](https://docs.wasmtime.dev/examples-fast-instantiation.html).

**Allocator, SIMD and threads: defer until attributed.** First distinguish hashing, serialization, host I/O, guest execution and queue wait. Reuse owned buffers and immutable shared snapshots before introducing arenas or a global allocator change. Test SIMD on real kernels, not empty ABI calls. A shared worker pool needs evidence that many dedicated plugin threads are costly and a plan for blocking host calls; it is not automatically faster.

## Research confidence and gaps

High confidence: current code structure, separate table bounds, BufReader and mmap contracts, and the measured fixture results. Unresolved: full-process Wasm retention under varied modules, aggregate cache bytes, signature-verification cost, cancellation during every host operation, many-plugin saturation, Linux/Windows I/O behavior and heavy-compute engine comparison. No speedup is claimed without a before/after run.

The research plan and four mechanically verified claim-ledger entries are retained under `.octocode/tmp/octocode-brainstorming/wasm-efficiency/`. User-origin options were Rust practice, OS support, reads, GC and resource management; code inspection supplied the budget/read/cache findings; vendor documentation supplied the pooling/CoW alternative and its tradeoff.
