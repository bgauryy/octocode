# Shared binding context and export memory retest

**The default build now preserves whole-scope Go and TSX evidence. Native export reuse lowers memory in repeated-query batches; full-build peak memory remains mixed.** The engineering assessment stays **8/10 overall, 9/10 for the graph skill**. These are review judgments, not accuracy percentages or a claim of product leadership.

## What changed

| Owner | Change | Verified behavior |
|---|---|---|
| Saved build planner | One native semantic snapshot; package boundaries schedule export work | Default and whole modes preserve the same bindings |
| Export writer | Await compressed persistence before reading the next page | Compression queues cannot grow without backpressure |
| Native query runtime | Reuse authenticated immutable evidence/topology tables; keep readers and budgets local | Identical answers, fewer repeated decodes and lower batch memory |
| LSP cache | Include the complete snapshot context | Rebuilding binding context invalidates prior empty answers too |
| Java linker | Filter scope-selected candidates by structural argument count, including varargs | Wrong-arity alternatives disappear; same-arity type alternatives remain candidates |
| README and skill | Explain scope, freshness, continuations, PR diff and native CLI discovery | Package documentation checks execute 22 examples through 25 pages |

A native scope refusal still refines into separate snapshots. The saved binding-scope field then says `partitioned`, with explicit partial coverage. This is a disclosed limitation, not a completeness guarantee for arbitrary repository sizes.

## Fresh saved builds

Four balanced before/after pairs per scope on identical archived revisions, with LSP off and separate absent native/settings/cache directories for every fresh sample. Each fresh build is followed by its own unchanged rebuild. Both native binaries use the optimized profiling profile. Times below are medians; ranges retain every valid sample.

| Scope | Selected caller files | Fresh seconds, before → after | Fresh range, before / after | Unchanged seconds | Child peak MiB |
|---|---:|---:|---|---:|---:|
| go | 76 → 81 | 13.57 → 9.24 | 13.18–28.49 / 8.64–26.40 | 2.23 → 1.57 | 681.0 → 731.4 |
| java | 274 → 274 | 5.67 → 3.84 | 5.44–9.39 / 3.55–4.63 | 1.35 → 1.03 | 541.9 → 364.6 |
| tsx | 26 → 52 | 6.70 → 3.37 | 5.68–6.97 / 3.25–3.83 | 1.25 → 1.05 | 310.2 → 351.8 |

The first completed fresh pair also shows the reduced work: Go native builds **7 → 1**, graph query calls **93 → 20**; TSX native builds **7 → 1**, graph query calls **61 → 19**. Sharing the binding scope eliminates repeated per-partition graph work and reconstruction. These work counts help explain the measured speed gains.

All 24 fresh builds and 24 unchanged rebuilds completed. The new fresh result was faster in all twelve matched pairs. Median fresh time fell about 32% for Go, 32% for Java and 50% for TSX. This is a scoped observation: Go and TSX now perform more complete binding work, while Java emits fewer incompatible overload candidates. Java saved call rows changed from 53,099 to 17,213; this is not evidence loss scored as a speed win, nor a type-correct overload gold set.

Go and TSX child peak memory increased about 7% and 13%; Java decreased about 33%. Child high-water RSS is not total simultaneous process-tree memory. The process-tree sampler observed unreadable processes, so its saved-build totals are excluded. Socket binding is denied in this environment: saved builds use process fallback, which cannot share a native runtime cache across separate processes. OS page cache and unrelated host activity were uncontrolled; the slow fourth Go pair remains in the results.

## Equal-evidence native export

Five distinct witness queries covering twenty selected source files run in one native runtime. Four balanced pairs per language reuse existing snapshots. Every result reconstructs the same complete evidence, including occurrence rows; no remaining continuation or count mismatch is accepted.

| Scope | Evidence rows per batch | Median milliseconds | Median child peak MiB |
|---|---:|---:|---:|
| go | 1,540 | 207.9 → 195.3 | 190.4 → 89.7 |
| tsx | 400 | 99.4 → 100.0 | 96.9 → 59.2 |

Batch memory fell about 53% for Go and 39% for TSX. TSX wall time is effectively unchanged in this small sample. Cache tests additionally verify zero repeated node decoding, independent readers/budgets, policy isolation, freshness, manifest changes, corruption detection with preserved timestamps, cancellation and retained-borrower accounting after eviction. The cache uses the engine memory budget and idle expiry; active borrows stay charged. It does not cap transient decode allocations or process RSS.

## Completeness and controlled checks

| Scope | Complete witness occurrences | Complete declarations | Result |
|---|---:|---:|---|
| Go | 66,269 | 25,357 | Default equals both old and new whole-scope exports |
| TSX | 44,694 | 5,833 | Default equals both old and new whole-scope exports |

Equality compares occurrence multisets, including duplicate occurrences, confidence, resolution detail and source ranges, after reconstructing original response pages. Persisted calls, imports, symbols and files also match. Public selected caller answers complete through the frozen JavaScript API; native export receipts cover 19/18 default pages versus 14 whole-mode pages. Small-budget exploratory public walks were stopped and are not counted as completed checks; the accepted full walks use a larger supported delivery budget and follow every continuation.

