# Scope evidence before reading it

A known path and term can go directly to a patch read. If the path is unknown, list changed files, then request matching hunk coordinates or actual lines. Use the [three runnable examples](../../../../docs/OCTOCODE_TOOLS.md#find-code-in-a-commit-by-path-and-text) to verify both revisions. Keep automatic paging and follow every continuation needed for the claim.

## Local reuse of provider answers

The [manifest](../../../../MANIFEST.md) calls for the least context that supports a conclusion. The [agent guide](../../../../docs/OCTOCODE_AGENTIC_CHEAT_SHEET.md) explains the separate effect of stable model context. Keep the provider read stable where possible, change the local selector and return only the needed evidence. An access check, a fresh source and a continuation each serve a different purpose. [Storage and reuse](../../../../docs/STORAGE_AND_LIMITS.md#narrow-a-read-without-downloading-it-again) describes these boundaries.

Compared filter build `d4e22880dc21` with cache build `65a5f5ab5e6b9868316c4c8f54ae819aa6776027befa96d85a074825b0be0eb2`. Both use the same schemas. The [17 workflows](selection-cache.csv) ran in a fresh home and stdio MCP session per workflow and build with the expanded tool preset and recorded providers. Each agent-style sequence asked A, repeated A, changed one selection to B and restored A. The sparse checkout was an identical-read control. Counts include both Git HTTP requests per fetch. Times cover the tool calls through their returned pages and exclude MCP startup. No live network requests or missing recordings occurred in the recorded comparison.

| Change after warming A | Provider requests before → after, median | Local playback time before → after, median | Evidence |
| --- | ---: | ---: | --- |
| Filter rust-analyzer PR 20000 by `^crates/mbe/` | 2 → 0 | 9.83 → 4.34 ms | Same four of eight files and change counts. The original observation time adds 17 estimated reply tokens. |
| Set explicit literal in a pinned ripgrep diff | 52 → 6 | 4,208 → 791 ms | Same commits, file deltas, binary warning and three pages. Each page still proves current access. |

[Three trials per build](selection-cache-trials.csv) ran in before/after, after/before, before/after order. The first trial is also in the 17 workflows. The post-change diff step used 6, 26 and 6 requests. In trial two even the exact repeat used 52. The trace shows extra Git transfers without identifying the reason for that miss. Across all four steps of all three trials, the diff used 357 → 285 requests and the PR used 9 → 3. These small playback samples measure the two transitions, with other work running on the machine. They do not predict live GitHub or model latency.

Across the 17 workflows, all 68 paired responses agreed after removing timestamps, cursor values and the per-run home prefix. First reads used 164 requests on both builds. The change steps used 107 → 59. All four steps together used 295 → 247. The mix includes two diff workloads and local tools, so the totals apply only to this set. A tool cache hit still sends selected evidence to the model. The [30-question agent comparison](selection.md) predates these changes.

### What to reproduce and when to fetch again

- **PR and commit.** Read `sections:["files"]` on `rust-lang/rust-analyzer` PR 20000, then add the path filter above. A fresh GraphQL inventory can cover another files-only read when the count agrees, the provider reports the end and every file has usable metadata. Preserve REST on a cold filtered read, an incomplete list or a rename without its previous name. A patch or hunk still needs actual patch text. Disabling the cache brought the filtered read back to two requests with the same evidence. The small PR fit one public page even at a reduced response budget. A separate Rust test warms a short internal first page and selects a file beyond that page. On ripgrep commit `4649aa9700619f94cf9c66876e9549d83420e16c`, switching to patches matching literal `version` needed no extra request.
- **History.** Enable clone support. In `BurntSushi/ripgrep` use `operation:"diff"`, ref `3e85c6c148fdce38a99ceeb9d2780dc7b03b4a4f`, `limit:2` and `matchString:["max_columns_preview"]`. Follow every cursor. Set `regexEngine:"literal"` and repeat. The effective engine now determines the count key. Changing to three different alternatives still cost 52 requests. Counts depend on the credential partition, repository, pin, patterns and allowed objects. No blob cache was added. For commit listing, project `messageHeadline` on the first five commits for `crates/core/main.rs`. Only the first page was recorded. Exploratory requests for the next page and a separate PR history query lacked recordings, so neither is included in that comparison. The full end-to-end suite separately exercises PR and issue search.
- **Search and files.** Project repository descriptions, filter the indexed paths for `fn main` by `^crates/`, narrow the `crates` tree at tag `14.1.1` to `^(core|cli)$`, or switch the first 12 lines of `Cargo.toml` to the Rust expression `^version`. Each changed read took zero provider requests. The filtered code response actually grew from 111 to 125 estimated tokens over the warm unfiltered reply because the filter notice cost more than the excluded path.
- **Registry and URI.** Resolve npm `zod@3.22.4`, then request details. Check npm `lodash@4.17.20`, then use its package URL `pkg:npm/lodash@4.17.20`. Neither change sent another request. Switching the advisory summary to details added one OSV batch query and returned seven pages. Ask for those details when the decision needs them.
- **Local, graph and classification.** Repeated sparse clone of `crates/globset` reused the checkout. The local paths, scoped ripgrep expression, reader engine and declaration toggle tests verify restored evidence. Zero network calls cannot prove local cache hits. The separate graph cases exercise snapshot freshness, lookup, edges and pagination. Classifier tests use previews and loopback inference. See [cache controls and classifier checks](cache.md). Neither graph nor paid model work is part of the 17-workflow timing table.

### Cache build checks

1,276 GitHub Rust tests passed. The offline CLI and MCP suite passed 1,298 checks in 61 cases and 653 calls, with no failed or unverified checks. It consumed 328 recorded answers, down from 330. Rust lint and documentation verification passed. Repeated live Axios and Vue tree, code, file and commit checks passed, as did the Vue PR and comparison checks. The final live Vue workflow measured 5,452 → 656 → 159 estimated reply tokens for all patches, one patch and selected lines. The Axios workflow measured 965 → 965 → 137. The reduced scopes answer narrower questions. Estimates include variable metadata and are separate from model usage.

## Shared path filters on the filter build

Binary `20.4.0+e32c26ef` had SHA-256 `d4e22880dc2172fefa1fad9266bb2259f204dc6a86a2cebfa5c2bf2ea15baf15`. The [filter guide](../../../../docs/OCTOCODE_TOOLS.md#select-paths-then-search-text) explains which tools take the new field. Four operations share one optional Zod field and one Rust predicate. The predicate runs against the tool's relative path before returning evidence. Search state, error recovery and rename handling remain specific to each tool.

The [original research bank](selection.md) ran before these changes. The table compares broad and filtered calls **on the filter build**, using the same source revision. Counts are estimates of compact MCP result text in `o200k_base`, including metadata and all requested pages. The agent must still pay for its request and subsequent reasoning.

| Tool and scope | Broad → selected | Estimated reply tokens | Verification |
| --- | --- | ---: | --- |
| structureSearch files on 18 local files | Three nested TypeScript entry points, including `café` | 108 → 35 | Identical paths and order in one page and two pages. Forcing a small first page cost 109. |
| ghStructure on Axios `lib/helpers` | `^buildURL[.]js$` | 327 → 19 | One entry, present in the full directory |
| ghStructure on Vue `packages/runtime-core/src` | `^hydration[.]ts$` | 295 → 21 | One entry, present in the full directory |
| ghSearchCode in Axios, `buildURL` | 13 paths → 1 | 131 → 72 | Kept `lib/helpers/buildURL.js` |
| ghSearchCode in Vue, `createHydrationFunctions` | 2 paths → 1 | 71 → 80 | Kept `packages/runtime-core/src/hydration.ts`. The exclusion notice cost more than the removed path. |
| ghGetHistoryItem on the Vue commit below | Six files → one patch → two matching lines | 5,456 → 656 → 159 | Rust regex and literal preserved both source anchors |
| ghGetHistoryItem on the Axios commit below | One file → same file → one matching window | 965 → 965 → 137 | Path selection alone saved nothing on this single-file commit |

The code index returned Axios at `ff6f62894640782779f6aeefdc752f02acbed3b4` and Vue at `f6d7e14af7f5c581dff512dc510a6b3be4de25fa`. The path-only projections used `fields:["path"]` and an anchored expression for the corresponding path. Each filtered set equaled the same expression applied to the complete returned path list. A separate exact-file call preserved the original text hit. On Vue PR 15035 and the comparison from the parent to the Vue commit, a literal include and a path regex yielded identical patch rows. The PR cost 226 tokens either way and the comparison cost 161 and 162. Use a simple exact path when available. Reserve the expression for uncertain paths or multiple alternatives.

### Cache and discovery

An instrumented loopback provider served a pinned file containing two URLs ending in `a.b` and `axb`. Literal → Rust regex → PCRE2 → literal selected 1 → 2 → 2 → 1 lines through both readers. The GitHub sequence made two provider requests on the first read and zero on each subsequent read. That file reuse also worked before this change. The new tree predicate selected `a.ts`, then `b.ts`, then `a.ts` again with one tree request total. These counts cover one process and a stable revision. They say nothing about cache boundaries between users or network latency.

| Discovery measurement | Commit-search build | Filter build |
| --- | ---: | ---: |
| Core GitHub preset, six tool definitions, bytes with titles | 16,396 | 16,374 |
| Same definitions, estimated tokens without titles | 4,059 | 4,059 |
| Native default MCP tools/list array, seven tools, estimated tokens | 4,589 | 4,589 |
| Native tools/list with local enabled, eleven tools, estimated tokens | 8,132 | 8,143 |
| Core instructions for the default seven, characters | 3,045 | 3,073 |

These JSON and instruction measurements are separate from provider prompt accounting. The added path rule costs 28 instruction characters. The GitHub catalog and host limits were unchanged.

### Filter build verification

The filter build passed 4,548 tests in the five affected Rust libraries (13 ignored by the suites), six runtime field-effect tests and 2,201 sibling core tests. Rust lint, contract generation checks and documentation verification passed. The offline CLI and MCP suite ran 61 cases with 653 calls and 1,298 checks, zero failures and zero unverified checks. It replayed 330 recorded provider answers. The live Axios and Vue calls and the instrumented cache fixture were separate. The 16-tool schema and 33-case selector matrices were rerun unchanged.

Three checks in the temporary measurement reader initially misunderstood the result formats. A directory can use relative `entries`, the projection `fields:["path"]` returns `paths`, and an invalid local regex has error code `invalidPattern`. The corrected checks read those forms, verify the offending field and require `errorClass:"correctInput"`. They passed on the same frozen binary. For future checks use the repository's end-to-end readers, which handle grouped paths and relative entries.

## What changed in commit search

The [paired benchmark](selection.md) was already in progress when the commit-search work began. The following live stdio MCP checks used its subsequent commit-search build `36b70ab60dad`. The measurements count UTF-16 units in each compact JSON page, summed across pages without transport wrappers. Token estimates use `o200k_base`, including the cursors in these replies. They measure what the tool returned, not provider bandwidth or model input after caching.

| Commit and selector | Inventory | All patches | Selected patch | All headers → selected | Selected header reply before → after fix |
| --- | ---: | ---: | ---: | ---: | ---: |
| [Vue](https://github.com/vuejs/core/commit/3859af4066edeba647e886decb9b4737d7f371cc) · `packages/runtime-core/src/hydration.ts` · `subTree.anchor` | 385 | 18,990 (3 pages) | 492 (1 page) | 11 → 1 | 262 → 262 |
| [Axios](https://github.com/axios/axios/commit/36bebd1c887a27c91d9dcaad5ec9fa82c5e3ba37) · `README.md` · `onUploadProgress` | 118 | 3,418 | 360 | 4 → 1 | 466 → 195 |

- The **new hunk filter** took Axios from four headers to the one matching header, 153 → 76 estimated tokens on identical input. Vue already had one matching header after path selection.
- The **existing focused patch workflow** took Vue from 5,454 to 158 estimated reply tokens and Axios from 965 to 137. Vue inventory plus focused patch plus source windows for both sides totaled 1,810 characters. The full patch comparison alone uses a different request and cannot establish a version improvement.
- A pinned file read verified Vue's deletion at [parent line 404](https://github.com/vuejs/core/blob/898e2ca2441ea3ac064f3b38db47a0aa1b7a556d/packages/runtime-core/src/hydration.ts#L404) and addition at [commit line 406](https://github.com/vuejs/core/blob/3859af4066edeba647e886decb9b4737d7f371cc/packages/runtime-core/src/hydration.ts#L406). Axios line 1938 was unchanged context. Header and context hits alone do not prove a changed line.
- Combined header and body searches recovered missing matches on [Vue PR 15035](https://github.com/vuejs/core/pull/15035) (2 → 3) and [Axios PR 10644](https://github.com/axios/axios/pull/10644) (1 → 3). The replies grew because they now return the missing evidence. PR message filters kept 3/6 and 8/13 commits respectively. Both zero-match cases reported the exclusions without falsely claiming a provider limit. The first suggested recovery for an empty file scope worked on each PR.

## Search to fetch

| Flow | Check | Result |
| --- | --- | --- |
| GitHub code → pinned file | `buildURL` in Axios and `createHydrationFunctions` in Vue | All 10 small or large page comparisons agreed after decoding content, ranges, blocks, compact and auto views. Vue block returned the same 712 rows in 18 pages and one page. |
| Unresolved index hit → file | A 2.1 MB loopback file, mixed-case literal and regex-shaped literal | Follow-up retained case, requested neighboring lines and literal mode. A stale literal produced an empty answer instead of an unintended regex hit. |
| Local search → local fetch | OR, smart case, literal, Rust and PCRE2, CRLF, Unicode, ranges and overlapping context | All 30 matched-text walks agreed on numbered lines and selection marks across page sizes. Separate range-with-block test fixed 28 falsely selected context rows. Both page sizes selected only line 379 among 38 visible rows. |
| Repeated source indexes | TypeScript and Python fixtures, before selection changes → commit-search build | 2,918 → 2,320 and 505 → 327 characters with the same 123 and seven numbered rows. |
| Local history → commit | Clone-enabled diff on `octocat/Hello-World`, file `README`, two commits scanned | Literal and Rust regex found the same introduction. An explicit literal miss stayed empty. Per-pattern occurrence counts can miss moves or equal-count rewrites. |

## Filter choices for each tool

Use exact locators to identify the resource, path filters to select files, text patterns on the loaded content and semantic filters only where meaning decides. Returning a filtered page cannot establish absence outside the available data. A literal in a file can be a URL. A repository URL, registry address or language server URI needs the tool's own resolution and validation.

| Tool | First choice | Boundary or follow-up |
| --- | --- | --- |
| ghSearchRepo | Known owner and repository go straight to the desired read. Otherwise narrow keywords, matchIn and filters, then project fields. | A partial provider list cannot prove uniqueness. |
| artifactSearch | Resolve the exact package version and ecosystem once. | Check package name at the source ref before reading implementation. Neither research agent used this tool. |
| ghStructure | Select a base directory, globs and optional pathRegex on tree. | Materialize only the selected files for repeated local text searches. Refs use their own name filter. |
| ghSearchCode | Narrow literal index candidates using path, extension or name, then pathRegex. Select fields to skip bodies. | Indexed keywords are required together. matchString alternatives are literals. Regex over an incomplete index could silently miss files. |
| ghGetFileContent | Group reads at one SHA. Match alternatives with explicit regexEngine and caseMode, or combine overlapping ranges. | Use content for exact quotes. Block expansion is useful when the surrounding declaration changes the interpretation. |
| ghSearchHistory | Use path and ref for file history or keywords for messages. | Clone-enabled diff counts each expression separately. The same file may lose one term and gain another. |
| ghGetHistoryItem | Use include or pathRegex before matching patch text, then hunks for coordinates or patches for lines. | reviewPath targets a thread root. Use separate batch rows for different patch and discussion filters. |
| ghCloneRepo | Pin ref and request sparse paths when Git history or repeated scans justify storage. | Check the checkout revision. A sparse checkout limits conclusions about absent files. |
| structureSearch | Use files with nameRegex for basenames or pathRegex for nested paths. Use match or symbols for syntax. | Nonmatching parents must still admit qualifying descendants. |
| localSearch | Use a scoped rgCommand with fixed strings, globs, regex or a file-only view. | Pass the returned path and lines to localFetch. A command is the public input here. |
| localFetch | Reuse exact ranges or select matchString alternatives with a text engine. | Use ranges to bound context. Use symbols alone for an outline. |
| lspSearch | Resolve an occurrence with path, symbolName and line before expanding references. | Use testCode or includeDeclaration on supported operations. URI resolution belongs to the language server adapter. |
| graphBuild | Choose root, exclusions and parser globs before indexing. | Keep freshness and ignore rules explicit. Filtering edges after indexing cannot reduce build cost. |
| graphQuery | Restrict target, edge kinds, direction, depth and confidence on applicable operations. | Confirm symbol identity before concluding a caller is absent. |
| clasify | Apply the source tool's filters before preview and semantic questions. | A nested source inherits only its allowed form. File sources take ranges. No paid classification trial here. |
| securityCheck | Supply the exact package and version, advisory ID, URL or revision for the operation. | Preserve verdict coverage. Matching the rendered advisory text could hide a relevant result. |

## Contract audit

The [16-tool matrix](selection-schemas.csv) covers 14 tools under the expanded MCP configuration plus the two graph operations via the graph CLI. The [graph inventory](selection-graph.csv) records 755 dependency and dependent edges from TypeScript and Rust entry points, with separate roots and LSP disabled. These static edges helped locate code for review. They cannot prove runtime behavior across language boundaries.

All 101 authored examples passed exact Zod and discovery validation. Each tool rejected a typo, an empty batch and one invalid input. Flat discovery admitted 15 of the 16 deliberately invalid combinations. The authoritative validators rejected all 16. All 12 proposed repair examples validated. The [33 extra selector checks](selection-selectors.csv) agreed between Zod and native. Nine cases that previously dropped orphaned `contextLines` now give a row-specific error. In mixed batches the valid sibling still succeeds. These checks sample the contract, including shared repository and ref inputs. They do not enumerate all field combinations.

The first build's Rust gate passed 11,570 regular and 602 separate tests. The first core gate encountered a worker reporting timeout. A separate offline run timed out on a Rust hover. On the subsequent commit-search build 2,199 core, 1,267 GitHub and 378 shared Rust tests passed, with three opt-in full-tree checks skipped in the shared suite. Offline end-to-end verification passed all 1,281 checks in 61 cases with 330 recorded answers and zero unverified checks. Lint, documentation and contract checks passed on rerun. The live checks above supplement the recorded cases.
