# Worker isolation and tool contracts

The expensive diff repeat was reproducible across a worker restart. With fixture cleanup isolated, nine warm walks on the final build each used six recorded requests. The change protects a running worker. It does not preserve memory across a real restart.

## Three pages, same evidence

| Run | Cold | Repeat | Explicit literal | Restore default |
| --- | ---: | ---: | ---: | ---: |
| Earlier [anomalous trial](selection-cache-trials.csv) | 55 | 52 | 26 | 6 |
| Controlled interruptions on original build | 55 | 52 | 26 | 6 |
| Concurrent fixture cleanup, original build | 55 | 6 | 6 | 6 |
| Concurrent fixture cleanup, final build, each of three trials | 55 | 6 | 6 | 6 |

The [trial ledger](isolation-cache.csv) includes another eight control sessions on the original binary. All 36 warm walks used six requests. The worker numbers are anonymous identities observed while materializing Git data. Blank means the control did not record identity. Elapsed time includes test activity and is unsuitable for comparing model performance.

1. Use a fresh home and stdio MCP session with clone support and the recorded Git provider. Ask `ghSearchHistory` for `operation:"diff"` on `BurntSushi/ripgrep` at `3e85c6c148fdce38a99ceeb9d2780dc7b03b4a4f`, `limit:2`, and `matchString:["max_columns_preview"]`. Walk every returned cursor. Repeat, add `regexEngine:"literal"`, then restore the original input.
2. In the interruption control, stop only the experiment's disposable worker after the first walk and again after page one of the repeat. The repeat used three page counts of 22, 4 and 26. Page one belonged to the previous worker. The next walk had to recover that page and used 22, 2 and 2. That accounts for the 26. Each uninterrupted warm page still made two requests to recheck access. There were zero missing recordings.
3. At those same two boundaries, run a second fixture reading a local file and drain it. Verify the original worker stays alive and compare all three pages of evidence to the first walk. All four cleanup trials passed. The 26-request walk fell to 6, a 76.9% reduction under these conditions. No tokens, permissions or raw blobs are shared across homes by the fix.

The original measurement lacked worker IDs. The interruptions reproduce its signature and establish a mechanism, but cannot identify which process caused the historical restart. The live default MCP benchmark excludes clone-dependent diff search. Provider requests in this experiment and input tokens credited by Codex measure different caches.

## What changed

The affected clients were warm research sessions running alongside the test suite. General end-to-end, provider-page and security teardown previously called global cache clearing. That command also stops warm servers in the same user socket directory, which can be shared even with different homes. The [fixture helper](../../../../skills-dev/octocode-dev/scripts/e2e/workers.mjs) now creates a private executable, checks exact ownership of the server command and socket, and waits for a drain acknowledgement. The [worker test](../../../../skills-dev/octocode-dev/scripts/e2e-workers.test.mjs) covers similarly named processes and missing acknowledgements. The explicit user cache-clear command keeps its original scope.

The [headless launcher](../../scripts/agent.mjs) also uses a separate, hash-checked executable copy per MCP lane, waits for child shutdown before removing temporary job directories so aborted runs keep `metrics.json`, [drains](../../scripts/workers.mjs) that lane's private Unix worker when a persistent session ends, and supports [Octocode RPC sessions and blind judges](../../scripts/octocode.mjs). Hard links preserve inode identity. This extra separation does not imply the old lanes exchanged evidence. Each lane also has its own home, cache and conversation thread. The [observer](../../scripts/metrics.mjs) counts a cursor as followed only for the issuing tool and exact continuation input. Optional suggestions do not count as pages. Registry output alone cannot prove GitHub access.

## All 16 tools

