# Build and grammar audit

Updated: 2026-11-29. This audit separates executable preparation, fresh graph extraction, saved-graph construction and snapshot reuse. A syntax grammar does not establish complete semantic binding.

## Measured improvement

The accepted change runs five independent schema reads concurrently after executable freezing. On the same optimized native pin and immutable 126-file TypeScript corpus:

| Measurement | Before | After | Observation |
| --- | --- | --- | --- |
| Prepared startup, median of three | 228.6 ms | 103.9 ms | 54.5% lower |
| Fresh saved build, mean of two | 1.722 s | 1.546 s | 10.2% lower |
| Files parsed per build | 126 | 126 | Zero reused or resumed files in all four manifests |
| Saved evidence | Complete baseline | Exactly equal | Only timing fields excluded from comparison |

The executable image was prepared before these measurements. Runs alternated between implementations, used separate native graph stores and retained the same source path. These are small local observations, not a general performance guarantee. No live native server was observed; aggregate concurrent-process memory was not measured. Individual operation limits and all validation remain intact.

Optimized native SHA-256: `e1557dee46674c06ef06abb2aed3dc38c27a9a5f5a98f1dbf4e8d68e75a77b93`. Startup-only package build inventory SHA-256: `2756399951b9ada9da656149404bb243e17d29072980c97a69665fe85a8b2c58`.

The later narrowed stitching fixes use package inventory SHA-256 `6d065336c95b384b5cb8d73d4ecf4f6ba022af69465fee81bf2cfb0745866c16`; their corpus rerun is reported separately below.

## Why the original first build was expensive

The original measured engine was a development binary with unoptimized workspace Rust code, approximately 266 MB. An instrumented 8.150-second saved-graph build spent 2.764 seconds on the first schema invocation of its newly copied executable, plus 0.633 seconds hashing, copying and verifying that image. The operating-system cause of the first invocation delay was not established.

The saved graph also performs native extraction, paged evidence export, stitching, verification, metrics and wiki generation. Comparing its total time with extraction alone does not isolate parser speed.

The initial benchmark temporary path exceeded the macOS Unix-socket path limit. Native calls fell back to separate processes. Subsequent short-path probes also need an actual successful socket connection before claiming warm-server operation.

`OCTOCODE_HOME` and `XDG_CACHE_HOME` do not isolate native graph snapshots: their default location is the workspace's `.octocode/graph`. Fresh-extraction measurements must use an empty, explicit `OCTOCODE_GRAPH_HOME` outside the source scope and inspect the build's reuse evidence. A fresh settings directory alone is insufficient.

Code inspection explains the remaining saved-build overhead: `section.ts` exports declarations, diagnostics, cycles, issues, symbols and import/call/use witnesses after native extraction, then compresses raw pages and builds the saved representation. `lib.ts` starts a native CLI call for each continued request. Native graph queries open authenticated selective snapshot tables again; each independent operation/file-group walk checks freshness, while continuation pages skip that freshness check. Verification, metrics and output publication add further work. A safe next optimization is reusing an authenticated loaded snapshot across export operations, with unchanged page/evidence semantics; merely increasing batch sizes was already rejected by measurement.

These observations diagnose the original experiment. They are not production latency or memory claims. Optimized profiling builds are required for performance comparisons; profiling retains debug information and disables release LTO, so it is not the distributed release image.

## Changes and rejected experiment

- Five independent schema reads can run concurrently after source discovery and executable freezing. Each operation still supplies its own declared target limit; no limits are guessed or copied into the package.
- C# parser recovery in a sibling statement no longer taints a clean occurrence in an intact owning body container. Exact parser identity confines the change to C#. Malformed occurrences, missing delimiters and shared expression errors retain recovery. Rust's existing conservative recovery policy remains unchanged.
- Fact schema version 43 invalidates the old extraction cache and graph manifests for the C# change.
- The language battery now uses the production continuation decoder, including shared fields, row fragments and hoisted sources. It rejects dirty tracked inputs before graph calls. Workflow smoke receipts explicitly retain unread continuation scope.
- Filling native batches to capacity was rejected. It reduced parallelism, slowed both tested corpora and changed representative saved evidence. Fewer subprocesses did not imply a faster or equivalent result. Production grouping was restored; an out-of-order completion test remains.

## Every shipped parser

The portable build links 15 parser grammars. Thirteen participate in graph/search; CSS and SCSS are compact-read parsers only. The graph registry declares 30 extensions, 12 call-capable entries and 11 heritage-capable entries.

