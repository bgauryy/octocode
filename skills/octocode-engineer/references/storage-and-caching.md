Load when designing caches, storage engines, approximate sketches, replication, partitioning, or distributed data consistency.

# Storage engines, caching and distributed data

## Caching: keys, freshness, eviction and stampedes

- **Key correctness:** Include every input that changes the output (version, locale, flags, page size) **plus** caller/tenant identity so one user's data never leaks to another; bound both entry count and per-entry byte size; avoid caching transient errors without a short negative TTL.
- **Strategies & invalidation:** Cache-aside (app loads on miss, deletes/versions on write + TTL fallback for lost invalidations); `ETag`/`If-None-Match` (`304`) revalidation; `stale-while-revalidate` for latency; write-behind only with a durable WAL/queue.
- **Eviction & stampede defense:** Prefer **W-TinyLFU** or **2Q/ARC** over plain LRU when scans occur (one full scan flushes LRU); prevent hot-key miss storms with **single-flight request coalescing** and **jittered TTLs**. Bound near-cache staleness in multi-tier (in-process + Redis/disk) setups.

## Storage engines and the RUM trade-off

Read, write, and space amplification cannot all be minimized simultaneously:

| Engine / format | Fit | Amplification & operational watch |
|---|---|---|
| B-tree + WAL + MVCC | Balanced OLTP point reads, ranges, transactions | In-place page updates cause random writes; MVCC requires vacuum/GC of dead tuples; `fsync` policy sets durability vs latency. |
| LSM tree (WAL → MemTable → SSTables + Bloom) | Write-heavy ingestion, append streams | Sequential writes; leveled compaction bounds read/space amp at higher write amp (size-tiered flips the trade-off). |
| Columnar + dictionary/RLE/delta + zone maps | Analytical scans and aggregations (OLAP) | Keep off OLTP primaries; expensive point updates unless paired with delta/merge trees. |

## Probabilistic sketches (state error bound before adopting)

- **Membership:** Bloom filter (~`9.6` bits/item at `1%` FP, zero FN, no delete) or Cuckoo filter (supports delete of inserted items).
- **Cardinality & frequency:** HyperLogLog (`~1.04/√m` error, `12 KiB` → `0.81%`, mergeable); Count-Min Sketch + min-heap / HeavyKeeper for top-K heavy hitters.
- **Streaming quantiles:** **KLL** or **t-digest** — always merge sketches across hosts; **never average p99 values**.

## Partitioning, replication and distributed invariants

- **Partitioning:** Hash/consistent/rendezvous hashing spreads load evenly (loses range scans); range partitioning preserves scans (salt monotonic timestamp keys to avoid hot shards).
- **Consistency & atomic side effects:** Pick strong vs causal/eventual consistency per invariant (CAP/PACELC); use **transactional outbox** (never dual writes) + **idempotent/inbox consumers**; scope **idempotency keys** per `(client, operation)` across the retry window; guard leader leases with monotonic **fencing tokens** validated by storage.
