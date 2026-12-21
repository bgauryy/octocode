# GitHub research comparison

Two headless Codex models answered the same 30 questions with each interface. Each of the four sessions had its own working directory, history, tool process and cache. The default Octocode MCP session had no shell. The direct session used gh, text filters and npm view for registry metadata. No Octocode CLI research was used.

The [benchmark procedure](../../SKILL.md) used bank revision `684c17db9cf8479e36c4b26095fb8b74ac34ac1e` from local main, Q1 through Q30 in order. Host caching stayed enabled. Every question used a new turn in the same conversation with low effort. No explicit prompt priming was used. GitHub evidence was live and may differ from source checks on moving branches. These are single paired runs per model. Sessions ran concurrently on a shared machine during development checks. Latency is descriptive.

The GitHub comparison used frozen host `ab0a2caa0213`, taken before the Rust cleanup. The post-cleanup host `7c5341d9823a` returned the same seven default MCP definitions and startup instructions. That comparison covers discovery only. This run cannot attribute GitHub changes to the later local, advisory and classification refactors.

## Answer and cost results

| Agent | Access | Quality /10 | Depth /5 | Median turn | Total incl. startup | Input | Cached | Input − cached | Output |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Astra 6.3 | gh CLI | 9.13 | 3.57 | 28.25s | 872.6s | 4,302,468 | 4,219,988 | 82,480 | 28,419 |
| Astra 6.3 | Octocode MCP | 9.20 | 3.67 | 27.43s | 882.7s | 5,488,996 | 5,398,927 | 90,069 | 27,976 |
| Sol 6.2 | gh CLI | 9.13 | 3.57 | 25.41s | 818.3s | 7,766,013 | 7,608,886 | 157,127 | 27,587 |
| Sol 6.2 | Octocode MCP | 9.10 | 3.73 | 21.89s | 697.5s | 7,369,828 | 7,231,432 | 138,396 | 25,615 |
| Pooled | gh CLI | 9.13 | 3.57 | 26.73s | 1690.9s | 12,068,481 | 11,828,874 | 239,607 | 56,006 |
| Pooled | Octocode MCP | 9.15 | 3.70 | 24.74s | 1580.2s | 12,858,824 | 12,630,359 | 228,465 | 53,591 |

Pooled time sums agent time across the two models. The medians use individual turns. Startup is included once per session in the total. Each turn’s request counters sum to its usage. Input, cached input and output totals also agree with the host’s final cumulative counters. All attempts and setup stay in the totals. Prompt-cache reuse and provider-response reuse measure different things.

## Paired outcomes

| Measure | MCP better | Tied | gh better | Median MCP minus gh |
| --- | ---: | ---: | ---: | ---: |
| Quality | 11 | 40 | 9 | 0.0 |
| Depth | 12 | 43 | 5 | 0.0 |
| Input − cached | 22 | 0 | 38 | 125.5 |
| Output | 36 | 0 | 24 | -39.5 |
| Time (ms) | 42 | 0 | 18 | -1870.5 |

## Session diagnostics

| Agent | Access | Startup | Model requests | Actions | Actions with errors | Warnings | Partial | Retries | Duplicates | Compactions |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Astra 6.3 | gh CLI | 1.71s | 106 | 120 | 1 | 0 | 0 | 0 | 0 | 0 |
| Astra 6.3 | Octocode MCP | 3.60s | 121 | 93 | 4 | 39 | 1 | 0 | 0 | 0 |
| Sol 6.2 | gh CLI | 1.56s | 110 | 80 | 3 | 0 | 0 | 0 | 0 | 0 |
| Sol 6.2 | Octocode MCP | 3.64s | 105 | 90 | 3 | 38 | 1 | 0 | 0 | 0 |

A shell action can run several pipelines. One MCP action may batch multiple rows. The CSV separates actions with errors from the number of errors across rows. Warnings and partial results reflect the tool’s explicit reporting. A missing file or a shell command that finds no match can be an expected research result. A retry here means the same failed request or its emitted retry. Trying another spelling or revision is a new action.