| Grammar | Extensions | Graph/search capability | Real-repository probe |
| --- | --- | --- | --- |
| TypeScript | ts, mts, cts | Declarations, calls, imports, exports, heritage | typescript |
| TSX | tsx | Declarations, calls, imports, exports, heritage | tsx |
| JavaScript | js, jsx, mjs, cjs | Declarations, calls, imports, exports, heritage | javascript, CommonJS, lazy loading |
| Python | py, pyi | Declarations, calls, imports, exports, heritage | python |
| Go | go | Declarations, calls, imports, exports, heritage | go |
| Rust | rs | Declarations, calls, imports, exports, heritage | rust |
| Java | java | Declarations, calls, imports, exports, heritage | java |
| C | c, h | Declarations, calls, imports, exports | c, mixed Assembly/C |
| Assembly | asm, assembly, s | Declarations only | Assembly files scanned; the mixed probe targets C |
| Scala | scala, sc, sbt | Declarations, calls, imports, exports, heritage | scala |
| C++ | cpp, hpp, cc, cxx, hh, hxx | Declarations, calls, imports, exports, heritage | cpp |
| CUDA | cu, cuh | Declarations, calls, imports, exports, heritage | cuda; includes actual .cu source |
| C# | cs | Declarations, calls, imports, exports, heritage | csharp |
| CSS | css | Compact source reads only | Controlled compact/read and unsupported-graph checks |
| SCSS | scss | Compact source reads only | Controlled compact/read and unsupported-graph checks |

All 15 controlled checks passed on both the baseline and final optimized engine: thirteen graph grammars extracted their target declarations, all twelve call-capable grammars returned the expected call site, Assembly returned no call edge, and CSS/SCSS preserved source while removing comments in compact reads and disclosed unsupported graph extraction. These small controls do not establish full-language completeness or installed language-server coverage.

## Native real-repository results

These results query the native snapshots directly, not the stitched saved graph. All fifteen corpus probes completed; 5,882 files were freshly parsed with zero reused/resumed files. Declaration and caller continuations were fully consumed, and subsequent unchanged builds reused their snapshots in every case. The table measures agreement with a lexical caller-file oracle, not semantic binding precision or recall.

| Case | Caller files reached / oracle files | Qualification |
| --- | --- | --- |
| Assembly/C | 8/8 | One additional genuine C++ caller is outside the C-only oracle |
| C | 23/23 | Selected helper probe |
| C++ | 2/2 | Selected helper probe |
| C# | 52/52 | Improved from 51/52; both missed indexer call sites now resolve |
| Go | 81/83 | Build-tag ambiguity remains explicit |
| Java | 274/274 | Method-family candidates; this does not establish exact-overload binding |
| JavaScript | 2/4 | Oracle mixes installed dependency and configurable local-module targets |
| CommonJS | 4/4 | Selected helper probe |
| Lazy JavaScript loading | 2/2 | Selected helper probe |
| Python | 21/21 | Selected helper probe |
| Rust | 13/13 | Selected helper probe |
| Scala | 29/31 | Receiver/factory-return inference limitation |
| TypeScript | 10/10 | Selected helper probe |
| CUDA | 21/21 | Mixed native source scope includes .cu files |
| TSX | 52/52 | Selected helper probe |

The C# getter/setter calls at `JArray.cs:249` and `JArray.cs:266` changed from recovered to parsed assessments and each has a distinct high-confidence witness to `ArgumentNotNull`. C# linked-site count increased by 164 while extracted-site count stayed at 11,036; the two reported sites were independently checked, not every additional binding. The other fourteen rows retain identical extracted-site and linked-site counts.

## Saved-graph fidelity and improvement order

The separate saved-graph comparison exposed additional losses at chunk boundaries. Before the stitching fixes, the TSX saved graph reached 20 of 52 oracle caller files while the whole native snapshot reached 52; Go reached 76 of 83 versus the native 81. These are lexical caller-file comparisons, not semantic accuracy rates. All planned chunks had completed: `coverage.isPartial: false` does not establish complete binding.

Two concrete implementation defects were isolated: native file-level unresolved rows can omit redundant `path`, and typed multi-hop receivers were rejected by a one-dot regular expression. Both lose usable evidence before binding. Native receiver types also permit constrained medium-confidence member candidates through imported workspace packages, subject to local-type shadowing and ambiguity refusal. This does not prove exact import alias ownership.

A broader proposed repair was rejected: `other` is not proof that a particular imported package owns an unresolved name. Matching it to any imported package's same-name function can add a false edge. Go namespace repair likewise requires native import-alias and lexical-shadow provenance that the saved export does not currently carry. Do not add a basename heuristic to increase apparent recall.

