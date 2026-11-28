Load when deciding whether and what to cache, designing cache keys, freshness and invalidation, or caches shared across processes.

# Data systems: cache keys and freshness

## Decide first

Cache an answer only when it is reused, costly to recompute or fetch, and safe to serve slightly late. State the hit ratio expected on the real access pattern, the staleness each reader accepts, and the memory or disk bound. After shipping, measure all three: hit ratio, eviction rate and the age of served entries.

## Keys and correctness

| Rule | Why | Common miss |
|---|---|---|
| The key holds every input that changes the answer | Requests that differ only in an omitted input share one answer | Locale, version, feature flags, query normalization, page size |
| Partition by identity or tenant | One caller's answer must never reach another | A saved reply read back under another credential; a resume check that derives the identity differently from the request that saved it |
| Cache failures and partial answers on purpose, or not at all | A transient failure served from cache becomes a lasting one | "Not found" cached without a short TTL; a timeout or rate limit cached as the answer |
| Bound entries and bytes | An unbounded cache is a leak with a hit ratio | No per-entry size limit, so one large value evicts many small ones |
| Version the stored format | A new build reads entries an old one wrote | A format change without a version in the key or value |

## Freshness and invalidation

| Technique | How it works | Trade-off |
|---|---|---|
| TTL expiry | Drop or refetch an entry after a fixed age | Synchronized expiry stampedes the store: add jitter |
| Revalidation | Keep the entry and ask whether it changed: ETag with `If-None-Match`, or `Last-Modified` with `If-Modified-Since`; `304 Not Modified` keeps it | One round trip with little transfer; some APIs (GitHub) do not count a 304 against the rate limit |
| Stale-while-revalidate | Serve the stale entry and refresh in the background | Readers see data one refresh old |
| Stale-if-error | Serve the stale entry while the origin fails | Hides outages: bound how stale |
| Event invalidation | The writer updates or deletes the entry on change | A lost or reordered invalidation leaves a stale entry: pair it with a TTL |

State the staleness a read accepts, who invalidates, and what happens when an invalidation is lost.

## Levels and processes

- An in-process cache belongs to one process: workers or a long-lived server process share nothing unless the cache is shared (disk, a cache server), and a shared one applies the same key and identity rules in every process.
- Two levels (an in-process cache over a shared one) need a bound on how stale the near copy gets after the shared one changes: a short TTL, or invalidation sent to every process.

Eviction and admission policies, and read or write strategies: [caching](data-systems-caching.md).