See the [current release ratings](../../../../docs/GH_CLI_VS_OCTOCODE_V20.md#7-what-changed-in-each-tool) for the 16 tool results, invalid-input checks and startup measurements on `20.4.0+9b50d904`. The following schema measurements come from the earlier isolation study.

On the [schema probes](isolation-schemas.csv), 101 variant examples passed the core Zod schema and the discovery schema. The 14 MCP tools were listed on a full fixture with a synthetic classifier key. The two graph commands used core discovery and the graph CLI pinned to the same binary. Every tool rejected a malformed variant, an empty batch and a typo at runtime. All 48 failures returned `invalidInput`. All 44 offered repair examples passed Zod. The remaining four responses supplied no executable example.

**Discovery is permissive.** Of the 16 malformed variant probes, the compact discovery schemas rejected only the local search probe. Zod and native enforcement rejected all 16. Agents should see the operation-specific constraints when choosing a form. Expanding every alternative into every discovery response has a recurring input cost. Measure the actual `invalidInput` frequency and repair cost before adding those tokens. The six-tool GitHub preset measured 15,236 bytes and 3,806 o200k tokens on `20.4.0+71d8282c`. It is distinct from the default research session, which also has package lookup (`17,124` bytes, `4,265` o200k tokens). See the [11-tool `v20`-vs-`v19` head-to-head](../../../../docs/GH_CLI_VS_OCTOCODE_V20.md#earlier-tool-measurements) for per-tool schema, wire and latency measurements across all 4 Local and 7 GitHub tools.

| Tool | Evidence and next action | Failure to watch |
| --- | --- | --- |
| ghSearchRepo | Use get for facts about a known repository. Use search for discovery. | Owner belongs outside filters. Verify upstream identity independently of rank. |
| ghSearchCode | Request paths for candidate files, then pin a span or replay a literal search at the returned revision. | A ref check verifies candidates. It cannot establish absence across that revision. Count grouped paths and walk all required pages. |
| ghStructure | Use the parent for siblings, relative globs or Rust path regex for a subtree, and refs for names. | Grouped directory keys carry full repository paths. Resolve moved documentation before requesting guessed children. |
| ghGetFileContent | Batch known paths under one owner, repository and ref. Use exact ranges, literal matches with context, or full declarations. | A symbol outline is a separate view. Reread only uncovered intervals and preserve original lines for quotes. |
| ghSearchHistory | List by path and ref for commits. Use keywords for commit messages. Optional clone-based diff checks per-file occurrence counts. | Rewrites preserving counts can escape diff search. An initial search page is insufficient for an exhaustive comparison. |
| ghGetHistoryItem | List changed paths, inspect hunk coordinates, then select actual patch lines by path and term. Resolve removed lines at base and added lines at head. | Rust path regex starts at repository root. Inline threads take an exact root path. Finish section continuations for totals. |
| artifactSearch | Resolve a named dependency from registry metadata before reading its repository. Check the package directory and release. | Guessing the parent's organization can select the wrong repository. A repository URL alone does not pin a release. |
| ghCloneRepo | Use sparse paths for repeated local research when enabled. | Empty path lists are invalid. Track materialized coverage and the pin. |
| localSearch | Preserve the actual matched literal, path and line coordinates for a follow-up. | A regular expression and the text it matched can require different fetch selectors. |
| localFetch | Use the same read semantics as GitHub, including exact versus compact views. | Treat unread block intervals as gaps. Avoid repeating the whole file for a few missing lines. |
| structureSearch | Use the appropriate tree, file, symbol or match operation and scope paths below the search root. | Symbol filters only apply to compatible operations. |
| lspSearch | Use resolved symbol locations for definitions and references. Follow incomplete coverage before claiming no callers. | Check the operation and server availability before passing declaration options. |
| clasify | Preview scoped candidates for semantic decisions. | Preview exercises configuration and shape only. No paid inference quality was tested. |
| securityCheck | Select the operation and its required ecosystem or URL. | Provider refusals and lack of advisory data must stay distinguishable. |
| graphBuild | Build the intended root and record the snapshot. | Keep a positive retention count. Rebuild when inputs change. |
| graphQuery | Match operation and selector, then verify edges at their source locations. | A possible match and a resolved edge have different evidentiary value. |

This table combines checks with workflow recommendations. It is not a claim that every tool changed or that the 30 questions exercised all operations. The [previous tool investigation](selection-tools.md) includes focused examples and earlier cache controls. Core source changes live in the sibling `octocode-mcp-host/packages/octocode-core` checkout. Generated data here came through contract regeneration.

## Paired 30-question Carbon check

| Pair | v20 used less uncached input | v20 returned fewer bytes | v20 finished sooner | Blind reviews |
|---|---:|---:|---:|---|
| v20 vs v19 | 25/30 | 30/30 | 25/30 | [60 verdicts](octo-carbon-v19-reviews.csv) |
| v20 vs `gh` | 20/30 | 21/30 | 12/30 | [60 verdicts](octo-carbon-reviews.csv) |

[Paired results](../../../../docs/GH_CLI_VS_OCTOCODE_V20.md) · [All questions](octo-carbon-3way-questions.csv) · [v20 minus `gh`](octo-carbon-pairs.csv)

## Verification

The [earlier isolation ledger](isolation-e2e.csv) records 61 cases, 653 calls and 1,298 checks with zero failures or unverified checks. The [release rerun](../../../../docs/GH_CLI_VS_OCTOCODE_V20.md#7-what-changed-in-each-tool) has one fewer `localFetch` call and check. It also reports the separate live provider run and eleven workflow comparisons. This includes the CLI, stdio MCP, graph, local language servers, GitHub, registry, preview and security fixtures. Core passed 2,204 tests, configuration passed 277, dev script tests passed 282, browser tools passed 1,078, and the focused benchmark and end-to-end harness suites passed 71. The contract comparison, documentation verification and skill checks (`91 / 91`) passed.

| Build | SHA-256 |
| --- | --- |
| Initial | `65a5f5ab5e6b9868316c4c8f54ae819aa6776027befa96d85a074825b0be0eb2` |
| Intermediate | `fbb03444fedf067b28d10d7df657894f56e64276880f71d0c21b2f1589b76f14` |
| Prior final (`126c0ec5`) | `48afb3e67bf5602e3ed6c0cc2b77829dbfb690a7c75b0cc85509f8920c884571` |
| Refreshed final (`71d8282c`) | `3e52663582aff2217a38870b0bc6c167671a1517af7569729f6c3bf56b2dca5d` |