The final narrowed patch improves the selected TSX saved caller-file result from 20/52 to 26/52; Go remains 76/83. An independent comparison of every newly retained located call site finds all 874 TSX additions and all seven Go additions in the whole native-derived saved graph, with zero previously retained sites removed. This establishes agreement with the broader native graph, not compiler-established semantic precision. Go stitching took 147 ms before and 164 ms after, while graph/build/export rose from 12.198 s to 16.203 s in the later observation. The full-command slowdown therefore cannot be attributed to the 17 ms stitching change. These single observations do not establish its underlying cause.

### Whole-scope quality versus cost

Separate fresh stores on the accepted package restore native caller-file parity, at higher cost:

| Scope | Chunked caller files | Whole-scope caller files | Chunked fresh / reuse | Whole fresh / reuse |
| --- | --- | --- | --- | --- |
| Go | 76 | 81 | 18.030 / 2.213 s | 23.721 / 4.228 s |
| TSX | 26 | 52 | 7.393 / 2.011 s | 13.453 / 3.459 s |

Whole-mode event timings place 15.147 s of the Go run and 7.661 s of the TSX run in `graphBuild`; export/fold/write intervals were 4.704 s and 3.389 s. Whole mode made fewer total tool calls (21 and 20) than chunked mode (105 and 72). Its observed slowdown therefore is not explained by more subprocesses. Native `graphBuild` runs in process in both invocation paths because it mutates workspace state; server-start fallback cannot explain this build-time gap. The cause of its higher native build time relative to the earlier raw measurements remains unisolated. Raw and whole native snapshot hashes, parsed-file counts, nodes and edges are identical. Internal native build time also rose (Go 1.511 to 6.188 s; TSX 0.546 to 3.192 s), so this comparison does not establish that whole scope intrinsically needs the observed extra build time.

The native lexical oracles contain 83 Go and 52 TSX caller files. The remaining two native Go cases involve build-tag ambiguity. Whole mode is an existing fidelity option, not an accepted speed optimization. Both modes keep all their persisted answer pages; neither count measures semantic precision. These are single observations, and retaining more cross-package context changes the amount of work.

Priority improvements are:

1. Preserve native whole-scope binding while reducing its export cost; `--whole` restores the selected native caller coverage but is slower in both measured scopes. Do not assume chunked and whole modes contain equivalent evidence.
2. Export native import ownership and scope provenance before extending cross-chunk resolution, especially Go module aliases and typed receiver ownership.
3. Reduce repeated paged export: the measured Go chunked build made 93 native query calls and exported 37.88 MB. Reuse a shared snapshot where possible; retain every evidence page.
4. Add argument-aware overload candidate filtering or shared candidate-family delivery. Java's repeated overload answers are both a quality boundary and an interaction cost.
5. Measure aggregate process-tree peak memory in a supported environment. Current child high-water measurements show a cost, but cannot quantify concurrent total memory.

## Quality boundaries found in real source

- **C#:** two valid `ArgumentNotNull` calls in an indexer's getter/setter were suppressed as recovered syntax. The fix addresses this demonstrated parser-recovery boundary.
- **Go:** multiple definitions coexist behind mutually exclusive build tags. Without a selected build configuration, the engine reports ambiguity instead of selecting a declaration arbitrarily.
- **JavaScript:** the text oracle includes installed dependency calls and a configurable module-loading path. These cannot all be treated as proven calls to the checkout's declaration. The default configurable path also exposes a receiver-resolution limitation.
- **Java:** all 24 `checkNotNull` overload declarations receive the same 1,037 grouped caller rows at medium confidence. This is the native linker's deliberate declaring-type/name candidate policy, preserved by the saved graph, rather than argument-type overload resolution. The 274/274 file agreement must not be reported as exact-overload accuracy. Repeating complete answers for each overload also exposes a substantial interaction cost.
- **Scala:** the missed cases require receiver type or factory-return inference. Their raw caller-file agreement is not a semantic-recall percentage.
- **Mixed Assembly/C:** the C-only oracle omitted a genuine C++ caller. That extra graph row is not an established false positive; the probe does not measure Assembly call extraction.

The real-repository battery completely walks declaration and caller evidence. Impact, issues, cycles and unresolved workflow checks are explicitly first-response smoke tests; their remaining executable continuations are recorded, not claimed as validated.

## Current paired task measurements

