# GitHub research on the revised binary

**Astra's input regression remains.** The revised MCP agent used 96,108 input tokens after cache against 86,137 for gh CLI, up 9,971 (11.58%). The earlier difference was 9.2%. Sol used 25,459 more (22.92%). Both models generated fewer tokens and answered faster with MCP. Sol scored slightly higher on quality and depth, while Astra scored lower. These sessions do not show a general research advantage.

| Across 60 pairs | gh CLI | MCP | MCP change |
| --- | ---: | ---: | ---: |
| Input minus cache | 197,219 | 232,649 | +17.96% |
| Output | 55,648 | 51,162 | −8.06% |
| Median turn | 24.98s | 23.32s | −6.62% |
| Quality /10 | 9.30 | 9.27 | −0.03 |
| Depth /5 | 3.68 | 3.60 | −0.08 |

### Where input went

| Model | gh first requests | MCP first requests | gh subsequent requests | MCP subsequent requests | Net difference |
| --- | ---: | ---: | ---: | ---: | ---: |
| Astra | 30,933 | 28,575 | 55,204 | 67,533 | +9,971 |
| Sol | 19,767 | 19,586 | 91,315 | 116,955 | +25,459 |

These are uncached input tokens summed over the first model request of each of the 30 turns and all subsequent requests in that turn. The first group includes the opening request. Later requests include tool replies, further model work and context that missed cache. The counters cannot attribute the whole difference to tools. Both MCP agents spent less at the beginning of turns. Astra then used ten more model requests and received 36,694 more reply bytes. Sol used one fewer model request and received 22,146 more bytes.

Astra's largest gaps were Q25 (+1,701), Q3 (+1,381) and Q2 (+1,329). Sol's were Q2 (+6,130), Q28 (+3,592) and Q21 (+2,594). Excluding each model's three largest regressions still leaves MCP higher by 5,560 on Astra and 13,143 on Sol. All rows count in the headline.

### What the judges found

Both MCP answers on Q2 concluded correctly but failed to bound the complete source tree. On Q13 Astra missed the first overflowing Redis offset. Q28 needed explicit behavior at the size limit. On Q25 Sol linked the requested PR evidence more completely with MCP, winning 10/10 versus 7/10. The advantage was not uniform. Of 60 quality comparisons, 44 tied, seven favored MCP and nine favored gh. Of 60 depth comparisons, 43 tied, six favored MCP and 11 favored gh.

### What to optimize next

1. Use the repository tree and a small batch of exact reads to establish negative evidence. Searching broad tokens such as `export` inflates volume and still leaves uncertainty about files omitted from the search.
2. Keep comment selectors separate from patch selectors in the same batch. Use `bots:false` for human review questions. Read the full thread when bot feedback itself is material.
3. Prefer exact hit lines and grouped ranges over page budget overrides. Sol requested 19 explicit page sizes and Astra requested two. A larger budget cannot compensate for a broad selector. Measure full walks for completeness before changing any paging default.
4. Treat automatic omission of previously viewed lines as unsafe without a caller-visible scope and proof of what was delivered. Use source coordinates at a fixed revision when deciding which evidence to revisit.

## Experiment

