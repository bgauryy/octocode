# Saved graph benchmarks

The [before and after study](../../octocode-benchmark/results/graphify/rfc/README.md) covers the Python, cache, grammar and discovery changes. The original run below remains available for comparison.

## Source-derived calls across six projects

28 December 2026 · Octocode Graph 0.1.0 · Graphify 0.9.137

The benchmark resolves unqualified calls from source with the TypeScript compiler, Go type checker and Python syntax and symbol tables. A hit requires the right direction and both definitions at the correct file, name and line. Each pair counts once. The line measure additionally requires the call site.

| Reference set | Octocode | Graphify |
|---|---:|---:|
| Excalidraw math · TypeScript | 92/92 | 92/92 |
| Prometheus model · Go | 493/493 | 482/493 |
| Django utils, FastAPI, Requests and Flask · Python | 639/643 | 643/643 |
| All pairs | 1,224/1,228 | 1,217/1,228 |
| Cross-file pairs only | 536/537 | 531/537 |
| Exact call lines | 1,767/1,771 | 1,642/1,771 |

The difference depends on the language mix. Prometheus alone supplied 493 pairs. This measures recall for the selected call forms. It cannot establish overall precision or coding-agent accuracy. [Full results, raw samples and reproduction](../../octocode-benchmark/results/graphify/README.md).

We also replayed the six chains below. Octocode returned 54/54 expected answers and Graphify returned 46/54. Each of Graphify's two missing links affected four questions. Median fresh-process query times were 210 ms for Octocode and 172 ms for Graphify. Across nine inputs and four clean builds apiece, the median build took 6.78 s for Octocode and 2.53 s for Graphify. The shared machine's load varied substantially, with query medians more than doubling between rounds.

## Historical six-chain comparison

13 December 2026 · macOS 26.5.2 arm64 · Node 26.4.0 · Graphify on Python 3.12.13

