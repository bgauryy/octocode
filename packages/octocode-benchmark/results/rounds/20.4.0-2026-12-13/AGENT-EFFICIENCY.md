# GitHub research against lean gh

Octocode needed fewer tool calls in this three-question pilot. It spent more tokens. The blind judges found one better-supported answer and two ties against lean gh. The sample is too small to claim a general lead.

## Blind pilot

Three independent Astra 6.3 agents answered the same three questions. One used lean gh, one the control, one the candidate. Each arm used one session across the three questions. Octocode agents saw the GitHub MCP instructions and tool definitions and used native JSON. The gh agent used the [lean brief](../../../briefs/arms/gh-lean.md). Each question had a separate blind [judge](../../../briefs/judge.md) with randomized answer labels. A new judge repeated each difference of two or more points in reverse order. Both repeated decisions held. One-point differences count as ties.

| Task | gh score | Control | Candidate | Deciding evidence |
|---|---:|---:|---:|---|
| A. Trace Axios HTTP redirects into follow-redirects | 9 | 10 | 10 | All traced the response exit and retry. Both Octocode answers also identified the relative-host fallback. |
| B. Verify ripgrep's no-files diagnostic at 14.1.1 | 8 | 10 | 10 | Both Octocode answers checked the macro, conditional stderr output and the rg prefix. The gh answer verified only the argument and correctly bounded its claim. |
| C. Give Vite PR 24422 paths, line deltas, base and head with citations | 10 | 8 | 10 | All reported correct totals. The control omitted requested line references. The gh answer cited contextual hunk ranges and the candidate cited exact changes. |

