Load when choosing sync vs async execution, threads, locks, atomics, memory ordering, streaming vs buffered results, or concurrency/rate throttling.

# Concurrency, async I/O, streaming and throttling

## Execution model selection

| Workload | Model | Critical hazard to prevent |
|---|---|---|
| Sequential CLI / job or low-concurrency I/O | Plain blocking sync code | Adding async where nothing overlaps complicates stack traces and cancellation for zero gain. |
| Thousands of concurrent socket/DB/HTTP waits | Async event loop, goroutines, or virtual threads | Never run CPU loops, sync fs/crypto, or `std::sync::Mutex` across `.await` on event-loop threads; offload blocking calls to a bounded pool. |
| CPU-bound parallel work | Thread/work-stealing pool (or processes under Python's GIL) sized to cores | Oversubscribing cores adds context-switch and cache-thrash latency. |

## Synchronization, locks and atomics

1. **Ownership first:** Prefer immutable sharing or message-passing channels/actors with **bounded queues** (unbounded channels hide memory blowups).
2. **Mutex before lock-free:** Protect multi-field invariants with a mutex; enforce **one global lock acquisition order**, never invoke unknown callbacks while holding a lock, and recheck predicates in a `while` loop on `Condvar::wait`.
3. **Atomics & ordering:** Use `relaxed` only for independent counters; pair `store(..., Release)` with `load(..., Acquire)` on the **same atomic** to publish initialized data; guard lock-free ABA/reclamation with generation tags (`epoch` / hazard pointers); verify with ThreadSanitizer / `-race` / Loom.
4. **Structured lifetime:** Propagate `CancelToken` / `AbortSignal` through every blocking/await point and join/reap child tasks or process groups before scope exit.

## Streaming vs buffered results and throttling

- **Lossless streaming:** Stream or cursor-paginate (`nextCursor` / `nextOffset`, never shifting SQL offsets) when output is large/unbounded or callers act incrementally; use line-delimited framing (NDJSON/SSE), honor write backpressure (`drain` / `pipeline`), emit explicit end/truncation markers, and stop upstream producers on client disconnect.
- **Throttling & backpressure:** Prefer **concurrency limits** (`in_flight ≈ throughput × latency` by Little's law) over fixed sleeps to protect internal capacity; share provider rate limiters across workers and pace from `429`/`503` `Retry-After` headers; cancel trailing debounce timers on teardown; measure queue wait separately from service time.
- **Durability proof:** Atomic temp-write + `rename` survives process termination (page cache); surviving power loss requires `fsync` on the file **and** parent directory.