- The frozen eight-target TypeScript checker fixture still yields **138/138 expected sites, zero false positives**. This narrow fixture does not establish whole-language accuracy.
- The two-package TSX fixture preserves imported receivers, class fields and global declared types; a local shadow receiver remains separate.
- The Go fixture preserves module-import ownership and the local shadow control. Its tiny export plan has one partition, so real-source Go evidence establishes the cross-partition comparison.
- Go build-tag alternatives remain explicitly ambiguous in native unresolved evidence.
- Java controlled calls retain candidate counts **2, 2, 1** for two same-arity typed overloads and one two-argument overload. All remain medium-confidence syntax candidates. Argument-type overload resolution remains open.

## Fifteen language workflows

All workflows, selected caller-page walks and unchanged-native reuse checks completed. Selected text-oracle recall and precision are unchanged across the paired pins. Java linked-site count changes from 16,114 to 16,074 as incompatible arities are rejected; all other linked-site counts are unchanged. Single-run ingest timings below are diagnostics, not the paired speed benchmark.

| Probe language | Recall before → after | Precision before → after | Linked sites before → after | Ingest ms before → after |
|---|---:|---:|---:|---:|
| asm+c | 1.000 → 1.000 | 0.889 → 0.889 | 6,472 → 6,472 | 1900 → 1134 |
| c | 1.000 → 1.000 | 1.000 → 1.000 | 36,584 → 36,584 | 2384 → 1750 |
| cpp | 1.000 → 1.000 | 1.000 → 1.000 | 7,594 → 7,594 | 2296 → 1697 |
| csharp | 1.000 → 1.000 | 1.000 → 1.000 | 4,821 → 4,821 | 706 → 660 |
| go | 0.976 → 0.976 | 1.000 → 1.000 | 38,616 → 38,616 | 3839 → 3767 |
| java | 1.000 → 1.000 | 1.000 → 1.000 | 16,114 → 16,074 | 1350 → 1338 |
| javascript | 0.500 → 0.500 | 1.000 → 1.000 | 2,710 → 2,710 | 843 → 1055 |
| javascript-cjs | 1.000 → 1.000 | 1.000 → 1.000 | 842 → 842 | 559 → 476 |
| javascript-lazy | 1.000 → 1.000 | 1.000 → 1.000 | 406 → 406 | 328 → 301 |
| python | 1.000 → 1.000 | 1.000 → 1.000 | 14,432 → 14,432 | 3810 → 2645 |
| rust | 1.000 → 1.000 | 1.000 → 1.000 | 10,719 → 10,719 | 1566 → 1563 |
| scala | 0.935 → 0.935 | 1.000 → 1.000 | 3,841 → 3,841 | 632 → 785 |
| typescript | 1.000 → 1.000 | 1.000 → 1.000 | 6,809 → 6,809 | 860 → 1059 |
| cuda | 1.000 → 1.000 | 1.000 → 1.000 | 1,040 → 1,040 | 404 → 672 |
| tsx | 1.000 → 1.000 | 1.000 → 1.000 | 23,724 → 23,724 | 1485 → 2440 |

These are selected caller-file text probes, not semantic precision/recall over every grammar feature. The mixed Assembly/C row probes C calls, not assembly call extraction. Its extra C++ caller is real but outside the C-only oracle. Go misses two build-tag-dependent test files; Scala misses two untyped receivers; JavaScript retains installed-package and runtime-computed-loader limits. The prior parser audit covers all fifteen shipped grammars.

## Validation and limits

- Full native graph crate: **976 passed**. The earlier engine/graph selection had 1,167 passes and one outdated Java assertion; after inspecting the source, that assertion was corrected and its focused retest passed. One existing engine corpus test remains ignored.
- Package suite: **449 passed, 16 socket-permission failures**. Five focused context/partition tests passed after the final planner adjustment; the fallback coverage test was added after the full run. Baseline failure comparison found zero introduced failures and the same sixteen pre-existing failures. Three refresh tests were renamed for shared-snapshot semantics and passed under their new names.
- Package build, TypeScript, formatting, lint and graph skill lint passed. After the final documentation cleanup, repository documentation verification and package lint passed again, including **22 executable examples through 25 pages**. Staged-native config, schema discovery and a real unresolved-binding query also passed.
- Repository-wide host build passed and staged the native binary and consumers. Full gates are **not green**: unrelated browser-tool lint violations, native LSP lint ratchet failure, forbidden mock-server sockets, and stalled/interrupted config/skill script tests remain. The gate orchestration was stopped; no complete contract, skill or repository gate success is claimed.
- Freshness/security validity remains checked before native cache reuse. Facts schema is **44**, analysis version **53**; the disk format did not change.
- Reference cleanup: **6,158 commit-eligible files** scanned; zero targeted product-name matches in paths or contents. Rust artifact pruning was blocked by denied process enumeration (`ps`); available disk space was 476 GiB.
- No current external-reference rerun is claimed by this retest. The earlier reference comparison remains historical evidence; these new results establish changes within this implementation.

Machine-readable samples, identities and equality counts: [completeness-memory-results.json](completeness-memory-results.json). Raw commands, process receipts, manifests, controlled fixtures and complete response receipts remain under the ignored `.octocode/tmp/graph-completeness-memory/` directory.
