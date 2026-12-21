# Batch, query and pagination review

The [30-question Carbon comparison and 16-tool check](isolation-tools.md#paired-30-question-carbon-check) reduced uncached input by 16.0% (`−119,443` tokens) and returned bytes by 14.1% against `gh` CLI at matching quality and depth; see [gh CLI versus Octocode 20](../../../../docs/GH_CLI_VS_OCTOCODE_V20.md) for the user and developer guide. Earlier, the [paired selection run](selection.md) had narrowed the uncached input gap to 3.57%. See [cache measurements](selection-tools.md#local-reuse-of-provider-answers) and [filter and reader checks](selection-tools.md#shared-path-filters-on-the-filter-build) for separate measurements of provider requests, commit search, local reads and schema handling.

For several spans of one file at one revision, send one query with several ranges. Three separate GitHub reads cost 492 estimated tokens. The same nine lines and commit SHA took 345 with grouped ranges, a 29.9% reduction. Both builds supported the cheaper request. This change teaches the choice in the tool description.

The [revised GitHub benchmark](final-research.md) covers all 120 answers on the frozen build, 60 blind reviews, an identical-request replay and the per-tool checks. MCP reduced latency and output on both models. Uncached input remained higher on both.

See also the [cache and classifier findings](cache.md) for request counts, replay behavior and storage health. The [earlier 30-question comparison](research.md) reports quality, depth, latency and measured model usage for Astra and Sol with default MCP and gh CLI.

## What changed in discovery

The startup guidance now recommends default paging and distinguishes top-level `next.input` from optional branches. The full guide explains result indexes and the shared UTF-16 budget. CLI help distinguishes display pages from row actions. The description pass left the validation contract byte-identical. A separate graph output repair subsequently closed the path hop schema without changing tool inputs. After removing only descriptions from both MCP listings, the tool definitions were identical.

| MCP preset | Tools | Earlier catalog | Revised catalog |
| --- | ---: | ---: | ---: |
| Default | 7 | 4,671 | 4,664 |
| Local | 4 | 3,573 | 3,567 |
| Full | 14 | 11,531 | 11,517 |

The full preset enabled clone, security and a synthetic classifier key. Each catalog counts a compact JSON object holding the startup instructions once and the tools/list array once. Per-tool totals below include the input schema, annotations and name. Individual token counts need not sum to a serialized array's count.

| Tool | Earlier | Revised | Decision checked |
| --- | ---: | ---: | --- |
| ghSearchRepo | 703 | 699 | Put owner on the query row outside filters. |
| ghSearchCode | 575 | 564 | Separate filename search from path-only output. Keep the per-file index limit and ref caveats. |
| ghStructure | 517 | 513 | Distinguish glob selection, depth and branches for files still to materialize. |
| ghGetFileContent | 667 | 675 | Share owner/repo and optionally ref. Group ranges at the same revision. Replay search hits with literal, insensitive matching. |
| ghSearchHistory | 1,056 | 1,056 | Project the required fields and check which scope the total covers. |
| ghGetHistoryItem | 704 | 707 | Finish display pages and relevant section branches for threads. |
| ghCloneRepo | 297 | 297 | Keep a checkout separate from a file-only read. |
| artifactSearch | 574 | 574 | Resolve registry version and check the source revision before reading. |
| securityCheck | 730 | 730 | Separate package advisories from repository scorecards and check provider disclosure. |
| localSearch | 456 | 453 | Combine alternatives with multiple -e patterns. Distinct paths consume query slots. Multiline counts can be occurrences. |
| structureSearch | 1,672 | 1,672 | Account for the first-page limit and follow the emitted continuation. |
| localFetch | 647 | 647 | Group ranges or match strings. Keep exact content for quotes. |
| lspSearch | 776 | 776 | Respect the automatic row window. |
| clasify | 1,982 | 1,982 | Separate preview, saved pages and actions that can incur charges. |

The graphBuild and graphQuery tools were exercised separately with octocode-graph. They do not contribute to this MCP catalog. All 16 CLI help pages displayed the UTF-16 unit and cursor guidance.

## Choosing the request

These are alternative requests on the revised binary. Arguments count compact JSON, replies count the raw MCP text, and totals sum across all calls. A cursor is counted each time it crosses the interface.

| Workload | Calls | Arguments | Replies | Sum |
| --- | ---: | ---: | ---: | ---: |
| GitHub, three separate ranges | 3 | 141 | 351 | 492 |
| GitHub, three rows repeating scope | 1 | 131 | 322 | 453 |
| GitHub, three rows sharing scope | 1 | 91 | 322 | 413 |
| GitHub, one row with three ranges | 1 | 67 | 278 | 345 |
| Five local files, one line each | 5 | 128 | 135 | 263 |
| Same five files in one batch | 1 | 108 | 159 | 267 |
| GitHub, five mixed reads separately | 5 | 215 | 555 | 770 |
| GitHub, mixed batch, default | 1 | 115 | 578 | 693 |
| GitHub, mixed batch, 700 units | 8 | 375 | 1,559 | 1,934 |
| Local, five mixed reads separately | 5 | 117 | 646 | 763 |
| Local, mixed batch, default | 1 | 97 | 668 | 765 |
| Local, mixed batch, 700 units | 8 | 358 | 1,723 | 2,081 |
| Local, 240 selected lines, content | 4 | 143 | 7,490 | 7,633 |
| Same lines, auto | 3 | 100 | 6,672 | 6,772 |
| Same lines, compact | 3 | 100 | 6,672 | 6,772 |
| Same lines, content, 1,200 units | 27 | 969 | 9,207 | 10,176 |

- The GitHub fixture uses BurntSushi/ripgrep 14.1.1, crates/core/main.rs, lines 1–3, 43–45 and 107–109. All four forms returned identical text at commit 4649aa9700619f94cf9c66876e9549d83420e16c.
- The [mixed batch check](../../../../skills-dev/octocode-dev/scripts/e2e/fetch-batch.mjs) compares a range, sparse match, invalid range, missing match and repeated selector with individual reads. It verifies the page order within each result, original query indexes, match keys, source text and revision. A failed row cannot inherit a commit SHA from successful rows. The extra index metadata can outweigh request savings for short local reads.
- The [sparse read fixture](../../../../skills-dev/octocode-dev/scripts/e2e/local.mjs) has 360 TypeScript lines with Unicode strings, comments and CRLF. All three views returned exactly 240 selected lines in order. Only content was checked for verbatim source. Compact and auto preserved identifiers, line numbers and string literals while removing comments and spacing.

## When to use one matchString array

On the same 360-line local fixture, literal case-sensitive selectors produced these results. Each strategy took two MCP calls including page continuations.

| Terms | Separate calls | Separate rows in a batch | One matchString array |
|---|---:|---:|---:|
| Disjoint, `item1` and `item2` | 4,630 | 5,031 | 4,697 |
| Overlapping, `item1` and `1   =` | 3,461 | 3,737 | 3,266 |

All three strategies returned the same distinct lines in each case. For the overlapping terms, a single selector returned 102 lines once. Independent selectors delivered 111 rows including nine repeats. For the disjoint terms, each individual read fit one page and returned 150 lines in total. An OR query is appropriate when the union is the unit of evidence. Keep rows separate for independent results. Small inputs and page boundaries can change which costs less.

## Verification and limits

The full offline run passed 1,279 checks in 61 cases with zero failures or unverified checks. It covered 16 tools, 67 operations and 24 views with 330 provider answers replayed from disk. To reproduce the behavior checks on the built host from the repo root, run the following command.

```sh
OCTOCODE_LANE=tool-review node skills-dev/octocode-dev/scripts/dev.mjs e2e --tier all --offline
```

Pinned host builds b7c7c97b2dbf and b37ffe0ae99b each ran 79 matched MCP calls with CLI parity checks. Parsed arguments and replies differed only in opaque cursors and expiry times. Test fixtures and recorded GitHub responses ran offline. The replay exercised the same requests on both builds, so it measures preservation of evidence. It cannot show how often an agent will choose a cheaper request.

A local count probe matched ripgrep. Two multiline matches spanning three lines returned two occurrences and three matched lines. Multiple -e terms across two distinct files and one repeated path produced two query results.

For every one of the 14 listed tools, both clients rejected zero, negative, fractional and nonnumeric page sizes on otherwise valid queries, an invalid cursor with a size, and an invalid cursor with queries. Pass integers as declared. The localFetch runtime also accepted the numeric string "1000". A separate localFetch check replayed a valid cursor with a different size. It retained the original page and returned a warning. Start a fresh request to change the target.

The definition test isolates the CLI cache so a fresh lookup cannot reuse the MCP answer. Intentional cursor transfers and checkout access use shared storage. In a separate experiment with different homes and interleaved clients on the same workspace, the seven-page LSP reference walk returned identical sites. MCP originally repeated the first page’s workspace root and diagnostic warning on six later pages. After including the read policy in the retained walk key, both clients stated them once. The standard parity check compares warnings.

Token estimates use js-tiktoken 1.0.21 with o200k_base. They exclude protocol framing, prompt history, model-generated answers, cached input and billing. A smaller call count alone does not establish a latency improvement. A claim about research quality or cost against gh CLI still needs isolated headless runs and blind judging.