The [previous round](research.md) found that Astra used 9.2% more input after cache on MCP. This round evaluates both agents on the [same questions](../../HARNESS.md#run-two-persistent-agents) from local main revision `684c17db9cf8479e36c4b26095fb8b74ac34ac1e`. The default Octocode MCP binary was frozen before Q1 at SHA-256 `9e8f41f9bc9636df57c476b9f9b7e52ef641b92ac9267441c1876cf344395544`. No researcher received the answer key, a tool catalog in the prompt, an explicit cache primer or guidance specific to the questions.

Each model ran two headless Codex sessions at low effort. Each side kept its own thread, working directory, tool access and cache across 30 turns in order. Both sides had the same research instructions plus their own access rules. The direct agent had gh CLI, shell text filters and npm metadata. The MCP agent had the seven default remote tools and no shell. No Octocode CLI research was permitted. Prompt caching was enabled on both sides. The four sessions ran concurrently on a shared development machine with other checks and isolated judgments running. DNS, model service time and machine load can affect timings.

Each pair went to one fresh Sol 6.2 judge in a privately randomized order. The [rubric](../../instructions/judge.md) and the two replies were accompanied by the question and matching source checks. The trace, costs and arm labels stayed out of the judge prompt. Before judging we added [a dated supplement](#q26-supplementary-source-checks-for-the-2026-12-21-run) to the private Q26 notes because the live documentation had moved. Neither the question nor the original key was edited. Source checks are evidence at particular revisions. A judge can miss valid alternatives. A single sequence per model and one judge per pair cannot establish a reliable difference in model quality.

[Per-turn counters and scores](final-research.csv) label Octocode MCP as `v20`. A turn is paired with the same question and model. Conversation context is shared between turns within each side, so the pairs are not independent trials.

## Answer quality and elapsed time

| Researcher | Quality /10 | Depth /5 | Median | p95 | Total incl. startup |
| --- | ---: | ---: | ---: | ---: | ---: |
| Astra 6.3 gh CLI | 9.43 | 3.80 | 29.24s | 63.43s | 888.89s |
| Astra 6.3 MCP | 9.27 | 3.60 | 25.63s | 59.74s | 842.73s |
| Sol 6.2 gh CLI | 9.17 | 3.57 | 24.62s | 46.32s | 774.57s |
| Sol 6.2 MCP | 9.27 | 3.60 | 20.92s | 44.37s | 666.62s |
| Both gh CLI | 9.30 | 3.68 | 24.98s | 51.10s | 1663.45s |
| Both MCP | 9.27 | 3.60 | 23.32s | 45.84s | 1509.35s |

Sessions ran concurrently. Total time adds session durations. Each duration includes startup once. Median and nearest-rank p95 use individual turns.

## Token accounting

| Researcher | Input | Cached | Input − cached | Output | Cache share |
| --- | ---: | ---: | ---: | ---: | ---: |
| Astra 6.3 gh CLI | 4,116,974 | 4,030,837 | 86,137 | 29,703 | 97.91% |
| Astra 6.3 MCP | 5,068,764 | 4,972,656 | 96,108 | 27,201 | 98.10% |
| Sol 6.2 gh CLI | 6,046,040 | 5,934,958 | 111,082 | 25,945 | 98.16% |
| Sol 6.2 MCP | 7,182,023 | 7,045,482 | 136,541 | 23,961 | 98.10% |
| Both gh CLI | 10,163,014 | 9,965,795 | 197,219 | 55,648 | 98.06% |
| Both MCP | 12,250,787 | 12,018,138 | 232,649 | 51,162 | 98.10% |

Input includes cached context. The numbers include discovery, setup and failed attempts. Every turn reconciled to its individual requests and every session to the final cumulative counters. Tool cache hits and host input caching measure different things.

## Same-question comparisons

| Model | Measure | MCP better | Tie | gh better | Median MCP minus gh |
| --- | ---: | ---: | ---: | ---: | ---: |
| Astra 6.3 | Quality | 2 | 22 | 6 | 0.0 |
| Astra 6.3 | Depth | 1 | 22 | 7 | 0.0 |
| Astra 6.3 | Input − cached | 12 | 0 | 18 | 149.0 |
| Astra 6.3 | Output | 24 | 0 | 6 | -66.5 |
| Astra 6.3 | Time (ms) | 22 | 0 | 8 | -2050.0 |
| Sol 6.2 | Quality | 5 | 22 | 3 | 0.0 |
| Sol 6.2 | Depth | 5 | 21 | 4 | 0.0 |
| Sol 6.2 | Input − cached | 7 | 0 | 23 | 753.0 |
| Sol 6.2 | Output | 19 | 0 | 11 | -77.5 |
| Sol 6.2 | Time (ms) | 22 | 0 | 8 | -3734.5 |
| Both | Quality | 7 | 44 | 9 | 0.0 |
| Both | Depth | 6 | 43 | 11 | 0.0 |
| Both | Input − cached | 19 | 0 | 41 | 487.0 |
| Both | Output | 43 | 0 | 17 | -68.0 |
| Both | Time (ms) | 44 | 0 | 16 | -2209.0 |

## Actions and diagnostics

| Researcher | Startup | Requests | Actions | Failed actions | Errors | Warnings | Empty | Partial | Retries | Duplicates | Compactions |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Astra 6.3 gh CLI | 2.67s | 97 | 77 | 2 | 2 | 0 | 0 | 0 | 0 | 0 | 0 |
| Astra 6.3 MCP | 5.58s | 107 | 87 | 1 | 1 | 41 | 8 | 0 | 0 | 0 | 0 |
| Sol 6.2 gh CLI | 2.40s | 100 | 72 | 4 | 4 | 0 | 0 | 0 | 0 | 0 | 0 |
| Sol 6.2 MCP | 5.20s | 99 | 82 | 5 | 6 | 43 | 4 | 1 | 0 | 0 | 0 |

A gh shell action may combine several commands. One MCP action can return multiple query rows. Failed actions count actions with at least one error. A partial search, empty match or warning may be expected. Retrying the same failed request or following its retry counts separately from trying a new path or scope.

## Default MCP tools used in the live round

| Tool | Astra calls | Sol calls | Reply bytes | Errors | Warnings | Empty | Partial | Retries | Duplicates |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| ghSearchRepo | 3 | 6 | 2,914 | 1 | 1 | 0 | 0 | 0 | 0 |
| ghSearchCode | 1 | 4 | 8,731 | 0 | 0 | 1 | 1 | 0 | 0 |
| ghStructure | 6 | 7 | 9,019 | 1 | 0 | 2 | 0 | 0 | 0 |
| ghGetFileContent | 62 | 51 | 400,222 | 5 | 75 | 9 | 0 | 0 | 0 |
| ghSearchHistory | 2 | 3 | 4,312 | 0 | 1 | 0 | 0 | 0 | 0 |
| ghGetHistoryItem | 13 | 11 | 104,287 | 0 | 7 | 0 | 0 | 0 | 0 |
| artifactSearch | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |

Reply bytes count returned text, not model tokens. Zero calls means this bank provided no agent-driven comparison of that tool.

## Repeated evidence

| MCP researcher | Distinct lines | Repeated lines | Exact span rereads | Unresolved reads | Patch lines | Shared with patches | Unresolved patches |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Astra 6.3 | 1,968 | 59 | 2 | 7 | 209 | 0 | 9 |
| Sol 6.2 | 4,420 | 193 | 10 | 2 | 196 | 7 | 11 |

The observer compares resolvable source coordinates at a pinned revision. A repeated coordinate may be useful in a larger window. Unresolved reads, clipped patches and minified content can make overlap a lower bound.

## Blind review cost

The 60 separate judgments used 544,320 input, 234,752 cached, 309,568 input minus cache and 31,943 output tokens. They are excluded from research costs.

## Same-request replay

I replayed every initial `ghGetFileContent` and `ghGetHistoryItem` call from the new sessions on the previous binary with a separate home. Saved cursors belong to one process, so the one cursor request stayed outside this experiment. These 136 initial requests show how much the output changes alone can save. The scored comparison uses the actual host counters above. The [per-action CSV](final-actions.csv) contains 318 actions, their reply sizes and diagnostics, with paired replay costs where comparable. Blank replay fields indicate a different tool or an opaque cursor. Actions are numbered from one within each question.

| Agent | Tool | Comparable calls | Smaller | Previous bytes | Revised bytes | Estimated tokens saved |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Astra | ghGetFileContent | 62 | 8 | 150,406 | 149,141 | 231 |
| Astra | ghGetHistoryItem | 12 | 0 | 44,330 | 44,330 | 0 |
| Sol | ghGetFileContent | 49 | 6 | 224,962 | 223,050 | 372 |
| Sol | ghGetHistoryItem | 11 | 3 | 57,074 | 56,780 | 87 |
| Total | Both | 134 | 17 | 476,772 | 473,301 | 690 |

None of the 134 comparable first replies grew. Total bytes fell 0.73%. With opaque cursor strings replaced by the same marker, estimated o200k_base token counts fell from 140,569 to 139,879. This is a diagnostic estimate, not a billed-token delta. Data comparison reconstructed table records and shared fields and normalized transport metadata. For 13 replies, grouped continuations replaced repeated `readSpans` handles. Their wrapper count was excluded from the evidence comparison. Full walks were tested separately.

Two inputs required a separate check.

- Sol Q28 fit 35 of 41 lines on page one after the change, up from 31. The complete five-row walk took two pages on both builds and 13,378 → 12,917 bytes. Grouping by original query index preserved all 134 distinct numbered lines in order.
- Sol Q30 requested Chromium main. The branch advanced between runs. Both builds returned byte-identical 15,778-byte replies when pinned to the original revision `585f7fbd25c20956570c46837d7ce3414b8c836c`.

### Error review and successful recovery

Both interfaces recorded six failed actions. Seven MCP rows failed across those actions. All sessions answered every question. No exact retries, repeated successful requests with the same result, or compactions occurred. Distinct requests for overlapping lines are still possible.

| Agent and question | What failed | Verified alternative |
| --- | --- | --- |
| Sol Q6 | Guessed repository `expressjs/router` | `artifactSearch` resolved npm `router@2.2.0` to `pillarjs/router` at tag `v2.2.0`, commit `e6d6b60` |
| Sol Q16 | A renamed repository did not contain root `espree.js` | `eslint/js` at `9ac1141` contains `packages/espree/package.json` and `packages/espree/espree.js` with the parse function at line 246 |
| Sol Q26 | Two outdated docs paths and one invalid combination of `view:"symbols"` with `matchString` | Read the migration link in `docs/README.md`. Match text in a content view on the new repository or request symbols separately |
| Sol Q28 | Guessed `agent/conversation.py` | Read `persistence/conversation/messages.py` at the same revision |
| Astra Q30 | Guessed `mojo/docs/README.md` | The other rows and follow-up read supplied `mojo/README.md`, the C++ system README and service docs |

The direct side recorded failures on Astra Q6 and Q21 and Sol Q13, Q24 twice and Q26. These included a malformed search, stale locations and filters returning nonzero exits. Sol Q6 also printed a CLI error inside a successful shell action. No connection or sandbox errors were found. MCP reported 84 warnings, 66 identifying unread block lines. One indexed search on Q2 explicitly reported partial coverage. A zero-match result does not prove absence beyond that scope.

No automatic retry was added for a missing path, and invalid selections still fail. Substituting a guessed file, another branch or a different view without an explicit request would change what the evidence proves.

## What actually changed the evidence cost

**A missing export.** Sol requested a 21,000-character budget and every line containing `export` alongside the target identifier on Q2. That call alone returned 20,827 bytes. A narrower live check on the same commit used 96 bytes to list the source tree, 642 for the package export map, compiler source root and re-export checks, and 627 to search all three source files for `quantum` and `superposition`. This 1,365-byte sequence checks the negative claim. It excludes repository discovery and does not reproduce the broad export listing. Index misses alone cannot establish absence.

**Overlapping selections.** On Q21, Sol's four file calls returned 41,113 bytes and repeated 132 source lines. Astra asked for compact lines 382–686 and then 638–690. The first page reached 638. Direct comparison found only one identical numbered line across those two replies. Automatically subtracting requested ranges from subsequent reads would have lost evidence. Preserve the default budget, follow a cursor for the remainder and group known spans at one revision. The observer excludes compact text, so this comparison of delivered lines is separate from its totals.

**Review threads and patch filtering.** Q25 concerns human feedback on Axios PR 10644. Reading every inline comment returned 9,812 bytes in two pages. The human-only selection returned all four human comments in 1,884 bytes with a disclosure about six bot comments. Filtering the patch and the thread with one `matchString` in one query lost the separate request to restore the heading emoji. In that probe the server correctly disclosed one excluded human comment. Use two independent queries in the same batch to keep the filter on the patch only. The following live call returned all four human comments and both decisive hunks in 4,001 bytes. It intentionally omits other patch lines and automated comments.

```json
{
  "queries": [
    {
      "owner": "axios", "repo": "axios", "operation": "pullRequest", "number": 10644,
      "sections": ["reviewComments"], "reviewPath": "README.md", "bots": false
    },
    {
      "owner": "axios", "repo": "axios", "operation": "pullRequest", "number": 10644,
      "sections": ["patches"], "include": ["README.md"],
      "matchString": ["HTTP/2", "httpVersion", "HTTP2"], "regexEngine": "literal",
      "contextLines": {"before": 1, "after": 1}
    }
  ]
}
```

These follow-up probes are separate from all researcher and judge totals.

## Controlled response checks

The comparison binary for these replays was `7c5341d9823a`, the local build immediately before this change. The older [agent benchmark](research.md) used a different pin. Numbers below count UTF-8 bytes of compact MCP text across display pages. They do not include agent reasoning. The seven default input schemas matched after removing descriptions. The startup instructions were identical. Serializing the combined discovery object grew from 18,742 to 18,758 bytes, or 4,664 to 4,671 estimated o200k_base tokens. No budget increased.

| Identical input | Previous | Revised | What was checked |
| --- | ---: | ---: | --- |
| Three empty literal reads of sindresorhus/is at default ref | 1,201 | 827 | Three source results, three per-file outline queries, one distinct follow-up text search |
| Same selectors pinned to e9c026c | 751 | 627 | Exact paths, scope and line totals |
| p-limit index.js lines 19, 47 and 63 at a8a6fbe | 739 | 394 | Four saved reads became one batch. Initial lines and unread spans unchanged |
| Axios PR 10644, human review and patch as separate queries | 5,410 | 5,270 | One shared header, same review evidence and patch |
| Same PR with review and patch in a single query | 5,179 | 5,179 | No second header to remove |
| All ten inline comments from that PR | 9,812 | 9,812 | Two complete display pages, including bot text |
| Three missing Zustand directories | 703 | 703 | Same three errors and parent recovery |
| Indexed absence on sindresorhus/is | 401 | 401 | Partial coverage and tree suggestion preserved |
| Package resolution for @sindresorhus/is 8.1.0 | 290 | 290 | Registry identity and source revision preserved |

For a separate p-limit read, QA recovered the original 109 distinct source lines in two messages instead of four. Forced pagination yielded the same 98 continuation lines after the initial 11. Multiple rows in a saved read can share the initiating query index. Consume them in order. To inspect just one gap use its exact ranges at the same commit.

With `ghGetHistoryItem`, ask for `bots:false` only when the task concerns human discussions. It retains needed bot parents and discloses the filter. Leaving it out intentionally returns automation messages too. In the Axios case, switching this selector on the earlier build reduced a mixed request from 12,709 to 5,404 characters. That difference comes from asking a different question and is excluded from the identical-input savings.

## Tool-by-tool checks on the frozen build

The earlier build passed 1,279 checks. The first full run on the revised binary had two failed checks on one cold Rust hover. The hover text arrived, but only one interface reported diagnostics as unavailable. Repeating the entire suite on the same SHA-256 passed all 1,279 checks with zero unverified checks and 332 recorded responses. The cause of the transient diagnostic status was not established. The counts below are from that complete repeat. Each build used a private environment. In the structural fixture one file had a different modification timestamp from its peers, so the revised run printed four individual timestamps instead of sharing one. That accounts for the 52-character difference. All other tools returned the same aggregate size on these fixtures.

The CLI and MCP cases cover 14 native tools. Graph build and query are CLI checks. The surface, security and release rows are cross-tool checks. Classification used a stand-in provider. Live research used the default seven remote tools only. The frozen binary remained the same for all four researchers. Concurrent graph work changed the shared tree after the pin, so later workspace gates describe the working tree.

The workspace gate run passed 11,569 Rust tests in the main runner and 602 isolated tests, 2,199 core tests, 277 config tests, 74 MCP tests and both cross-platform checks. The separate graph package passed 585 tests on rerun. After the pin, lint-only graph cleanup removed a redundant borrow and a lint suppression and fixed test punctuation. Focused runs passed 33 Scala tests, four engine graph tests and 12 Java tests. The first Java check ran against an older graph contract during other edits. The retry passed after regeneration. Those edits do not affect GitHub tool behavior. Clippy passed with its existing baseline.

The full offline tier ran against both builds with the same cases. Counts of checks include requested errors and recovery paths. Page starts and cursors refer to the tool that answered, even when a workflow started on another tool. An omitted count means that the tool was outside the pagination observer.

| Tool or surface | Cases | Checks | Failed | Unverified |
| --- | ---: | ---: | ---: | ---: |
| localSearch | 3 | 41 | 0 | 0 |
| localFetch | 6 | 172 | 0 | 0 |
| structureSearch | 5 | 68 | 0 | 0 |
| lspSearch | 4 | 95 | 0 | 0 |
| surface | 3 | 167 | 0 | 0 |
| clasify | 1 | 28 | 0 | 0 |
| graph | 6 | 85 | 0 | 0 |
| security | 1 | 211 | 0 | 0 |
| ghSearchRepo | 3 | 33 | 0 | 0 |
| artifactSearch | 3 | 36 | 0 | 0 |
| ghSearchCode | 3 | 30 | 0 | 0 |
| ghStructure | 2 | 17 | 0 | 0 |
| ghGetFileContent | 2 | 87 | 0 | 0 |
| ghSearchHistory | 4 | 50 | 0 | 0 |
| ghGetHistoryItem | 3 | 67 | 0 | 0 |
| securityCheck | 4 | 44 | 0 | 0 |
| ghCloneRepo | 1 | 15 | 0 | 0 |
| releases | 7 | 33 | 0 | 0 |

### Display pages and reply volume

Whole-walk counts use recorded reply sizes in UTF-16 units across successful and refusal fixtures. They include dynamic metadata and cursors. They are workload-specific, not model token counts.

| Tool | Default starts | Default paged | Explicit starts | Cursor calls | Previous chars | Revised chars |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| localSearch | 16 | 2 | 2 | 8 | 70,036 | 70,036 |
| localFetch | 31 | 6 | 5 | 56 | 175,752 | 175,752 |
| structureSearch | 23 | 1 | 3 | 5 | 50,174 | 50,226 |
| lspSearch | 32 | 1 | 1 | 8 | 40,296 | 40,296 |
| clasify | 8 | 1 | 0 | 1 | 41,071 | 41,071 |
| graphBuild | 7 | 0 | 0 | 0 | 4,063 | 4,063 |
| graphQuery | 33 | 1 | 1 | 4 | 42,682 | 42,682 |
| ghSearchRepo | 5 | 2 | 1 | 4 | 11,040 | 11,040 |
| ghSearchCode | 6 | 3 | 0 | 6 | 21,540 | 21,540 |
| ghStructure | 8 | 1 | 0 | 3 | 3,921 | 3,921 |
| ghGetFileContent | 17 | 1 | 5 | 29 | 99,737 | 99,737 |
| ghSearchHistory | 13 | 9 | 0 | 6 | 17,427 | 17,427 |
| ghGetHistoryItem | 12 | 2 | 3 | 20 | 146,438 | 146,438 |
| artifactSearch | 19 | 8 | 1 | 4 | 14,390 | 14,390 |
| ghCloneRepo | 2 | 0 | 0 | 0 | 1,365 | 1,365 |
| securityCheck | 12 | 1 | 0 | 6 | 53,792 | 53,792 |

## Q26 supplementary source checks for the 2026-12-21 run

At [pmndrs/zustand main, e76346b](https://github.com/pmndrs/zustand/tree/e76346b36c1e29e4de747996748fda3b22cda6d9/docs), the entire `docs/` directory contains only `README.md` and `bear.jpg`, with no section directories. [docs/README.md line 3](https://github.com/pmndrs/zustand/blob/e76346b36c1e29e4de747996748fda3b22cda6d9/docs/README.md#L3) directs readers to `zustandjs/zustand-website`. Commit e76346b (#3611, 2026-12-02) moved documentation after the original source checks at 5d66d53. The in-repository paths in those checks apply to that earlier revision.

At [zustandjs/zustand-website main, cb539cf](https://github.com/zustandjs/zustand-website/tree/cb539cf8a8414eb6b328a85c71f6bb346c71f0eb/docs), `docs/` contains `en/` and `public/`. The English content root `docs/en/` has `learn/`, `reference/`, `_nav.json` and `index.md`. [docs/en/_nav.json lines 3–10](https://github.com/zustandjs/zustand-website/blob/cb539cf8a8414eb6b328a85c71f6bb346c71f0eb/docs/en/_nav.json#L3-L10) names Learn and Reference. Learn contains getting-started and guides. Reference contains apis, hooks, integrations, middlewares, migrations and previous-versions.

[docs/en/reference/apis/create.md lines 1–11](https://github.com/zustandjs/zustand-website/blob/cb539cf8a8414eb6b328a85c71f6bb346c71f0eb/docs/en/reference/apis/create.md#L1-L11) documents the core `create` API. A case-insensitive literal search across all 560 lines returned zero matches for middleware, persist, immer, devtools, redux, combine or subscribeWithSelector.

[docs/en/reference/index.md lines 23–32](https://github.com/zustandjs/zustand-website/blob/cb539cf8a8414eb6b328a85c71f6bb346c71f0eb/docs/en/reference/index.md#L23-L32) lists six middleware functions. Under [docs/en/reference/middlewares/](https://github.com/zustandjs/zustand-website/tree/cb539cf8a8414eb6b328a85c71f6bb346c71f0eb/docs/en/reference/middlewares), line 2 of each file confirms its title. The files are `persist.md`, `devtools.md`, `redux.md`, `immer.md`, `combine.md` and `subscribe-with-selector.md` (title `subscribeWithSelector`). The integrations at lines 38–39 of the reference index are additional guides for persist and immer.