Evidence was checked against [Axios](https://github.com/axios/axios/blob/26fd9fd43a0c8690341a4254abcd60649c27e9c2/lib/adapters/http.js#L1240-L1269), [follow-redirects](https://github.com/follow-redirects/follow-redirects/blob/0130c9ab9296132408319cf53b5e6bd47c055510/index.js#L409-L519), [ripgrep](https://github.com/BurntSushi/ripgrep/blob/4649aa9700619f94cf9c66876e9549d83420e16c/crates/core/messages.rs#L42-L87) and the [Vite comparison](https://github.com/vitejs/vite/compare/b021d811b97b565993924d8711a1162926ad4d52...b440264baf96092cccaf3f01d92ec7f864982949).

### What the agents spent

Each cell gives calls and request plus reply tokens. The measurement counts the gh command or Octocode tool name and compact arguments, plus the captured tool output, using o200k_base. It excludes schemas, host wrappers, model reasoning, final answers, prompt cache and billing. Some answers cover more than others. Compare resource use on equal-quality tasks first.

| Task | Lean gh | Control | Candidate |
|---|---:|---:|---:|
| A | 9 / 3,435 | 4 / 6,939 | 3 / 8,241 |
| B | 2 / 293 | 5 / 1,640 | 5 / 2,381 |
| C | 3 / 773 | 1 / 420 | 2 / 2,389 |
| All | 14 / 4,501 | 10 / 8,999 | 10 / 13,011 |

Even across A and C, the two tied answers against gh, the candidate spent 10,630 versus 4,208 tokens. A large batch can make several expensive reads in one turn. A requested a symbol outline and wide ranges. C fetched the patch after already retrieving the hunk headers. The subsequent guidance distinguishes path and count questions from requests for ranges and exact changed lines. These scores belong to the tested candidate before that follow-up. They are independent of the manual CLI comparison below.

## Manual CLI check

We repeated [Q1–Q7](GH-LEAN.md#reproduce-the-comparison) with Vite PRs 24424, 24423 and 24422. We retained the original gh projections for unchanged facts and refreshed the PR list. Both native arms include the cache timestamp and the actual continuation token where present. The two title cursors can tokenize differently.

| Reply tokens | Control | Candidate | Lean gh |
|---|---:|---:|---:|
| Branch and license | 13 | 13 | 4 |
| Search paths | 89 | 89 | 56 |
| Alternative paths | 131 | 131 | 78 |
| Pinned implementation | 310 | 310 | 271 |
| Sibling entries | 98 | 98 | 39 |
| Three PR titles | 115 | 98 | 44 |
| File inventory | 172 | 119 | 74 |
| All replies | 928 | 858 | 566 |
| With commands | 1,254 | 1,184 | 1,133 |

The narrow history replies fell from 287 to 217 tokens. The full sequence still costs 51 more tokens than the cached API commands. Substituting shorter built-ins for Q1, Q6 and Q7 costs about 1,021 total on these answers. The projections differ in revision, continuation and completeness metadata. The cheapest sequence depends on the question. Q2 and Q4 still cost 513 versus 502 using commit-aware gh. A script that selects the right commit and knows the syntax of the target function remains competitive.

## What changed

- PR title and file projections shorten CLI and MCP text. Structured responses retain their established grammar. A new disclosure on a recognized incomplete declaration identifies unread source and offers a pinned follow-up. A parser failure cannot certify completion.
- Across ripgrep and Axios, projected branch and license responses fell from 848 to 414 decoded bytes. Two pages of the selected PR fields per repo fell from 31,247 to 29,591 bytes combined. The same evidence reached the tool. These are transfer savings. Request counts stayed at two and four respectively.
- A cold reader used the offered range to recover lines 51–66 after reading 43–50 of ripgrep main. It identified both the broken-pipe success and the exit code 2. All six first calls were valid. An intentional missing path was excluded from that rate. The reader followed the parent listing to verify it.
- Host applications can select relevant schemas and plan an explicit single-hit block read using the sibling core helpers. The ordinary GitHub preset advertises six tools. Clone depends on enablement. The pilot used the full preset for GitHub without clone. No reduction from deferred discovery is credited to the pilot.

## Limits and reproduction

Control SHA-256 was `bfaea678ae3869d9542d3ddbc7ad2e0ca8010e9dc5bbbede4052da1f2cc41529`. Pilot SHA-256 was `3dfb7fa89182a6454e5159043c9fd7dd101c6332fd710ffb507ac5784ba214c0`. Both identify local macOS arm64 binaries of 20.4.0. The pilot used a maximum of 12 command calls per question and three code searches overall. Repeat the questions with independent researchers, withhold the answers from each other, then check the load-bearing citations at their revisions. Preserve failures and compare costs after grading.

For a release decision, repeat the full [GitHub set](../../../questions/github/README.md) twice with a frozen model and new sessions. Include discovery, model calls, actual input and output usage, cache charges and billed cost. Retain the results above as a diagnostic sample. They do not establish lower cost or better overall quality.

## Follow-up release

The revised native SHA-256 is `48795ffda43a7e75564af3418f6476f2533297252b2849aa69c6da5cfbf63489`. The revisions clarified search scope, PR section selection and recovery. They also covered declarations starting on later pages and stopped a paged compact recovery from requesting lines already owned by the cursor.

A fresh interviewee predicted three first calls before execution. It retrieved all four paths, deltas and both SHAs with `sections:["files"]` in 204 request and reply tokens. For the version asking for hunk ranges it used `sections:["hunks"]` in 289 tokens, including all five hunk headers. A tagged filename lookup with `ghStructure` took 102 tokens. Each needed one call. Hunk ranges include context. Exact changed-line claims still need patch evidence. These narrower questions did not replace any pilot result.

Across 148 fixed cases and 189 MCP calls, only the two targeted history text replies differed after normalizing timestamps, ephemeral paths and cursor IDs. Instructions plus all six GitHub definitions cost 5,946 tokens versus 5,934 on the control. The core helper's initial projection including the deferred index would cost 2,196 for search and read together or 3,073 for history list and detail. These are simulated inputs. A host must actually support discovery to realize any saving.

Four alternating pairs of warm MCP sessions gave 160 timings per workload per arm. OR search with lines measured 2.04 → 2.03 ms median and 2.60 → 2.61 ms p95. Pinned reads measured 0.73 → 0.72 ms median and 1.65 → 1.56 ms p95. The median final worker RSS fell from 89.90 to 88.51 MiB while client RSS rose from 24.25 to 24.48 MiB. A separate four-pair run measured worker lifetime peak physical footprint of 59.42 → 59.12 MiB and client 10.57 → 10.56 MiB. These are different OS counters. No sustained overall memory or speed advantage is established.

The graph package now uses its existing short-name index for file-qualified method lookup. A selected snapshot of 2,405 files and 22,574 symbols supplied 128 unambiguous qualified lookups. Results agreed. Median warm time for the 128 lookups was 76.86 → 0.45 ms across nine alternating pairs. The measurement excludes parsing, loading, index creation, command startup and traversal. The snapshot used 12 selected scopes with partitioned binding and LSP off. Its caller list is partial.

Verification covered 799 offline end-to-end checks with 293 recorded answers and zero live requests in that suite, 1,130 GitHub tool tests, 2,160 core tests and 562 graph tests. The separately authenticated interviews used public GitHub repositories.
