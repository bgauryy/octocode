Load when choosing ownership/allocation models, diagnosing cache-locality bottlenecks, hunting memory/handle leaks, or selecting sanitizers and profilers.

# Memory, locality, leaks and profiling tools

## Ownership, allocation and hardware locality

- **Ownership & lifetimes:** Prefer unique ownership + scoped RAII (`Box`, `unique_ptr`, `Drop`) and borrowed slices/views (`&[u8]`, `string_view`) over defensive cloning. Break `Arc`/`Rc`/`shared_ptr` cycles with `Weak`; remember `Arc` synchronizes the refcount, not inner mutability, and GC never prevents data races.
- **Allocators:** Use **arena / bump** allocators for phase-scoped temporaries freed together, **slab / object pools** (explicitly reset before reuse!) for hot fixed-size objects, and fixed chunk buffers (`64 KiB`) for streaming large files in `O(1)` heap.
- **Hardware latency & layout:** L1 (~`1 ns`) → L2 (~`4 ns`) → L3 (~`10–40 ns`) → DRAM (~`50–100 ns`) → NVMe (~`10–100 µs`) → intra-DC RTT (~`0.1–0.5 ms`) → cross-ocean RTT (~`50–150 ms`). Favor contiguous arrays / SoA over pointer-chasing trees, batch syscalls/locks, and pad contended atomics to cache lines (`64 B` x86-64, `128 B` Apple Silicon).

## Diagnosing leaks in managed and native runtimes

A leak is **positive retention slope per repeated unit** (request, turn, reconnect, tab close) after forcing GC — never one large snapshot or a bounded cache warming to its cap:

1. **Drive `N >= 10` create → use → dispose cycles** in one process; assert flat counts of event listeners, timers, open FDs, sockets, and child PIDs.
2. **Diff two post-GC heap snapshots** (cycles `k` vs `2k`) and walk strong retainer paths back to the root anchor (module-level `Map`/`Set`, uncancelled `setTimeout`/`AbortSignal.timeout`, ignored unsubscribe return value, unawaited worker stream listener, or per-request keys never evicted).
3. **Repair at the owner:** Run teardown in `finally` / `Drop`, cap caches by **both** count and bytes (spill large snapshots to `0600` temp files), and verify flat post-GC slope in a regression check.

## Sanitizers and profilers (pair with tests/fuzzers reaching the path)

| Defect or question | Primary tools |
|---|---|
| Use-after-free, buffer/int overflow, uninitialized read, `unsafe` UB | **ASan + LSan + UBSan**, **MSan**, **Rust Miri**, Valgrind |
| Data races & lock contention | **TSan** (`-fsanitize=thread`), `go test -race`, JVM `async-profiler` lock mode |
| CPU, off-CPU & heap retention | Linux `perf`, macOS `sample`/Instruments, `heaptrack`, Go `pprof`, `py-spy`, Node `--cpu-prof` / `--heapsnapshot-signal`, flame graphs |
