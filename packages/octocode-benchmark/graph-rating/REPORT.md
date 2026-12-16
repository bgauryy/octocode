# Octocode Graph quality assessment

**Overall: 8/10. Graph skill: 9/10.** These are engineering review judgments, not accuracy percentages. Updated after the continuation, ranking, documentation, grammar and stitching review. The overall judgment was reduced from 8.5 after real-source testing exposed cross-package losses and overload candidate expansion.

The [December 2026 delivery and startup measurements](DELIVERY_AND_STARTUP.md) cover small-budget diffs, generated CLI commands and matched Graphify runs.

Earlier retest: [shared binding context and export memory](../local/graph-completeness/REPORT.md). Default caller coverage now reaches Go 81 and TSX 52, matching whole-scope evidence. Paired fresh builds are faster; native export batches use less memory, while full Go/TSX build memory remains higher. The assessment remains 8/10 overall and 9/10 for the skill. The comparison and timing paragraphs below describe the preceding campaign.

Scope: six standalone saved MCP tools, twelve channel tools, eighteen saved CLI commands, twenty-three saved query operations and the prior native graph-operation audit. Unrelated monorepo tools are outside this score.

The [build and grammar audit](BUILD_GRAMMAR_AUDIT.md) adds the optimized startup comparison, all fifteen shipped-parser checks, fifteen real-repository probes and the C# recovery fix. Prepared startup fell from 229 ms to 104 ms; the small fresh-build sample improved from 1.722 s to 1.546 s with identical saved evidence. These are scoped measurements, not a claim of overall leadership.

The final paired campaign covers fifteen pinned source scopes. The accepted saved build has lower fresh wall time than the retained reference measurement in 12/15 observations, with fixed-order and run-variation limitations. On eight compiler-established TypeScript targets it finds 138/138 correct call sites with zero false positives, versus 87/138 and zero false positives in the reference artifact. Recorded child peak memory is higher. Default chunked TSX caller-file agreement improves 20/52 to 26/52; existing whole mode reaches 52/52, at a higher observed build cost. These results support a strong scoped tool, not a universal leadership claim. See the audit for all numbers and limits.

## Changes and measured evidence

| Area | Before | After |
| --- | --- | --- |
| Saved query/diff continuation | Operation recomputed per page | Retained computation across processes; graph/query/budget/sidecar validation |
| 1,000-file query walk, 512-token pages | 1,498 ms | 337 ms; all 1,000 rows and nodes preserved across 180 pages |
| 1,000-file query walk, default budget | 138 ms | 74 ms; all evidence preserved across 13 pages |
| Hub byte-size reads, 128-file chain | 8,128 | 128 |
| Large check/link/wiki answers | Unpaged lists or markdown | Whole evidence pages, executable continuation, retained failure state |
| Baseline-write continuation | No paged result | Write once, replay the retained result without repeating the mutation |
| Documentation examples | Manual review | 22 marked examples execute through 25 CLI pages in automatic checks |

Pagination timings are single observations on the same synthetic warm-process workload, without provider/network/disk acquisition. They illustrate this implementation change, not production latency. Raw receipts: [before](paging-profile.json), [after](paging-profile-after.json).

| 3,000-node topology | hubs before → after ms | critical functions before → after ms |
| --- | --- | --- |
| Chain | 197.08 → 14.99 | 85.36 → 22.42 |
| Cycle | 405.15 → 5.02 | 124.13 → 10.52 |
| Overlapping DAG | 173.74 → 37.95 | 60.23 → 20.25 |

Ranking observations are medians of three timed runs against the preceding implementation, with exact complete-result equality. The reachability implementation uses linear memory and no sampling or evidence caps.

## Every MCP tool

D = description; I = implementation; E = execution/interaction efficiency; Q = evidence and validation quality. Scores are out of ten. The first six tools are available in standalone MCP; all twelve are available in channel mode.

