# Evidence selection in 30 GitHub questions

**MCP used 7,684 more input tokens after cache and 4,449 fewer output tokens.** It was faster in 38 of 60 matched turns. It lost eight quality judgments and won six. There is no overall win on quality, depth, latency and tokens.

| MCP vs gh | Quality /10 | Depth /5 | Median time | Input − cached | Output |
| --- | --- | --- | --- | --- | --- |
| astra | -0.13 | -0.03 | +7.94% | +7.29% | -7.72% |
| sol | +0.03 | -0.07 | -14.53% | +1.26% | -8.62% |
| both | -0.05 | -0.05 | +0.72% | +3.57% | -8.16% |

## What explains the difference

- **Later requests account for the gap.** The first model request of each turn, summed across turns, saved MCP 3,817 uncached input tokens. Later requests cost 11,501 extra. Astra used 18 more model requests with MCP despite making seven fewer tool calls. The counters include model context, tool replies and cache misses. They cannot isolate the cost of the tool schemas.
- **Two readers returned 559,438 of 584,179 MCP bytes (95.8%).** On Sol Q5 a 29,000-character override with a broad PR path returned 16,231 characters. The turn cost 3,797 extra uncached input tokens and earned a quality point for connecting two scenarios to changed code. On Sol Q2, terms including `export ` and `import ` helped produce a 17,862-character reply. Q2 still lacked complete evidence for an absence claim. Use the exact term first and establish search coverage before widening the read.
- **Quality needs support for each claim.** On Astra Q25 the judge favored the direct answer's quote from the landed change. On Sol Q21 a citation lacked revision support. Verify the final patch separately from a review proposal and pin source citations. The largest Astra input excess was Q13 (+1,560), which also lost two quality points. More text alone did not supply the missing fact.
- **The gap shrank from [17.96%](final-research.md) to 3.57%.** Across runs, MCP fell by 9,602 uncached tokens and gh increased by 18,144. The first-request difference previously favored MCP by 2,539, while later requests cost 37,969 extra. Different model choices, live data, caching and load all changed. The identical-input replay below finds little evidence that smaller responses alone explain this swing.
- **Median and paired times answer different questions.** The pooled median increased by 0.72%, while the median paired change was −1.57 seconds. The sum of the four session durations grouped by arm favors MCP by 7.07%. Those sessions overlapped.

## Failures and incomplete evidence

All 120 turns completed. Eight MCP actions had 12 missing targets across batch rows. Both agents guessed `expressjs/router` on Q6. The repository is `pillarjs/router`. Other misses involved a ref, moved documentation and guessed paths on Q7, Q26 and Q29. Resolve dependencies from manifest or registry metadata, confirm a tag and inspect the current parent directory before batching speculative paths. Neither agent used `artifactSearch`, so its research benefit is unmeasured.

MCP emitted 56 warnings, including 35 about unread parts of declarations. It reported 14 empty results and two partial results, a repository provider limit on Astra Q10 and a code search on Sol Q2. Empty or partial search results cannot establish repository-wide absence. The five failing gh actions occurred on Astra Q24 and Q26 and Sol Q21, Q25 and Q26. Seven CLI text signals are counted separately. Shell exit codes, text signals and structured warnings have different meanings. The [action log](selection-actions.csv) keeps them separate.

## What was measured

