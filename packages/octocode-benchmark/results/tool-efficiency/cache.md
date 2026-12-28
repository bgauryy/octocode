# Cache health and classifier review

The important distinction for an agent is whether it is resuming a saved result, repeating a lookup or asking a new question. Follow an issued display cursor verbatim to finish a response. To check present state after an edit, start a fresh lookup. A provider cache hit does not mean an LLM prompt was cached.

## Where repeat work went

These are provider request counts from separate CLI processes using `--stats`, an empty home per tool, then a second read in that same home. Counts include work inside the tool, so one query can send several requests or share a lookup internally. Host build `2e2a90fdca73` includes the cache fixes and precedes the split-row schema repair. The eight samples use the offline corpus, one valid single-row request per tool. They measure this fixture mix only. They are not model token counts, hit rates for a real installation or a timing benchmark.

| Tool | First | Repeat | What protects the answer |
| --- | ---: | ---: | --- |
| ghSearchRepo | 1 | 0 | Search scope and sort, bounded search freshness. |
| ghSearchCode | 1 | 0 | Search query and scope. Pin a follow-up read to the resolved commit when available. |
| ghGetFileContent | 1 | 0 | Path, revision, representation and link checks. |
| ghStructure | 2 | 0 | Tree at the requested revision. A cut tree cannot prove absence. |
| ghSearchHistory | 2 | 0 | Query, page and history scope. Mutable lists have a short freshness window. |
| ghGetHistoryItem | 2 | 0 | Item, revision and section. Mutable responses may need revalidation. |
| artifactSearch | 5 | 0 | Registry, credential context, URL, representation and freshness. |
| securityCheck | 16 | 0 | OSV request body including page tokens, record ID and version. |
| **Total** | **30** | **0** | The earlier binary also sent 30 then 0. The change improves correctness and accounting. |