| Tool | D | I | E | Q | Remaining limitation / evidence |
| --- | --- | --- | --- | --- | --- |
| build_graph | 9 | 8 | 8 | 7 | Content-keyed chunk/LSP reuse and faster schema startup. Complete chunk coverage does not establish cross-package call completeness; compare whole-scope extraction for caller audits. |
| query_graph | 9 | 9 | 8 | 9 | Retains complete computations across continuation processes and in memory. Current graph identity is checked; each new process still decodes and validates its complete compressed receipt. |
| refresh_graph | 8 | 9 | 8 | 9 | Authoritative inventory/snapshot checks reuse unchanged chunks; inventory and native checks still scan the scope. |
| diff_graph | 9 | 9 | 8 | 9 | Retained structural diff, whole witnesses, content identities and uncertainty fields. Body-only changes require source/native evidence; native cross-root drift remains unavailable. |
| check_graph | 9 | 9 | 8 | 9 | Retained whole violations and SARIF witnesses, stable full-result failure status and once-only baseline writes. Cold reachable rules may still traverse repeatedly. |
| link_graph | 9 | 8 | 8 | 9 | Lists page whole proposals and quoted anchors; mutations verify evidence and reviewers. Quote validation still reads source files in full; nested proposal schema remains broad. |
| open_graph | 8 | 8 | 8 | 7 | Reuses viewer by root/options and supports saved replay. Viewer integration not fully revalidated: socket-dependent tests blocked in this environment. |
| reply | 9 | 8 | 8 | 7 | Explicit chat routing and node ambiguity checks. Socket-dependent end-to-end behavior remains environment-blocked. |
| wiki_read | 9 | 9 | 8 | 9 | Saved-result and viewer reads retain exact markdown across pages. Whole lines remain indivisible, including oversized lines. |
| wiki_note | 9 | 8 | 7 | 8 | Clear replacement semantics and source-member content baseline. Writes page/map/index/log synchronously; no multi-writer transaction claim. |
| wiki_promote | 9 | 8 | 7 | 8 | Appends source/date and preserves stale-note baseline. Resolves latest chat answer; several synchronous file writes. |
| wiki_lint | 9 | 9 | 8 | 9 | Retained issue pages preserve full issue count and failure state. Checks structure, freshness and citations; does not infer prose contradictions. |

## Every saved CLI command

| Command | Purpose | D | I | E | Q |
| --- | --- | --- | --- | --- | --- |
| build | build_graph | 9 | 8 | 8 | 7 |
| query | query_graph | 9 | 9 | 8 | 9 |
| refresh | refresh_graph | 8 | 9 | 8 | 9 |
| diff | diff_graph | 9 | 9 | 8 | 9 |
| serve | open_graph + viewer runtime | 8 | 8 | 7 | 7 |
| mcp | six saved tools transport | 9 | 8 | 8 | 8 |
| channel | six saved + six viewer/wiki tools transport | 8 | 8 | 7 | 7 |
| reply | reply + query_graph + wiki endpoints | 8 | 8 | 8 | 7 |
| wiki | wiki_read/note/promote/lint plus wiki build | 9 | 9 | 8 | 9 |
| link | link_graph | 9 | 8 | 8 | 9 |
| render | unique brief renderer | 8 | 8 | 8 | 8 |
| preflight | unique diagnostic | 7 | 7 | 6 | 7 |
| html | unique offline export | 9 | 8 | 7 | 8 |
| enrich | unique provider-evidence importer | 8 | 9 | 7 | 9 |
| locate | unique source-map locator | 9 | 8 | 8 | 8 |
| cache | unique cache stats/prune | 9 | 8 | 7 | 8 |
| events | unique build event summarizer | 9 | 8 | 7 | 8 |
| check | check_graph | 9 | 9 | 8 | 9 |

## Every saved query operation

