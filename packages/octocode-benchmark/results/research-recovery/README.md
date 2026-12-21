# Octocode MCP vs gh CLI after the recovery fixes

**MCP was faster overall on both models. It missed the combined win.** Astra gained 0.117 in quality and 0.017 in depth but used 14.2% more input after cache. Sol used 5.3% less input after cache and 3.9% less output, with slightly lower quality and depth. Both MCP agents had one fewer answer supported by both judges. Sol’s slowest turns also got worse at p95.

All 120 answers and 120 paired reviews completed. An independent reviewer reconciled 414 request increments, 313 actions, the 240 individual grades and the anonymous assignments. No model reroutes, context compactions or host failures were recorded.

[Implementation and tests](verification.md) · [Question-level differences](deltas.csv) · [Answers](answers.txt) · [Blind reviews](verdicts.txt) · [Package pilot](pilot/README.md) · [Pagination, minification and batching](pagination-minify/README.md) · [Implementation and 30-question rerun](../research-batching/README.md)

## Results by agent

| Agent | Quality / 10 | Depth / 5 | Both support / 30 | Split / 30 | Total s | Median s | p95 s |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Astra gh | 9.383 | 3.867 | 7 | 8 | 798.93 | 24.99 | 52.98 |
| Astra MCP | 9.500 | 3.883 | 6 | 11 | 783.00 | 23.04 | 51.69 |
| Sol gh | 9.550 | 3.833 | 6 | 8 | 852.22 | 27.44 | 45.04 |
| Sol MCP | 9.517 | 3.817 | 5 | 9 | 760.64 | 23.31 | 46.95 |

| Agent | Input | Cached | Input minus cache | Output | Opening cached / input |
| --- | ---: | ---: | ---: | ---: | ---: |
| Astra gh | 3,905,602 | 3,828,887 | 76,715 | 27,025 | 0 / 7,702 |
| Astra MCP | 5,055,995 | 4,968,401 | 87,594 | 27,364 | 5,120 / 6,693 |
| Sol gh | 7,295,846 | 7,146,513 | 149,333 | 26,150 | 0 / 7,692 |
| Sol MCP | 7,209,047 | 7,067,610 | 141,437 | 25,132 | 4,864 / 6,693 |

| Agent | Startup s | Model requests | Actions | Failed actions | Error rows | Empty | Warnings | Partial | Retries | Duplicates |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Astra gh | 0.52 | 100 | 80 | 2 | 2 | 0 | 0 | 0 | 0 | 0 |
| Astra MCP | 2.75 | 108 | 73 | 1 | 1 | 5 | 18 | 1 | 0 | 0 |
| Sol gh | 0.54 | 102 | 83 | 7 | 7 | 0 | 0 | 0 | 0 | 0 |
| Sol MCP | 2.87 | 104 | 77 | 4 | 5 | 8 | 36 | 0 | 0 | 0 |

### MCP relative to direct gh

| Model | Input minus cache | Output | Total time | p95 time | First requests Δ | Later requests Δ |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Astra | +14.2% | +1.3% | -2.0% | -2.4% | -4,833 | +15,712 |
| Sol | -5.3% | -3.9% | -10.7% | +4.2% | -5,694 | -2,202 |

## Evidence and review sensitivity

Each reviewer cell shows mean quality, mean depth and the number of fully supported answers.

| Agent | Astra judge | Sol judge | In range | File only | Other or unresolved |
| --- | ---: | ---: | ---: | ---: | ---: |
| Astra gh | 9.50 / 4.17 / 15 | 9.27 / 3.57 / 7 | 155 | 16 | 0 |
| Astra MCP | 9.67 / 4.30 / 17 | 9.33 / 3.47 / 6 | 171 | 17 | 0 |
| Sol gh | 9.63 / 4.27 / 14 | 9.47 / 3.40 / 6 | 160 | 0 | 0 |
| Sol MCP | 9.67 / 4.23 / 14 | 9.37 / 3.40 / 5 | 162 | 4 | 0 |