The earlier run compared Octocode Graph with [Graphify 0.9.129](https://pypi.org/project/graphifyy/0.9.129/). We selected a three-call sequence per repository, built each graph, asked the saved graph about adjacent functions in both directions and checked the source lines. These results apply to those subtrees with language servers and model calls disabled.

[![Historical comparison of the six selected chains](graphify-comparison.svg)](graphify-comparison.svg)

## Generation

We compared two local Octocode Graph 0.1.0 builds and one shared Graphify control. Both Octocode native binaries reported `20.4.0+09c92cb5`. We verified the pinned executable hash in each fresh home and the Graphify version in each graph.

| Build | Native development binary SHA-256 |
|---|---|
| Before | `d2d9c825259684ccd0cbf0a0534be3415ec3b635d32a92b2bf4b539630ea3f4b` |
| After | `82e9be5d24ff1a6173a15add14214dad9d0bb1773049462f806f4d82240d3468` |

For each input and round we rotated the order of the three variants, for 54 builds in all. Each used a fresh copy with identical paths and bytes, an independent repository boundary and a new home. Timing includes process startup, analysis and normal outputs, including Octocode’s verified export and Graphify’s HTML. OS caches were shared. Other development and test jobs ran on this host. Read the spread across rounds before drawing speed conclusions.

| Input | Octocode before (s) | Octocode after (s) | Graphify (s) |
|---|---:|---:|---:|
| Excalidraw math | 5.72 / 5.07 / 4.48 | 8.63 / 7.55 / 6.30 | 2.37 / 1.90 / 1.31 |
| Django utils | 11.82 / 6.90 / 5.85 | 6.26 / 7.52 / 5.53 | 14.40 / 3.23 / 2.58 |
| Prometheus model | 16.79 / 7.83 / 25.17 | 13.32 / 6.86 / 9.80 | 9.73 / 4.26 / 9.18 |
| Tokio sync | 9.21 / 5.89 / 6.57 | 12.06 / 6.69 / 6.24 | 5.69 / 2.96 / 6.85 |
| Guava base | 12.77 / 6.69 / 6.70 | 7.90 / 13.67 / 8.78 | 4.25 / 2.36 / 4.39 |
| nlohmann/json headers | 9.03 / 9.92 / 16.32 | 10.94 / 7.84 / 9.30 | 7.39 / 3.78 / 8.63 |

Across all 18 clean builds per tool, the median was **7.87 s for Octocode** and **4.25 s for Graphify**. The historical chart uses the individual trials before rounding. Graphify had the lower median build time on all six inputs in this run. This comparison includes development binaries and cold workspace setup. It does not isolate parser speed.

**Storage cost.** Across all six inputs per round, Octocode saved 4,661 symbols, up from 3,135. Keeping unlinked callables and recovering edges increased combined `data.json` size from 2,825,716 to 3,239,735 bytes (+14.7%). This excludes the rest of each bundle.

## Saved graph queries

Each cell is the median elapsed time per fresh process. We finished all builds first, then rotated the execution order per question. Times include misses and errors. Both Octocode builds used `--tokens 16384` inside the query so every timed answer fit one page. Graphify used its ordinary CLI output. A preliminary pass stopped on the first paginated answer and is excluded. Graphify’s caller command includes its source cross-check. Octocode returns the whole modeled region and a shortest call chain.

| Request | Calls per variant | Octocode before | Octocode after | Graphify |
|---|---:|---:|---:|---:|
| Callees with reverse checks | 72 | 127.7 ms | 132.6 ms | 188.0 ms |
| Callers | 54 | 120.8 ms | 123.9 ms | 198.6 ms |
| Two-call endpoints | 36 | 136.0 ms | 139.9 ms | 189.2 ms |
| Three-call endpoints with reverse checks | 36 | 124.5 ms | 134.9 ms | 185.0 ms |
| All requests | 198 | 127.4 ms | 132.5 ms | 191.8 ms |
| Positive questions answered by both current tools | 138 | 127.7 ms | 134.2 ms | 195.4 ms |

The final row restricts all three variants to the same 46 positive questions that both the updated Octocode and Graphify answered correctly, each repeated three times.

We replayed 198 calls over a connected Octocode stdio MCP server using `@octocodeai/mcp-to-cli`. All six tools advertised output schemas. Success, summary, rows, partial coverage and pagination matched the updated CLI for all 198. Missing-symbol errors fell from 15 to zero. Median round-trip time was 8.00 ms after initialization, including cache reuse. We did not measure a persistent Graphify server.

## Source checks

Each row uses all tracked files of the listed extension under that directory, preserving repository-relative paths. Commit IDs match the Octocode clone inventory in `packages/octocode-benchmark/local/README.md`. Each pair of builds received the same path and content digest. Test files inside each selection were retained. The Excalidraw clone is named `tsx` but the files in its math module are TypeScript.

| Clone and commit | Directory | Files supplied → represented by both | Call sites in order |
|---|---|---:|---|
| Excalidraw [`f3d99c42`](https://github.com/excalidraw/excalidraw/tree/f3d99c42e905706c1899bd887cfec59f2e92f425/packages/math/src) | `packages/math/src` · .ts | 16 → 16 | `curve.ts:405`, `vector.ts:148,138` |
| Django [`4fab678a`](https://github.com/django/django/tree/4fab678a0739d54401ccee7eb587553657c9f76e/django/utils) | `django/utils` · .py | 48 → 48 | `html.py:117,144,132` |
| Prometheus [`ea954809`](https://github.com/prometheus/prometheus/tree/ea954809ceafceb53ecfa295ab0947753929de9e/model) | `model` · .go | 52 → 52 | `labels/matcher.go:74,63`, `labels/regexp.go:61` |
| Tokio [`facc6fc4`](https://github.com/tokio-rs/tokio/tree/facc6fc47eb2ba13a465a3179f8e34db620561ec/tokio/src/sync) | `tokio/src/sync` · .rs | 41 → 41 | `semaphore.rs:569`, `batch_semaphore.rs:237,316` |
| Guava [`4d41665a`](https://github.com/google/guava/tree/4d41665af1b05bad09039b82cb2a1a474a7bceaf/guava/src/com/google/common/base) | `guava/src/com/google/common/base` · .java | 53 → 53 | `Preconditions.java:1526,1532,1503` |
| nlohmann/json [`f422b753`](https://github.com/nlohmann/json/tree/f422b753cca0143b2c8545df2e1422171a2f9cd5/include) | `include` · .hpp | 50 → 50 | `nlohmann/detail/input/lexer.hpp:2160,2145,1873` |

### Three calls per language

| Project | Source path through four functions | Octocode edges | Graphify edges |
|---|---|---:|---:|
| Excalidraw | `curveOffsetPoints → vectorNormalize → vectorMagnitude → vectorMagnitudeSq` | 3 | 3 |
| Django | `json_script → format_html → conditional_escape → escape` | 3 | 3 |
| Prometheus | `MustNewMatcher → NewMatcher → NewFastRegexMatcher → optimizeAlternatingLiterals` | 3 | 3 |
| Tokio | `add_permits → release → add_permits_locked → assign_permits` | 3 | 2 |
| Guava | `checkPositionIndexes → badPositionIndexes → badPositionIndex → Strings.lenientFormat` | 3 | 2 |
| nlohmann/json | `scan → skip_whitespace → get_ignoring_pending_unget → track_after_read` | 3 | 3 |

## Scoring

For each A → B → C → D we asked for callees of all four, callers of B, C and D, and routes A → C, B → D, A → D and D → A. That gives 11 queries per tree per round. Each quality outcome repeated across all three rounds. The table counts distinct probes once.

| Quality check | Octocode before | Octocode after | Graphify |
|---|---:|---:|---:|
| Represented source paths | 260/260 | 260/260 | 260/260 |
| Definitions at the selected file and line | 23/24 | 24/24 | 24/24 |
| Calls citing the selected direct line | 16/18 | 18/18 | 15/18 |
| Complete A → B → C → D sequences in the export | 4/6 | 6/6 | 4/6 |
| Callee queries returning the expected target | 16/18 | 18/18 | 16/18 |
| Caller queries returning the expected source | 16/18 | 18/18 | 16/18 |
| Pairs reachable within two calls | 10/12 | 12/12 | 10/12 |
| Pairs reachable within three calls | 4/6 | 6/6 | 4/6 |
| Unexpected direct reverse edges / valid checks | 0/17 | 0/18 | 0/18 |
| Unexpected reverse paths / valid checks | 0/5 | 0/6 | 0/6 |

A direct hit requires the expected neighbor in the requested direction. We exclude Graphify’s `rg` fallback. Separately, we checked the saved definition by file, name and line, the directed link between the definitions and the selected call-site line. A complete sequence requires all three links. A reverse check counts only when the query returned an answer. This small sample cannot estimate repository-wide precision or prove runtime behavior.

A route succeeds if its endpoints are connected within the stated hop budget. **The exact shortest lengths** were two for 11 of 12 two-call requests and three for 5 of 6 three-call requests in updated Octocode. Both exceptions are shorter routes in Guava. For every successful Octocode route we followed `nextCall` and matched source, target, lines, count, binding and confidence to the export. That checked 120 hops across 54 forward routes including repeats.

### Pagination check

The Guava `callers` query for `Strings.lenientFormat` now returns 64 caller rows, four nodes and three edges. It needed two pages at the default 4,096 tokens and 11 at 1,024. On all three builds we followed `next.query` until absent and compared the concatenated evidence arrays with the one-page result. The fields and their ordering matched.

## What changed

- **Tokio** — Octocode follows `self.ll_sem.release(n)` across files and infers the type of `waiter` from the collection pattern at `batch_semaphore.rs:316`. The export also keeps functions, methods and constructors with no linked calls. Graphify found the last call but missed the cross-file link.
- **Guava** — The parser can recover the annotated vararg on `Strings.lenientFormat`. The ordinary static import resolver now links `Preconditions.java:1503,1507`. Line 1538 calls the same function directly from `badPositionIndexes`, so a shortest route can skip `badPositionIndex`.
- **Django** — Graphify cited the callback passed to `map` on line 143. Octocode cited the direct call on line 144. Both receive credit for the relationship.
- **C++** — An earlier benchmark inherited a parent ignore rule for `output/`, hiding three headers from both tools. Isolating each input restored `binary_writer.hpp`, `output_adapters.hpp` and `serializer.hpp` in both baselines and the updated graph. The project’s own ignores still apply. Graphify warned about partial extraction in 20 headers. Its route through `skip_bom` and `get` also reaches the requested endpoint.

## Reproduction

Use the pinned revisions above. Copy only the tracked files of the listed extension into a fresh root, preserving paths. Run `git init -q` there to isolate the input from parent ignore rules. Verify the same relative paths and file hashes for each tool. Use separate empty homes and fresh copies per trial. Set `RESULT` in the examples to the directory returned by `build_graph`. Use exact symbol IDs from the saved graph for overloads.

```sh
octocode-graph build_graph --path . --lsp off --json
octocode-graph query_graph --result RESULT --query 'callees model/labels/matcher.go#NewMatcher --tokens 16384' --json
octocode-graph query_graph --result RESULT --query 'callers model/labels/regexp.go#NewFastRegexMatcher --tokens 16384' --json
octocode-graph query_graph --result RESULT --query 'region model/labels/matcher.go#MustNewMatcher model/labels/regexp.go#optimizeAlternatingLiterals --tokens 16384' --json
```

```sh
graphify update .
graphify callees matcher.go:NewMatcher
graphify callers regexp.go:NewFastRegexMatcher
graphify chain matcher.go:MustNewMatcher regexp.go:optimizeAlternatingLiterals
```

Follow `nextCall.target` from the entry in a symbol `region`. The target’s `toOutcome` decreases by one on each step. Read remaining pages if a target is outside the current page. A disconnected saved declaration returns an empty region. Unknown IDs still produce a lookup error.