All arms use identical pinned source directories, an optimized native engine, LSP disabled and isolated graph stores. The accepted saved implementation was rerun on all fifteen scopes; unchanged raw-native and reference-analyzer receipts are retained from the earlier campaign, not remeasured. Each table cell is one observation. Arm order, operating-system cache and other run conditions are not randomized. Recognized files, output schemas and work performed differ between products. These results do not establish universal speed or quality superiority.

| Scope | Final saved fresh / reuse, s | Earlier reference fresh / reuse, s |
| --- | --- | --- |
| asm+c | 2.631 / 0.862 | 3.541 / 0.892 |
| c | 3.992 / 0.861 | 5.486 / 1.191 |
| cpp | 4.479 / 1.190 | 6.022 / 3.765 |
| csharp | 2.697 / 0.940 | 2.600 / 0.753 |
| go | 18.030 / 2.213 | 15.196 / 19.957 |
| java | 8.027 / 1.660 | 9.069 / 1.370 |
| javascript | 1.900 / 0.563 | 31.214 / 0.443 |
| javascript-cjs | 1.474 / 0.698 | 1.982 / 0.604 |
| javascript-lazy | 0.883 / 0.544 | 3.491 / 0.534 |
| python | 7.993 / 4.374 | 15.737 / 3.200 |
| rust | 8.179 / 1.869 | 90.410 / 1.102 |
| scala | 2.420 / 0.961 | 2.411 / 0.731 |
| typescript | 5.443 / 1.071 | 5.599 / 3.400 |
| cuda | 1.454 / 0.692 | 1.637 / 0.419 |
| tsx | 7.393 / 2.011 | 10.418 / 5.650 |

Final saved fresh time is lower in 12 of these 15 observations. C#, Go and Scala are higher; the earlier saved implementation was lower in all fifteen. The later slowdown is not established as a source-code regression: native internal build times also vary substantially with identical produced snapshots. The controlled schema-only A/B above is the isolated implementation performance result.

A separate compiler-established TypeScript task contains 138 known plain-function call sites over eight selected targets in a 126-source-file graph scope. The final saved result retains all 138 with zero false positives; the earlier reference result retains 87 with zero false positives. This is exact evidence for those targets, not language-wide binding accuracy.

| Same selected task | Final saved | Earlier reference |
| --- | --- | --- |
| Correct call sites / expected | 138/138 | 87/138 |
| False positives | 0 | 0 |
| Fresh build | 2.736 s | 3.804 s |
| Unchanged build | 1.005 s | 1.770 s |
| Median complete CLI query, 24 samples | 170.44 ms | 254.51 ms |
| Median raw answer bytes | 3,927.5 | 1,263 |
| Fresh child high-water RSS | 179.77 MiB | 72.17 MiB |

Answer formats, context and recall differ, so smaller raw output does not by itself establish better context efficiency. RSS is the operating system's child high-water mark, not aggregate concurrent-process memory. The final saved freshness control detects both a new source file and a preserved-timestamp edit; the earlier reference retains one stale call after the latter mutation.

Eighteen local repositories were inventoried and archived. Fifteen stock scopes were built; the extra large Go and Python repositories were inventoried only, and the infrastructure-language repository has no native graph grammar. The full corpus inventory, named comparison, executed commands and source/artifact hashes are retained in ignored task receipts, outside the public tree.

## Validation

- Graph package: build, lint and typecheck passed. Full suite: 462 tests, 446 passed; 16 local-listener failures caused by denied socket binding, including downstream assertions.
- Native graph-facts suite: 160 passed, zero failed, one pre-existing ignored corpus test. New C# regressions failed before the fix. Existing Rust recovery tests remain unchanged and pass.
- Native lint: clippy passed and its ratchet baseline is up to date.
- Skill lint passed. The broader repository skill-script suite did not finish and was stopped; no complete `skills:check` success is claimed.
- Battery reader: six regression tests passed, covering source normalization, complete fragmented evidence, incomplete/loop refusal, dirty-tree refusal and unread workflow scope.
- Documentation examples: 22 marked examples executed across 25 CLI pages.
- Final saved-answer validation: full exported-API page walks pass for six default scopes, including changed Go/TSX, and both whole-mode scopes. For the remaining nine unchanged scopes, complete persisted call records and canonical query rows/nodes/edges/warnings/partial-reason projections match the frozen earlier artifact exactly; its complete CLI paging receipts are explicitly reused. Bounded incomplete small-page attempts are retained as incomplete and are not counted as successes. The eight-target final timing task uses actual CLI processes.

The public operation ratings remain engineering judgments, not measured accuracy percentages. The paired timing and grammar receipts identify their exact executable, package and source revisions; unsupported or unmeasured capabilities must not be scored as zero.