On 2026-12-21, four concurrent headless Codex sessions at low effort each answered the [same 30 questions](../../HARNESS.md#run-two-persistent-agents) from main revision `684c17db9cf8479e36c4b26095fb8b74ac34ac1e` in order. Each session kept its own working directory, thread and cache. Both arms used normal prompt caching and shared research instructions. There was no priming turn. The gh arm had gh CLI, shell filters and npm metadata. The MCP arm had only the seven default remote tools over stdio. The harness checked every recorded action's channel and reconciled request, turn and final session token counters. `v20` in the CSV files means Octocode MCP.

Each pair went in random order to a separate blind Sol 6.2 judge with the question, source checks and [rubric](../../instructions/judge.md), including the [private Q26 update](final-research.md#q26-supplementary-source-checks-for-the-2026-12-21-run). Research agents never received the key. One judge per pair, a single ordered session per arm, a judge from one participating model family and a shared machine limit generalization. First and later requests refer to positions within a turn, not independent cold and warm trials.

[Per question](selection-research.csv) · [Per session](selection-sessions.csv) · [Tool checks and commit search](selection-tools.md)

## Replaying requests on frozen builds

| Build | SHA-256 |
| --- | --- |
| Before selection changes | `60d5e2f8c7a6056b98216e0920ccff7d01731cd43b4dc229c908bad8dbb7b8a1` |
| Research sessions | `9ff1c982940032355b9340f25d4cead3dc26ad24533f7a4589b28c533b897e15` |
| Subsequent commit-search changes | `36b70ab60dada2e29ce3c84bb2c49e32ad8b404c4df2c457f620370097209b79` |

The [older-build replay](selection-replay.csv) compared 144 recorded file and history reads. With cursors replaced by a constant, 124 matched exactly. Sixteen more matched after removing timestamps and optional hit indexes. Those 140 replies went from 152,913 to 152,774 estimated tokens, a saving of only 139. Four other cases involved scope indexes, a different page boundary and a moving ref. A separate two-page check on Sol Q28 reconstructed identical ordered rows across all three binaries (212 numbered lines across five queries).

The [commit-search replay](selection-replay-final.csv) covered all 174 recorded non-cursor calls. After cursor normalization, 164 matched exactly, nine more matched after metadata or index normalization and one moving ref differed. Estimates use `o200k_base` over compact JSON. A replay compares individual replies, including first pages where applicable. It excludes two original session-bound cursor calls and makes no completeness claim about unrequested pages. It does not measure model behavior on the later build. The bank never requested the new filtered hunk listing.

## Answer quality and speed

| Agent | Quality /10 | Depth /5 | Median | P95 | Session time |
| --- | --- | --- | --- | --- | --- |
| Astra 6.3 gh | 9.30 | 3.57 | 24.21s | 58.67s | 857.37s |
| Astra 6.3 MCP | 9.17 | 3.53 | 26.13s | 52.47s | 842.11s |
| Sol 6.2 gh | 9.23 | 3.57 | 26.35s | 51.98s | 816.73s |
| Sol 6.2 MCP | 9.27 | 3.50 | 22.52s | 40.05s | 713.59s |
| Both gh | 9.27 | 3.57 | 24.21s | 54.87s | 1674.10s |
| Both MCP | 9.22 | 3.52 | 24.38s | 46.27s | 1555.70s |

## Research tokens

| Agent | Input | Cached | Input − cached | Output | Cache share |
| --- | --- | --- | --- | --- | --- |
| Astra 6.3 gh | 4,073,751 | 3,991,304 | 82,447 | 28,311 | 97.98% |
| Astra 6.3 MCP | 5,076,886 | 4,988,431 | 88,455 | 26,125 | 98.26% |
| Sol 6.2 gh | 7,107,382 | 6,974,466 | 132,916 | 26,243 | 98.13% |
| Sol 6.2 MCP | 6,753,358 | 6,618,766 | 134,592 | 23,980 | 98.01% |
| Both gh | 11,181,133 | 10,965,770 | 215,363 | 54,554 | 98.07% |
| Both MCP | 11,830,244 | 11,607,197 | 223,047 | 50,105 | 98.11% |

## First and later requests

| Agent | First fresh | Later fresh | Requests | Actions | Reply bytes | Compactions |
| --- | --- | --- | --- | --- | --- | --- |
| Astra 6.3 gh | 29,569 | 52,878 | 99 | 97 | 155,431 | 0 |
| Astra 6.3 MCP | 26,912 | 61,543 | 117 | 90 | 282,893 | 0 |
| Sol 6.2 gh | 25,665 | 107,251 | 107 | 94 | 340,723 | 0 |
| Sol 6.2 MCP | 24,505 | 110,087 | 99 | 86 | 301,286 | 0 |
| Both gh | 55,234 | 160,129 | 206 | 191 | 496,154 | 0 |
| Both MCP | 51,417 | 171,630 | 216 | 176 | 584,179 | 0 |

## Diagnostics

| Agent | Failed actions | Errors | Missing | CLI text | Warnings | Empty | Partial | Retries | Repeats | Oversize | Cursors |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Astra 6.3 gh | 2 | 2 | 4 | 6 | 0 | 2 | 0 | 0 | 0 | 0 | 0 |
| Astra 6.3 MCP | 4 | 6 | 6 | 0 | 32 | 4 | 1 | 0 | 2 | 0 | 2 |
| Sol 6.2 gh | 3 | 3 | 1 | 1 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| Sol 6.2 MCP | 4 | 6 | 6 | 0 | 24 | 10 | 1 | 0 | 0 | 0 | 0 |
| Both gh | 5 | 5 | 5 | 7 | 0 | 2 | 0 | 0 | 0 | 0 | 0 |
| Both MCP | 8 | 12 | 12 | 0 | 56 | 14 | 2 | 0 | 2 | 0 | 2 |

| Tool | Astra calls | Sol calls | Bytes | Errors | Missing | Warnings | Empty | Partial | Cursors |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| artifactSearch | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| gh | 94 | 89 | 489,420 | 5 | 5 | 0 | 2 | 0 | 0 |
| gh+npm | 3 | 4 | 6,691 | 0 | 0 | 0 | 0 | 0 | 0 |
| ghGetFileContent | 60 | 53 | 358,624 | 9 | 9 | 45 | 12 | 0 | 1 |
| ghGetHistoryItem | 19 | 14 | 200,814 | 0 | 0 | 10 | 0 | 0 | 1 |
| ghSearchCode | 1 | 2 | 6,197 | 0 | 0 | 0 | 1 | 1 | 0 |
| ghSearchHistory | 2 | 2 | 2,782 | 0 | 0 | 0 | 0 | 0 | 0 |
| ghSearchRepo | 3 | 4 | 2,422 | 1 | 1 | 1 | 0 | 1 | 0 |
| ghStructure | 5 | 11 | 13,340 | 2 | 2 | 0 | 1 | 0 | 0 |
| npm | 0 | 1 | 43 | 0 | 0 | 0 | 0 | 0 | 0 |

## Matched questions

| Model | Metric | MCP better | Tie | gh better | Median MCP − gh |
| --- | --- | --- | --- | --- | --- |
| astra | quality | 3 | 21 | 6 | +0.0 |
| astra | depth | 4 | 21 | 5 | +0.0 |
| astra | wallMs | 16 | 0 | 14 | -204.0 |
| astra | uncached | 10 | 0 | 20 | +102.5 |
| astra | output | 21 | 0 | 9 | -60.5 |
| sol | quality | 3 | 25 | 2 | +0.0 |
| sol | depth | 2 | 24 | 4 | +0.0 |
| sol | wallMs | 22 | 0 | 8 | -3848.0 |
| sol | uncached | 13 | 0 | 17 | +231.0 |
| sol | output | 20 | 0 | 10 | -53.5 |
| both | quality | 6 | 46 | 8 | +0.0 |
| both | depth | 6 | 45 | 9 | +0.0 |
| both | wallMs | 38 | 0 | 22 | -1569.0 |
| both | uncached | 23 | 0 | 37 | +129.5 |
| both | output | 41 | 0 | 19 | -60.5 |

The 60 blind judgments used 541,539 input, 195,840 cached, 345,699 input minus cache and 32,264 output tokens. These counts are separate from the researchers.
