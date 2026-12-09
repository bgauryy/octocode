Load when choosing an in-memory or database lookup structure, index, sort, join, top-K, range-query structure, or bidirectional map.

# Data structures, indexes and sorting

## Lookup and index selection

| Need | Structure | Cost (`n` items, `m` key len, `k` results) | Critical caveat |
|---|---|---|---|
| Exact key → value | Hash map / hash index | `O(1)` avg, `O(n)` worst | Unordered; use keyed SipHash/ahash for untrusted keys to prevent collision DoS. |
| Key ↔ value (`1:N` reverse) | Bidirectional map (`Map<K,V>` + `Map<V,Set<K>>`) | `O(1)` avg set/get/delete, `O(r)` enumerate | Delete prior reverse entry on `set` reassignment; drop empty sets; guard both maps under one lock. |
| Equality, ranges & ordered scans | B-tree / B+ tree | `O(log n)` with high page fan-out | Default SQL index; index real query predicates and sort prefixes, not every column. |
| Concurrent ordered memtable | Skip list / ART | `O(log n)` expected / `O(m)` | Lock-free friendly (LSM memtables); ART adapts node fan-out (`4..256`) for cache locality. |
| Prefix / routing match | Radix tree / compressed trie | `O(m)` | Compress single-child chains to bound node memory. |
| Multi-valued JSON, arrays, tokens | Inverted index / GIN | Term lookup + posting-list intersection | Fast reads, heavier write amplification; multi-term cost follows posting-list length. |
| Append-only time-correlated blocks | BRIN / zone maps | Scans matching block min/max ranges | Tiny footprint, but useless unless physical row order correlates with the column. |
| Approximate vector / similarity | HNSW / LSH | Sub-linear (tunable `M`, `ef`) | High RAM; tune recall vs latency and handle tombstones/compaction on deletes. |

## Sorting, joins, top-K and range aggregates

| Problem | Preferred choice | Cost & watch point |
|---|---|---|
| In-memory sort | TimSort (stable, natural runs) or Introsort (unstable, `O(1)` stack) | `O(n log n)` worst; use radix sort `O(d(n + b))` for fixed-width integer/byte keys. |
| Larger-than-RAM sort | External merge sort (`⌈log_F(runs)⌉` passes at fan-in `F`) | Sequential I/O bound; size runs to available RAM buffer. |
| Top-K / k-th element | Size-`k` min-heap (`O(n log k)`) or Quickselect (`O(n)` avg) | Avoid `O(n log n)` full sort when `k << n`. |
| Equijoin vs sorted join | Hash join (`O(n + m)`, build on smaller input; spill through Grace hash) | Use sort-merge when pre-sorted or non-equi; nested-loop only when outer is tiny + inner indexed. |
| Range queries with updates | Prefix sum (`O(1)` query, static), Fenwick (`O(log n)` invertible ops), Segment tree (`O(log n)` min/max/lazy range) | Union-find gives `O(α(n))` connected components without splits. |

Compute binary-search midpoints as `lo + (hi - lo) / 2`. Asymptotic bounds ignore cache misses, skew, and I/O ([memory and resources](memory-and-resources.md)).
