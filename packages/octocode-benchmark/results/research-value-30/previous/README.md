# First full comparison, before the catalog correction

20 December 2026 · [Final round and methods](../README.md) · [Researchers](answers.txt) · [Turn metrics](agents.csv) · [Actions](actions.csv) · [Requests](requests.csv) · [Blind explanations](verdicts.txt)

**The two models traded off different measures.** On Astra, MCP led on quality and depth but took 17 extra model requests. On Sol it used 15.4% less input after cache and 20.0% less time, with lower scores and six fewer answers fully supported by both judges.

All four researchers completed 30 turns. This pin passed the end-to-end suite. A broader schema check found a disabled option still mentioned in the depth description. The [final comparison](../README.md) used a rebuilt pin and reversed the order of launching each pair. Keep these samples separate. Both reports reference the same earlier control sessions.

- MCP 20.4.0+cdf2abef, SHA-256 `b79474476f922b3ef2659b05b39553f311a5d976e68b2abd347c096d1efc630e`.
- Astra launched gh first, Sol launched MCP first. Question order was Q1–Q30.
- The [pilot sessions](pilots.csv) on the Vue thread used three total calls across two candidate sessions versus seven in the two controls. The same pilots asked for three Vitest ranges. Neither candidate grouped them.
- On Astra, Q26 accounted for 1,926 of the net 1,965 extra input tokens after cache. Following moved docs cost more and improved quality by 2.5 points. Q25 lost 1.5 points because the cited patch established the end state without showing the requested replacement.
- On Sol, Q13 lost three quality points for an omitted requested fact. Q22 exposed a gap in the source checks. A follow-up GitHub comparison confirmed [a446b39](https://github.com/axios/axios/commit/a446b39b19c8b570214a4158520c5ddd5b020366) was in range, and the changed lines matched the file patch. The answer skipped two lines of context after the hunk header. The original grades remain visible.
- Q26 produced nine missing-path results across both MCP agents. On Sol the other two error rows were an empty match string and a compare request using a PR-only section. Astra’s other two misses were guessed source paths. No exact successful call was repeated with identical evidence.

| Agent | Quality / 10 | Depth / 5 | Both judges support / 30 | Total s | Median s | p95 s |
|---|---:|---:|---:|---:|---:|---:|
| Astra gh | 9.233 | 4.167 | 8 | 805.63 | 25.16 | 45.73 |
| Astra MCP | 9.450 | 4.283 | 8 | 833.95 | 23.55 | 56.39 |
| Sol gh | 9.733 | 4.500 | 15 | 903.43 | 27.95 | 59.79 |
| Sol MCP | 9.433 | 4.150 | 9 | 722.88 | 23.16 | 40.12 |

| Agent | Input | Cached input | Input minus cache | Output | First call cache hit / input |
|---|---:|---:|---:|---:|---:|
| Astra gh | 3,967,530 | 3,887,442 | 80,088 | 27,287 | 0 / 7,706 |
| Astra MCP | 5,013,177 | 4,931,124 | 82,053 | 27,323 | 5,120 / 6,696 |
| Astra control | 4,776,294 | 4,693,555 | 82,739 | 26,644 | 5,120 / 6,694 |
| Sol gh | 8,605,597 | 8,441,943 | 163,654 | 28,092 | 0 / 7,700 |
| Sol MCP | 7,257,073 | 7,118,630 | 138,443 | 24,275 | 3,840 / 6,694 |
| Sol control | 7,469,309 | 7,326,073 | 143,236 | 25,623 | 3,840 / 6,695 |

| Agent | Startup s | Requests | Actions | Failed actions | Empty | Warnings | Partial | Retries | Duplicates |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Astra gh | 1.25 | 98 | 73 | 0 | 0 | 0 | 0 | 0 | 0 |
| Astra MCP | 3.25 | 115 | 85 | 4 | 8 | 27 | 0 | 0 | 0 |
| Sol gh | 1.32 | 109 | 84 | 2 | 4 | 0 | 0 | 0 | 0 |
| Sol MCP | 2.09 | 100 | 76 | 7 | 2 | 17 | 0 | 0 | 0 |

### Where the difference comes from

| MCP vs gh | Input minus cache | Output | Time | First requests Δ | Later requests Δ | Requests Δ | Input minus cache Δ vs control |
|---|---:|---:|---:|---:|---:|---:|---:|
| Astra | +2.5% | +0.1% | +3.5% | -5,622 | +7,587 | +17 | -686 |
| Sol | -15.4% | -13.6% | -20.0% | -5,660 | -19,551 | -9 | -4,793 |

All differences are MCP minus the comparison arm. First and later request columns count input minus cache. [Paired differences](deltas.csv) show where gains and losses occurred. The two earlier MCP controls were separate runs on the original binary. Their timing and provider cache state differed.

### Judge disagreement and links

| Agent | Astra judge | Sol judge | Split support | Valid line ranges | File only | Other or unresolved |
|---|---:|---:|---:|---:|---:|---:|
| Astra gh | 9.37 / 4.57 / 22 | 9.10 / 3.77 / 8 | 14 | 161 | 14 | 0 |
| Astra MCP | 9.67 / 4.80 / 24 | 9.23 / 3.77 / 8 | 16 | 166 | 13 | 0 |
| Sol gh | 9.80 / 4.90 / 26 | 9.67 / 4.10 / 15 | 11 | 177 | 4 | 0 |
| Sol MCP | 9.53 / 4.53 / 23 | 9.33 / 3.77 / 9 | 14 | 171 | 3 | 0 |

Each judge cell gives mean quality, mean depth and the count of fully supported answers. Split support counts questions where only one judge considered the answer fully supported. Link counts use distinct GitHub blob URLs within an answer.

The 120 [judgments](grades.csv) used 1,091,898 input, 441,856 cached input, 33,966 output tokens separately from research.

### Cost sensitivity

| MCP cost per jointly supported answer vs gh | Free cache reads | 1% rate | 10% rate |
|---|---:|---:|---:|
| Astra | +1.0% | +4.9% | +17.6% |
| Sol | +42.4% | +42.0% | +41.0% |

These are scenarios. Each uses (input minus cache + 5 × output + cache rate × cached input) divided by the count both judges supported. It is sensitive to disagreement. No price or bill was measured.

### MCP actions by tool

| Tool | Astra calls | Sol calls | Bytes | Median ms | Error rows | Empty rows | Warnings |
|---|---:|---:|---:|---:|---:|---:|---:|
| ghGetFileContent | 60 | 51 | 391,185 | 421 | 7 | 9 | 38 |
| ghGetHistoryItem | 11 | 10 | 138,759 | 447 | 1 | 0 | 6 |
| ghStructure | 9 | 7 | 9,759 | 513 | 5 | 0 | 0 |
| ghSearchCode | 1 | 3 | 3,240 | 1896 | 0 | 1 | 0 |
| ghSearchRepo | 3 | 3 | 1,049 | 346 | 0 | 0 | 0 |
| ghSearchHistory | 1 | 2 | 4,811 | 1060 | 0 | 0 | 0 |
| artifactSearch | 0 | 0 | 0 | — | 0 | 0 | 0 |

The [tool breakdown](tools.csv) separates models, question counts, selectors and continuations. Rarely used or absent tools have too little evidence for comparative rankings. A tool can return multiple rows in one call.