| Operation | D | I | E | Q | Rationale |
| --- | --- | --- | --- | --- | --- |
| search | 8 | 9 | 8 | 9 | Hybrid name/BM25F ranking scans/ranks candidate populations; cached search index; every selected match reachable. Explicit --provider adds top20 judgments and persistent replay. |
| about | 9 | 9 | 7 | 9 | One file/symbol context, indexed neighbors; scans symbols and file ranks for enrichment. |
| context | 9 | 8 | 6 | 8 | Personalized PageRank until convergence then full ranked tail; the token budget limits delivery, not first-request iteration or materialization. Continuations reuse the computed ranking. |
| critical | 8 | 9 | 8 | 9 | Function reach counts reuse SCC condensation instead of a separate reverse BFS per function. Points and path semantics remain unchanged; exact ranking parity is tested. |
| region | 9 | 8 | 6 | 8 | Forward/reverse reach and iterative immediate dominators; reports modeled mandatory passage, not observed execution. |
| files | 9 | 9 | 8 | 9 | Direct selected file records after shared index construction; inexpensive small answers avoid paging hashes. |
| impact | 9 | 9 | 8 | 9 | CSR breadth-first graph traversal, complete result materialization and sorting on a fresh request. Retained result replay avoids repeating the operation on continuations. |
| deps | 9 | 9 | 8 | 9 | CSR breadth-first graph traversal, complete result materialization and sorting on a fresh request. Retained result replay avoids repeating the operation on continuations. |
| dependents | 9 | 9 | 8 | 9 | CSR breadth-first graph traversal, complete result materialization and sorting on a fresh request. Retained result replay avoids repeating the operation on continuations. |
| path | 9 | 9 | 6 | 9 | Default inverse-weight Dijkstra; --hops BFS. --all means one route per distinct first hop, executing a solver per first hop, not all simple paths. Summary states this. |
| cycle | 9 | 9 | 7 | 9 | Saved or computed SCC membership with complete member/ring evidence; SCC cached per graph mode. |
| order | 9 | 9 | 6 | 9 | Prerequisite ordering over SCC condensation, all crossing-edge witnesses retained. |
| trace | 9 | 9 | 6 | 9 | Relation-pattern traversal tracks visited automaton/node states; includes every selected witness step and explicit depth scope. |
| community | 9 | 9 | 7 | 8 | Saved community membership ranked by PageRank, scans incident edges for intercommunity links; depends on saved partition. |
| callers | 9 | 9 | 7 | 8 | Complete evidence paging, but chunk boundaries can lose calls and medium-confidence overload families are candidates, not exact bindings. |
| callees | 9 | 9 | 7 | 8 | Complete evidence paging, but chunk boundaries can lose calls and medium-confidence overload families are candidates, not exact bindings. |
| top | 9 | 8 | 6 | 8 | Saved metrics sort all eligible files; --runtime/--eager recompute metric. Exact Brandes betweenness traverses from every vertex. |
| links | 9 | 9 | 7 | 9 | Filters saved documentation/config links and unresolved/stale evidence; no live source acquisition. |
| reach | 9 | 9 | 6 | 9 | Runtime import closure plus packages, bytes and chain witnesses; paths for many reached nodes add output-sized work. |
| why | 9 | 9 | 6 | 9 | One explanatory route per distinct first hop, invoking graph solver repeatedly; correctly states route scope. |
| hubs | 9 | 9 | 8 | 9 | Exact weighted reachability via SCC condensation and bounded-memory reachability blocks; no per-candidate closure BFS or quadratic closure matrix. Complete ranking parity verified on chains, cycles and overlapping DAGs. |
| bundle | 9 | 9 | 7 | 9 | Reads saved bundler evidence; output listing and byte sorting, --diff combines measured shipments with modeled reach. |
| hot | 9 | 9 | 7 | 9 | Ranks saved profile evidence; does not start profiler or execute target program; profile coverage limits apply. |

## Native operation audit

These source-review scores retain the earlier native audit. The graph path additionally passed the optimized-build grammar and corpus checks linked above. Other native tool families were not comprehensively rebenchmarked in this round.

| Operation | D | I | E | Q | Rationale |
| --- | --- | --- | --- | --- | --- |
| graphBuild | 9 | 9 | 8 | 9 | Unchanged snapshot reuse, verified extraction checkpoints, shared bounded parse pool, resumable builds and released projection intermediates. Final graph tables still scale with topology. Default static build does not call a model. Optional Rust SCIP indexing runs only when user rust-analyzer build-script/proc-macro settings opt in; it may execute repository build infrastructure. |
| stats | 9 | 8 | 7 | 9 | Answer is mostly captured manifest facts; shared loader still loads topology and initial request checks freshness. Summary/details keep compact default. |
| find | 9 | 9 | 7 | 9 | Selective point tables; scans/ranks node population, sorts all hits; window projects only requested rows. |
| candidates | 9 | 9 | 8 | 9 | Selective point lookup and complete ambiguity candidates with bounded projection. |
| node | 9 | 9 | 8 | 9 | Point/contained declaration evidence; node uses selective point table, symbols uses topology and ordered descendants. |
| symbols | 9 | 9 | 8 | 9 | Point/contained declaration evidence; node uses selective point table, symbols uses topology and ordered descendants. |
| deps | 9 | 9 | 7 | 9 | BFS over selected adjacency; every traversal counts reached population but materializes only window. Grouped views count all edges first. Default directions/depths match contract. |
| dependents | 9 | 9 | 7 | 9 | BFS over selected adjacency; every traversal counts reached population but materializes only window. Grouped views count all edges first. Default directions/depths match contract. |
| callers | 9 | 9 | 7 | 9 | BFS over selected adjacency; every traversal counts reached population but materializes only window. Grouped views count all edges first. Default directions/depths match contract. |
| callees | 9 | 9 | 7 | 9 | BFS over selected adjacency; every traversal counts reached population but materializes only window. Grouped views count all edges first. Default directions/depths match contract. |
| walk | 9 | 9 | 7 | 9 | BFS over selected adjacency; every traversal counts reached population but materializes only window. Grouped views count all edges first. Default directions/depths match contract. |
| path | 9 | 9 | 8 | 9 | Fewest-hop BFS with candidate/execution-not-observed qualification; calls between symbols otherwise imports by default. |
| cycles | 9 | 9 | 7 | 9 | Iterative Tarjan over production filtered graph, sorts component groups and pages memberships; redoes topology analysis per query. |
| hubs | 9 | 9 | 7 | 9 | Distinct-neighbor degree or PageRank over selected production edges; whole population ranking before window. |
| cochange | 8 | 8 | 6 | 8 | One local git log for target history, buffers uncapped output and counts cochanged files; shallow history disclosed. Retained rows reduce continuation recomputation. Not causal dependency evidence. |
| diagnostics | 9 | 8 | 7 | 9 | Filters and constructs all matching diagnostic rows before shared response paging. |
| witnesses | 9 | 9 | 8 | 9 | Selective evidence tables; scans matching sites, memoizes reason/name filters, projects only page window; preserves source provenance. |
| unresolved | 9 | 9 | 8 | 9 | Selective evidence tables; scans matching sites, memoizes reason/name filters, projects only page window; preserves source provenance. |
| stale | 9 | 9 | 8 | 9 | Inventory/source/config verification with settled stamp fast path and streaming digest fallback; filesystem-sized work is required for correctness. |
| issues | 9 | 8 | 6 | 8 | Multi-detector whole-population hypotheses plus optional baseline; complete_rows caches subsequent windows, cold/evicted queries recompute. |
| impact | 9 | 8 | 7 | 8 | Graph blast radius, default3 hops; optional since reads local git changes including untracked; static reachability not runtime breakage. Full results retained for continuations. |
| drift | 9 | 8 | 7 | 8 | Two explicit same-scope snapshots, file digests/relations/cycles/load transitions; full results retained. Cross-root guard is deliberate public contract; relation rows lack full saved-layer witness diff. |