The 120 reviews consumed 1,165,845 input tokens, including 544,768 cached, and 37,515 output tokens. None are charged to the research totals.

Each cell counts MCP wins / ties / losses on the 30 paired questions. These counts describe turns in a shared conversation.

| Model | Quality | Depth | Input minus cache | Output | Time |
| --- | ---: | ---: | ---: | ---: | ---: |
| Astra | 4/23/3 | 5/20/5 | 9/0/21 | 11/0/19 | 17/0/13 |
| Sol | 4/21/5 | 6/19/5 | 17/0/13 | 20/1/9 | 21/0/9 |

## What cost time and tokens

The difference came mainly **after the first model request of each turn**. Astra saved 4,833 uncached input tokens across first requests, then spent 15,712 extra on follow-ups. It made seven fewer tool calls but eight more model requests. The two largest readers accounted for 531,944 of 556,973 observed MCP response bytes, or 95.5%. Tool bytes are not model tokens. In comparison, the entire [discovery array](discovery.csv) changed by three estimated tokens from the prior build.

| Default MCP tool | Main calls | Evidence and next improvement |
|---|---:|---|
| ghGetFileContent | 98 | 407,085 bytes. An Axios lookup matched comments throughout a large adapter. The [narrower replay](verification.md#narrowing-a-source-probe) cut the first batch by 74%. Match the import syntax when seeking a dependency. Keep the branch check. |
| ghGetHistoryItem | 22 | 124,859 bytes. On question 13 Astra asked for the PR body and files, then files and patches. Ask for the targeted patch with the relevant issue evidence. Complete review threads still need full pagination. |
| ghStructure | 17 | The recovery suggestions retained revisions in live probes. Four missing-path rows on question 26 across the two file tools show the cost of assuming an old documentation layout. Check the redirect and active directory before guessing. |
| ghSearchHistory | 3 | No invalid projection on this run. Field selection can avoid full bodies. Three calls give little evidence about how reliably agents learned the distinction. |
| ghSearchCode | 4 | One partial response on question 28. Finishing a search is insufficient to prove absence. On question 2 Sol checked the main source file but did not establish the full source set. The independent three-file replay closed that gap. |
| ghSearchRepo | 6 | Small metadata replies. The bank mainly provides known repositories, so it cannot establish an advantage on open-ended discovery. |
| artifactSearch | 0 | The [separate pilot](pilot/README.md) covers three questions on both models. Both MCP researchers used the Biome source paths. Neither used the new directory fallback. |

The two MCP agents had five failed actions containing six missing-target rows on questions 16, 17 and 26. They returned 13 empty results and 54 warnings. Of the warnings, 36 disclosed unread spans around a block. The others included omitted HTML comments, review filters, hit windows, redaction and a repository rename. The observer detected no exact duplicate or retry. Reworded requests still cost tokens. There were eleven multi-range queries, two path-scoped review queries and 34 calls with custom page budgets.

The gh agents had nine nonzero actions. Several were shell filters that returned useful output before a final miss. Two Astra commands on questions 7 and 20 printed 404 errors but exited successfully. Sol gh hit a code-search rate limit on question 26 and recovered. These are included. The comparison excludes extra QA probes.

### Sensitivity checks

- **Cache.** Both gh openers reported zero cached tokens. Dropping the first model request from each session increases Astra’s MCP deficit to 17,008 and reduces Sol’s advantage to 2,033. Dropping all of question 1 instead gives a deficit of 16,246 and a saving of 2,229 respectively. Neither variant changes the direction.
- **Rate limit.** Excluding question 26 leaves Sol MCP 9,639 input tokens cheaper after cache and 91.70 seconds faster across the other turns, with lower mean quality and depth. The provider limit alone does not explain the result.
- **Review evidence.** In the Axios review, Sol MCP cited the lower hunk that documents adapter support. Its reviewer wanted the upper hunk directly correcting the contradiction. The key omitted some lower-hunk text. Four fresh [blind rechecks](recheck.txt) with the complete README patch preserved all support decisions and Sol scores. Only Astra MCP’s depth rose by half a point on that question. The [recheck counters](recheck.csv) and scores stay separate.
- **Value.** If output costs five times uncached input and cache reads are free, estimated cost per jointly supported answer rose 23.6% on Astra and 14.4% on Sol. At a cache read rate of 10% of uncached input the increases were 41.5% and 17.5%. These are illustrative price ratios. A single support decision moves the denominator substantially.

## How to read the comparison

Each cell represents one isolated Codex 0.174.0 headless session at low effort. Same [main revision](https://github.com/bgauryy/octocode/tree/684c17db9cf8479e36c4b26095fb8b74ac34ac1e/packages/octocode-benchmark/questions/github), same 30 unedited questions in numeric order, one turn at a time. Each session had its own thread, working directory, home and tool cache. No prefill and no deliberate delays. The same [research instructions](../../instructions/system.md) applied to both methods. [Direct gh](../../instructions/cli.md) had shell access without MCP. [Octocode](../../instructions/mcp.md) had only the frozen bare MCP server with the default seven tools and no shell. Each model started with the opposite method launched first. See the [harness](../../HARNESS.md#run-two-persistent-agents) and [binary digests](verification.md).

Input includes setup and cache hits. Subtract cached input once. Output is separate. The first request of a session can reuse provider-side prefixes even with a new home. Both methods paid for their actual usage. No adjustment assigns an assumed cache advantage. Startup is counted once in session time. Median and nearest-rank p95 exclude startup and use completed turns. A single session per method cannot establish a stable timing difference. Research, judging, a separate package pilot and engineering tests overlapped on one host. Provider quotas and network delays remain in the results.

Each pair had two new tool-free reviewers, one Astra and one Sol. Assignments were randomized and balanced across 30 pairs per researcher model. The second judge received reversed order. Judges saw the [rubric](../../instructions/judge.md), source checks, question and anonymous answers. They returned explanations with quality out of ten, depth out of five and whether all material claims were present and supported. Each answer’s scores are the means of both judges. Joint support requires both votes. A split means one judge considered the evidence sufficient. The two judgments of an answer are correlated. They are not two independent research sessions.

The main keys received the same additional source context for both sides. Question 21 allows the later LangChain routing. Question 22 includes 46 GitHub file patches from 29 eligible commits under lib/ in the 61-commit [Axios range](https://github.com/axios/axios/compare/v1.18.0...v1.19.0). Question 26 accepts the [Zustand documentation move](https://github.com/pmndrs/zustand/blob/e76346b36c1e29e4de747996748fda3b22cda6d9/docs/README.md). Judges did not see tool logs, session costs or the other judgment. Source checks can be incomplete. A correct interpretation can be weakly cited, and a valid line range need not support the stated claim.

The decision rule from the [previous report](../research-value-30/README.md) requires lower input minus cache, lower total and p95 time, and no loss on quality, depth or joint support for **each** model. A win on every metric also requires higher quality and depth and less output. Raw counters determine the result. Changes in grading guidance, shared provider caches and other work in this checkout prevent attribution of differences between rounds to one patch.

## Audit files

- [Research answers](answers.txt), [review transcript](verdicts.txt), [judge assignments and costs](grades.csv) and [source ranges](links.csv). Link checks cover distinct GitHub blob links per answer in the main and package runs. They do not verify all statements or destinations outside GitHub.
- [Sessions](summary.csv), [turns](agents.csv), [provider requests](requests.csv) and [MCP minus gh differences](deltas.csv). The firstFresh and laterFresh columns split input minus cache between the first request of each turn and its remaining requests. The firstInput and firstCached columns are the actual session opener.
- [Tool totals](tools.csv), [individual actions](actions.csv) and [discovery sizes](discovery.csv). A shell command can run multiple operations and a tool call can batch queries. Action durations overlap. A failed action contains at least one error or a nonzero process exit. A successful pipeline may still print a diagnostic. Empty searches and missing files can be valid evidence.
- [Implementation and QA](verification.md) and [package pilot](pilot/README.md). Both are excluded from the 30-question totals.
