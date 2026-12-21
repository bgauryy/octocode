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

On the [schema probes](isolation-schemas.csv), 101 variant examples passed the core Zod schema and the discovery schema. The 14 MCP tools were listed on a full fixture with a synthetic classifier key. The two graph commands used core discovery and the graph CLI pinned to the same binary. Every tool rejected a malformed variant, an empty batch and a typo at runtime. All 48 failures returned `invalidInput`. All 44 offered repair examples passed Zod. The remaining four responses supplied no executable example.

**Discovery is permissive.** Of the 16 malformed variant probes, the compact discovery schemas rejected only the local search probe. Zod and native enforcement rejected all 16. Agents should see the operation-specific constraints when choosing a form. Expanding every alternative into every discovery response has a recurring input cost. Measure the actual `invalidInput` frequency and repair cost before adding those tokens. The six-tool GitHub preset measured 16,396 bytes and 4,058 o200k tokens by the core budget test. It is distinct from the default research session, which also has package lookup.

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

After clarifying that `view:"auto"` keeps line numbers and documentation while `content` is reserved for comment quotes, routing repository absence checks to `ghStructure`, and stating that omitted `ghGetHistoryItem` `sections` omit the body, a 3-way 30-question persistent comparison (`gh` CLI, `octocode-mcp@19.1.0`, and `@octocodeai/octocode-mcp@20.4.0`) ran on `octocode --mode rpc` (`gemini-custom/gemini-4-carbon:low`) with 120 blind reviews across `gemini-4-carbon:low` and `gemini-4-neon:low`. See the [user and developer guide](../../../../docs/GH_CLI_VS_OCTOCODE_V20.md), [3-way summary](octo-carbon-3way-summary.csv), [3-way per-question ledger](octo-carbon-3way-questions.csv), [`v20` vs `gh` summary](octo-carbon-summary.csv), [`v20` vs `gh` pairs](octo-carbon-pairs.csv), [actions](octo-carbon-actions.csv), [`v20` vs `gh` reviews](octo-carbon-reviews.csv), and [`v20` vs `v19` reviews](octo-carbon-v19-reviews.csv).

| Metric (30 persistent questions) | `gh` CLI | `v19.1.0` MCP | `v20.4.0` MCP | `v20` vs `v19.1.0` | `v20` vs `gh` CLI |
| --- | ---: | ---: | ---: | ---: | ---: |
| Total context size (`input`, cached + uncached) | 18,909,969 | 18,248,065 | 15,245,627 | −3,002,438 (−16.5%) | −3,664,342 (−19.4%) |
| Average context per request | 126,913 | 120,053 | 106,613 | −13,440 (−11.2%) | −20,300 (−16.0%) |
| Context compactions (300k window) | 1 | 2 | 1 | −1 compaction | 0 |
| Uncached input tokens | 747,373 | 931,181 | 627,930 | −303,251 (−32.6%) | −119,443 (−16.0%) |
| Follow-up fresh (`laterFresh`) | 593,012 | 763,441 | 491,357 | −272,084 (−35.6%) | −101,655 (−17.1%) |
| First-request fresh (`firstFresh`) | 154,361 | 167,740 | 136,573 | −31,167 (−18.6%) | −17,788 (−11.5%) |
| Output tokens | 58,564 | 72,425 | 76,190 | +3,765 (+5.2%) | +17,626 (+30.1%) |
| Returned tool payload | 910,143 B | 1,405,864 B | 781,380 B | −624,484 B (−44.4%) | −128,763 B (−14.1%) |
| Median / total wall time | 66.2 s / 2,587 s | 80.4 s / 3,285 s | 64.9 s / 2,379 s | −15.4 s / −906 s (−27.6%) | −1.3 s / −208 s (−8.0%) |
| Blind quality / depth vs `v20` (60 verdicts/pair) | 9.88 / 4.92 | 9.83 / 4.73 | 9.87 / 4.92 (`gh`) · 9.87 / 4.83 (`v19`) | +0.04 qual · +0.11 depth | −0.02 / 0.00 |
| Unanimous blind preference vs `v20` | 3 wins | 2 wins | 9 wins vs `v19` · 4 wins vs `gh` | 9–2 (13 ties, 6 splits) | 4–3 (14 ties, 9 splits) |

| MCP startup surface & live memory | Exposed tools | `o200k_base` tokens | Wire bytes | Live 30Q session RSS | Magnitude vs `v19.1.0` |
| --- | ---: | ---: | ---: | ---: | --- |
| `octocode-mcp@19.1.0` (last unscoped default) | 9 | 18,414 | 84,367 B | 140.1 MB | `████████████████████` (1.00×) |
| `@octocodeai/octocode-mcp@20.4.0` (`full` preset) | 13 | 9,402 | 38,065 B | 11–33.5 MB | `██████████░░░░░░░░░░` (−48.9% surface) |
| `@octocodeai/octocode-mcp@20.4.0` (default preset: GitHub + package) | 7 | 4,700 | 18,886 B | 11–33.5 MB | `█████░░░░░░░░░░░░░░░` (−74.5% surface) |

- Against `v19.1.0`, `v20.4.0` reduced total session context by 3.00M tokens (16.5%), uncached input by 303,251 tokens (32.6%), returned tool payload by 624,484 bytes (44.4%), total wall time by 906 seconds (27.6%), and live server resident memory from 140.1 MB to 11.0–33.5 MB while winning unanimous blind preference 9 to 2.
- Against `gh` CLI, `v20.4.0` reduced total session context by 3.66M tokens (19.4%), uncached input by 119,443 tokens (16.0%), follow-up fresh input by 101,655 tokens (17.1%), returned tool text by 128,763 bytes (14.1%), and total wall time by 208 seconds (8.0%) while leading unanimous blind preference 4 to 3 (`Q2`, `Q16`, `Q25`, `Q27` vs `Q5`, `Q9`, `Q30`).
- Across 187 GitHub file-read queries, `view:"auto"` rose from 0 of 194 on the earlier partial run to 48 of 187 (25.7%), with 45 responses minified on the wire. Only 25 of 6,050 unique source lines were reread across all 30 questions (0.41% overlap). Five of 133 `v20.4.0` calls (`3.8%`, versus 41 of 160 `v19.1.0` calls, `25.6%`) exceeded the host's 19 KB context-spill threshold (`nonJson` in `octo-carbon-summary.csv`); only two of 133 `v20.4.0` calls (`1.5%`) were genuine `invalidInput` errors.

## Verification

The pinned host build passed [61 end-to-end cases](isolation-e2e.csv), 653 calls and 1,298 checks with zero failed or unverified checks on both the recorded provider tape (328 responses) and live upstream endpoints. This includes the CLI, stdio MCP, graph, local language servers, GitHub, registry, preview and security fixtures. Core passed 2,204 tests, configuration passed 277, dev script tests passed 282, browser tools passed 1,078, and the focused benchmark and end-to-end harness suites passed 71. The contract comparison, documentation verification and skill checks passed. These are focused checks, not the entire Rust release gate.

| Build | SHA-256 |
| --- | --- |
| Initial | `65a5f5ab5e6b9868316c4c8f54ae819aa6776027befa96d85a074825b0be0eb2` |
| Intermediate | `fbb03444fedf067b28d10d7df657894f56e64276880f71d0c21b2f1589b76f14` |
| Final | `48afb3e67bf5602e3ed6c0cc2b77829dbfb690a7c75b0cc85509f8920c884571` |