## Current discovery cost

Measured from live initialize/tools/list replies. Token estimates use JavaScript characters divided by four, not a tokenizer.

| Mode | Tools | Instructions characters | Tools/list characters | Combined estimated tokens |
| --- | --- | --- | --- | --- |
| mcp | 6 | 404 | 9364 | 2442 |
| channel | 12 | 941 | 15243 | 4046 |

Exact declarations: [tools.json](tools.json). Scores and source references: [ratings.json](ratings.json), [operation-scores.json](operation-scores.json).

## Validation and remaining work

- **Package build, lint and typecheck:** Passed on the final sources. The repository-wide build also passed.
- **Full package suite:** 462 tests: 446 passed; 16 listener-related failures in this environment (local TCP listen EPERM, including downstream assertions). New schema-discovery, concurrency and nine stitching tests passed.
- **Final comparison validation:** Changed Go/TSX answers pass complete API page walks in both modes; unchanged scopes use complete direct walks or exact persisted-evidence and complete-answer equality with earlier fully paged CLI receipts. Transport and artifact identities are recorded; incomplete experimental walks are excluded from success counts.
- **Native grammar validation:** 160 graph-facts tests passed, one existing corpus test remained ignored, and native lint passed. On the final optimized pin, all fifteen controlled grammar checks and fifteen corpus probes completed; C# caller-file coverage improved from 51/52 to 52/52. Caller evidence is fully paged; auxiliary workflow checks disclose their unread continuations.
- **Focused replay and public interfaces:** 17/17 passed from the package working directory, including cross-process query/diff replay, relative-path MCP-to-CLI continuation, retained wiki text and once-only baseline writes in JSON/SARIF.
- **Ranking correctness:** 72 focused checks passed, including randomized exact reachability, cycles, overlapping DAGs and linear adjacency-work invariants.
- **Executable documentation:** 22 marked Markdown examples executed through 25 CLI pages; the three validator regression tests passed. Integrated into package lint and test checks.
- **Provider and security cleanup:** 15 provider/rules checks and 39 native security-detector checks passed; generic provider formats are sarif and path-flows.
- **Repository reference cleanup:** 6,129 current commit-eligible files inspected: zero targeted-name matches in paths or contents. Prior named comparison materials are retained only in ignored scratch space.
- **Repository gates:** Not green. Repository build and documentation checks passed; the static gate found an unrelated formatting issue in native tool-clasify/src/clasify/units.rs. Broad Rust tests encountered mock-server port PermissionDenied failures. The blocked parent gate run was stopped, so no full-gate success is claimed.
- **Skills:** Graph skill lint passed; the broader repository skill-script run did not finish and was stopped. No complete `skills:check` success is claimed.
- **Remaining environment limit:** Local listener integration needs an environment that permits local sockets. Rust artifact pruning was also blocked because process enumeration is denied.

Remaining efficiency costs: graph content verification, complete compressed-receipt decoding in new processes, cold personalized PageRank/Brandes work, repeated cold rule traversals, and whole event-log/provider artifact reads. Viewer socket integration remains dependent on an environment that permits local listeners. Documentation validation covers marked fixture-compatible examples; native/provider/live workflows require their integration checks.