## Judging

Each pair went in randomized X/Y order to a fresh Sol 6.2 judge with the question, private source checks and [rubric](../../instructions/judge.md). Judges saw no action traces or costs. Scores reflect one reviewer and supplied evidence. A different valid revision can receive less depth credit if the supplied checks cannot verify it. No equivalence or significance claim follows from these means.

Separate judge usage was 543,061 input, 175,360 cached, 367,701 input minus cache and 32,746 output tokens. [Per-question scores and counters](research.csv) include the blind position. The CSV uses gh for the direct arm and v20 for MCP.


## Where the comparison changes

- **Large reads drove the token result.** MCP saved 11,142 input tokens after cache across 60 pairs. Sol Q23 alone saved 14,521 on the Linux `write()` trace (17,105 with gh and 2,584 with MCP). Its quality score fell from 10 to 9. Omitting that one pair reverses the pooled difference to 3,379 more tokens for MCP. All rows remain in the main results. MCP used fewer input tokens after cache in 10 Astra turns and 12 Sol turns.
- **Astra still needs work.** Its MCP session used 7,589 more input tokens after cache, took 10.1 seconds longer overall and was faster in 18 turns. Q25 and Q26 together account for 4,574 of those extra tokens. Sol saved 18,731 tokens and was faster in 24 turns. No individual session isolates startup, caching, tool selection or network variance as a cause.
- **Absence requires scope evidence.** On Q2 both MCP answers scored 7 against 9 for gh. An empty indexed search or a single entry point leaves uncertainty about the rest of the public surface. Enumerate the relevant paths at one revision with `ghStructure`, then search the files with literal `matchString`. State the unchecked scope when the listing or reads are incomplete.
- **Spend tokens on evidence that changes the answer.** On Q25, connecting a reviewer thread with both relevant diff hunks earned Sol 10 for quality and 5 for depth with MCP, versus 7 and 3 with gh. Astra gained one quality point at a cost of 2,756 extra input tokens after cache. Read the relevant thread and hunks before expanding to the whole change. For Q26, verify the documentation path at the chosen revision before assuming a path on a moving branch still exists.

## Tool selection and failure review

| MCP tool | Astra actions | Sol actions | Combined reply bytes |
| --- | ---: | ---: | ---: |
| ghGetFileContent | 58 | 62 | 391,446 |
| ghGetHistoryItem | 16 | 10 | 150,437 |
| ghStructure | 9 | 8 | 9,026 |
| ghSearchCode | 3 | 3 | 9,246 |
| ghSearchHistory | 4 | 2 | 6,828 |
| ghSearchRepo | 3 | 5 | 2,269 |
| artifactSearch | 0 | 0 | 0 |

File and history item reads supplied 95.2% of the recorded MCP bytes. Bytes measure evidence volume, not model input tokens. The benchmark leaves registry discovery untested on MCP. Across 327 query rows the agents used `matchString` 197 times, explicitly selected the literal engine three times and supplied ranges 60 times. Treat the engine as unknown unless recorded or determined by the schema. Keep default pagination. Sol supplied 16 top-level `responseChars` overrides and Astra supplied none.

All eight MCP error rows in seven actions were missing paths or revisions (Q6, Q18, Q26, Q29). Both partial results came from code search (Q2, Q26). Of 77 warnings, 56 identified unread lines in enclosing blocks. Two warned about page budget placement or a budget sent alongside an existing cursor. Follow the emitted cursor unchanged. Expand a block when the omitted lines could affect a conclusion. Other notices included filters, redaction, parser fallback and match diagnostics. The four direct shell failures occurred on Q6, Q24, Q26 and Q28. A shell pipeline and an MCP batch have different failure granularity. Neither side recorded an exact retry or duplicate. All 120 turns produced answers.