Seven recorded cache-disabled comparisons repeated the original work without reuse. The offline ripgrep recording lacked the parent-tree request that bypass requires. Live checks closed that gap on [ripgrep](https://github.com/BurntSushi/ripgrep/blob/3e85c6c148fdce38a99ceeb9d2780dc7b03b4a4f/crates/core/main.rs) and [changesets](https://github.com/changesets/changesets/blob/8c065c4313e06e13ce48d6681aa9a253d69f655f/packages/cli/package.json). Two MCP reads and two CLI reads per mode per repository returned identical file data. After MCP warmed each isolated home, each CLI read sent zero requests with caching enabled and two with caching disabled.

| Other tool | Reuse boundary and agent action |
| --- | --- |
| ghCloneRepo | A pinned commit and linked worktree are separate from provider response storage. Check the revision before using the checkout for local follow-ups. |
| localSearch | File and ignore state, scope and read policy matter. Search once, read only selected paths and spans. Reissue a search after edits. |
| localFetch | A retained streamed scan can serve an unchanged selector. Disabling caching now bypasses it on new calls while preserving the ability to finish issued pages. |
| structureSearch | A disabled cache no longer looks up or publishes a first-page shortcut. Directory, outline and match work still obey source freshness. |
| lspSearch | A location walk is keyed by snapshot and read policy. Two clients sharing a worker cannot replace each other's retained walk by asking about the same sites with different policies. |
| clasify | Reuse is bounded to the evaluator and the exact prepared provider request and context window. Details below. |
| graphBuild | Reuse compatible build checkpoints and snapshots. A changed source or access policy requires validation. |
| graphQuery | Query the intended snapshot and inspect freshness. A retained snapshot alone cannot establish that the current worktree still matches. |

## Failures and impact

- **Repeated metadata.** With separate CLI and MCP homes in the same workspace, the LSP worker replaced a retained walk on each alternating call. Before the fix, MCP repeated the same warning and workspace root seven times. Afterward both clients stated them once. The same seven pages and eight reference sites used 1,029 → 885 normalized MCP reply tokens. This counts compact JSON using o200k_base with issued cursor strings and expiries replaced by stable labels. The fixture is `sem/core.js`, references to `core`, limit 1, responseChars 400.
- **Malformed provider answers.** An HTTP success with invalid OSV batch data could prevent a retry from recovering for five minutes. Validate the number and shape of answers before storing, evict a bad retained body and preserve valid siblings. A warm securityCheck now accounts for 16 reused reads in the sample, previously 8. A registry rate limit counts as a sent request even when stale fallback is allowed.
- **Cache bypass.** Fresh calls to localFetch, structureSearch and clasify could still benefit from earlier work with caching disabled. The fix separates reusing an earlier answer from finishing a saved page or sharing identical work inside one call. Disabling reuse can increase provider costs.
- **Unreachable classifier sections.** A 22-range, nine-question evaluation could fail validation after its answer keys had already been sent. The output contract now allows an empty answer placeholder only in split evaluations with sections. The [runtime test](../../../octocode-native/crates/runtime/tests/runtime_clasify/pages.rs) recovered all 198 section cells exactly once for both a direct source and a named resource, with no additional provider calls for display pages.

On the rebuilt binary `ab0a2caa0213`, the same 22 ranges and nine questions ran as a direct source and as two resource names for that same file, in both summary and details, with caching enabled and disabled. Each row below aggregates four walks. The CLI joined the same evidence using `--all-pages`. Each mode recovered 3,564 question-and-range cells per client across the twelve walks, with no extra MCP inference calls on display continuations.

| Page target in UTF-16 units | MCP pages, cache on | MCP pages, cache off |
| --- | ---: | ---: |
| Default | 8 | 8 |
| 2,000 | 35 | 30 |
| 900 | 117 | 92 |

The two modes can have different usage and warning fields. These counts measure page volume, not a cost or speed advantage for disabling caching.

## How to use clasify

Use exact search, ranges or literal `matchString` for known text. Use a classifier when a semantic decision would change what you read. Preview a narrow question on the selected source, check the scope and request ceiling and approve only the intended work. Inspect `next.read` and `next.readUnsettled` where offered. A low score, omitted match, unread page or failed classification is not proof of absence.

| Loopback provider, four workloads | Preview | First evaluations | Identical repeats |
| --- | ---: | ---: | ---: |
| Cache enabled | 0 | 4 | 0 |
| Disabled, earlier binary | 0 | 4 | 0, incorrect reuse |
| Disabled, corrected | 0 | 4 | 4 |

Each mode used its own MCP process. The four workloads were literal text, two named files, sections across files and localSearch hits. Following all five offered source reads and saved details links sent zero additional requests in each mode. Changing the literal or the question sent a new request in either mode. These are HTTP requests counted by a stand-in provider, with no paid inference. The [classifier guide](../../../../docs/OCTOCODE_CLASIFY.md) covers models, egress, image and URL sources, coverage, budget stops, retries and saved reads. The suite tests provider behavior and output structure. It cannot establish semantic accuracy on a real model.

The evaluator has separate single and grouped stores, each bounded to 256 entries and 4 MiB of charged weight. Charging the greater of estimated retained size and serialized answer bytes can evict large object trees earlier. After eviction, a fresh evaluation can bill again. Cache clearing invalidates both. A reused answer carries no new billed tokens, retry cost or old request IDs. Replaying a saved page can still show the original usage. Reaching previously unread evidence can cost more.

## Storage and library decision

A read-only metadata scan of the configured cache found 53,652 regular files totaling 300.2 MiB of logical bytes, none with modification times older than 30 days. Of 9,679 empty files, 9,615 had the lock suffix and 64 were under pinned CLI storage. The active provider directory accounted for 165.3 MiB, local indexes 55.4 MiB and structural outlines 16.7 MiB. A second versioned provider directory held 62.9 MiB. This build does not select that directory as its active provider store. Other installed versions could still need it. No user files were removed. File sizes alone cannot establish corruption, a memory leak or an eviction rate.

Keep the existing [shared memo](../../../octocode-native/crates/io/src/memo.rs), byte budget, expiry and per-key coordination. The [S3-FIFO design](https://s3fifo.com/) favors quick eviction of one-hit reads, relevant when one large repository scan competes with repeated small queries. Distinguish disk retention from freshness and durable graph data from response caching. Memory-only storage still permits reuse. Disabling caching bypasses fresh lookups, while saved cursors have a separate lifetime.

- [Chromium partitions its HTTP cache](https://developer.chrome.com/blog/http-cache-partitioning/) by request context as well as URL. Octocode likewise needs the applicable workspace policy or provider origin and credential context in addition to the apparent query.
- [VS Code shares pending work](https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/base/common/cache.ts) and cancels and resets it on disposal. Keep that lifetime explicit for new workers. A failed request must allow a fresh attempt.
- [Moka](https://docs.rs/moka/latest/moka/sync/struct.Cache.html) supports coalesced loads and [TinyLFU admission](https://docs.rs/moka/latest/moka/policy/struct.EvictionPolicy.html). [quick_cache](https://docs.rs/quick_cache/latest/quick_cache/) supports weighted entries and coordinated loading. Neither was added. The comparison below covers hot reads and scans under equal payload budgets. A replacement decision would also need edits, simultaneous misses, cancellation and oversized answers, measuring provider work, resident bytes, evictions, tail latency and exact replay. None of those libraries determines whether a stored answer is valid for a different policy.

## Rust follow-up and cache trade-offs

The classifier uses one request-scoped map and one synchronization path for direct and packed evaluations. The request and the evaluator cache share immutable successful answers. A reader copies data for its own reply outside the store lock. Sizing and releasing evicted payloads also happen outside that lock. Failures stay request-local. A packed failure preserves successful sibling cells. Only the first identical row reports the provider receipt, including retry and request IDs.

An evaluation with the same provider payload but a different required question count could incorrectly reuse a one-cell result for two required cells. The [regression](../../../octocode-native/crates/tool-clasify/src/judgment/tests/shared.rs) reproduced that mismatch. Required question count now partitions reuse. The [store tests](../../../octocode-native/crates/tool-clasify/src/judgment/reuse/tests.rs) exercise shared ownership, independent eviction and a dense object that fits the wire limit but exceeds the memory estimate. Heap accounting is an estimate, not an RSS ceiling.

| Workload | Earlier | Revised |
| --- | --- | --- |
| structureSearch first page, same workspace with policies A/B/A/B | 4 walks | 2 walks |
| localFetch repeated paginated literal match, verified 3,199,713-byte file | 3,527,393 source bytes read | Reads only the selected windows, below the file size |
| localFetch fresh wide-line reads with caching disabled | Second read reused 65,536 bytes of edge lookup | Fresh reads redo the lookup, pinned continuations can reuse it |
| Two package walks referring to one advisory revision | Two decoded copies | One shared payload with the same one POST and one GET |
| Resumed package lookup with a newer alias | Older record won by arrival order | Newer comparable modification time wins, equal or incomparable stamps preserve the first record |
| Unchanged image in a split provider request | Copied through a temporary JSON structure | Moves through screening into the selected question |

The local shortcuts require matching source proof. A changed file invalidates the lookup. The repeated-match result applies to a scan retained for pagination. It says nothing about hit rates on one-page searches.

### Same-trace comparison

Keep S3-FIFO for the shared memo. In a scan-heavy workload the cost of reloading a hot item is important. If every miss were cheap, quick_cache would be attractive. These are medians of 12 balanced fresh-process release runs per implementation on an Apple M2 Pro. The budget is 4 MiB of weighted payloads. Nanoseconds per operation include maintenance and payload creation on misses, with no network or disk miss cost. Peak RSS is for the entire process.

| Trace | Implementation | Hot hits | ns/op | Peak RSS, MiB |
| --- | --- | ---: | ---: | ---: |
| Hot | Octocode S3-FIFO | 262,144 | 43.6 | 4.73 |
| Hot | Moka 0.12.16 | 262,144 | 77.0 | 4.44 |
| Hot | quick_cache 0.6.14 | 262,144 | 10.3 | 4.14 |
| Mixed | Octocode S3-FIFO | 262,144 | 129.7 | 9.64 |
| Mixed | Moka | 262,144 | 197.9 | 7.23 |
| Mixed | quick_cache | 261,658 | 54.6 | 7.44 |
| Scan | Octocode S3-FIFO | 8,192 | 413 | 9.63 |
| Scan | Moka | 7,731 | 666 | 9.45 |
| Scan | quick_cache | 891.5 | 211 | 8.57 |

Each trace warms 1,024 hot keys over four sweeps. Eight measured rounds rotate hot keys by `(i × 997 + round) mod 1024`. A hot round accesses 32,768 hot items. A mixed round accesses 8,192 unique new items, each followed by four hot lookups. A scan round accesses 8,192 unique new items before revisiting the hot set once. The high nibble of the key multiplied by `0x9e3779b97f4a7c15` modulo 2⁶⁴ selects the payload size. Buckets 0–7 use 256 bytes, 8–11 use 1 KiB, 12–14 use 4 KiB and 15 uses 16 KiB. Values are shared byte vectors. Moka flushes pending work at round boundaries and before scan probes. quick_cache starts with an estimate of 1,928 items. Defaults for sharding and hashing differ, and warm-up did not always fill quick_cache's full hot set. This single-threaded comparison cannot predict parallel throughput or tail latency.

### MCP memory and repeat reads

Each trial used a new MCP process and home. A file contained 120 TypeScript lines calling `runTask`. Twelve evaluations each asked three distinct questions about the localSearch hits. The repeat used the same questions and followed every page. Both builds returned the same line and answer digest across 24 pages, 1,440 hits and 4,320 answer cells per phase. Each cold phase sent 24 requests to a local stand-in provider. Every repeat sent zero. This tests reuse and evidence integrity without paid inference.

The table shows medians from six trials per build per condition in mixed order. RSS is the highest MCP process sample taken after a complete evaluation in each trial. It excludes separate processes and can miss transient peaks.

| Conditions | Host | Cold phase, ms | Repeat, ms | Sampled RSS, KiB |
| --- | --- | ---: | ---: | ---: |
| Concurrent checks | Earlier | 3,711.5 | 1,652.5 | 45,184 |
| Concurrent checks | Revised | 3,394.5 | 2,257.5 | 45,464 |
| After checks | Earlier | 4,141 | 2,731 | 45,232 |
| After checks | Revised | 4,418.5 | 1,795.5 | 45,624 |

The timing differences reversed between rounds. Sampled memory increased by 280 and 392 KiB. The tests demonstrate less duplicated work in specific paths. They do not establish lower process memory or a consistent speedup.

All 18 gates passed on the revised source, including 12,156 Rust tests across the two test runners, 2,199 core tests and 277 config tests. The separate full CLI and MCP run on host `7c5341d9823a` covered 61 cases and 1,279 checks with zero failures or unverified checks. It replayed 374 recorded provider answers. The [live GitHub research comparison](research.md) used the earlier host and reports model usage separately.
