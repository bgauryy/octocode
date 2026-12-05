# v20 against v19 and `gh`, all arms on one Claude Code version: 68 + 34 questions

Every arm of this round ran on Claude Code 2.1.336 on 2026-12-05, with nothing else using the GitHub quota. It
replaces the comparisons of the [12-04 round](../20.0.0-2026-12-04-v20-swarm/README.md), which set v20 runs on
2.1.335 and 2.1.336 beside `gh` and v19 answers stored from 2.1.334. One pass; one pass varies by about ±10%.

The v20 build is `20.0.0+561738a3` (native SHA-256 `6e9272ae…c042e`): the 12-04 build plus the grep-style line prefix
(`N:` a selected or matched line, `N-` a context line).

## Result

| 68 questions | v20 | v19 (19.1.0) |
|---|---:|---:|
| Quality | **9.91** | 9.47 |
| Facts right / missing / wrong or unsupported | **314 / 11 / 0** | 286 / 36 / 3 |
| Sessions that ended without an answer | **0** | 2 |
| Cost | **$6.76** | $13.76 |
| New input tokens | **942,235** | 2,067,049 |
| Reply characters | **1,525,716** | 3,776,432 |
| Tool calls (failed) | **352 (4)** | 599 (55) |
| Model calls | **301** | 463 |

Cost ratio v20 / v19: 0.455 (95% interval 0.401 to 0.513); new input 0.419 (0.363 to 0.479). Blind verdicts: v20 won 2,
tied 66, lost 0.

| By set | Quality, v20 vs v19 | Cost, v20 vs v19 | Tool calls (failed), v20 vs v19 |
|---|---|---|---|
| 30 GitHub questions | **9.80** vs 8.93 | **$4.00** vs $6.02 | 195 (2) vs 246 (6) |
| 30 questions on disk | **10.00** vs 9.93 | **$1.71** vs $5.22 | 95 (2) vs 253 (42) |
| 4 GitHub workflows | **10.00** vs 9.50 | **$0.35** vs $0.69 | 24 (0) vs 29 (0) |
| 4 workflows on disk | 10.00 vs 10.00 | **$0.71** vs $1.84 | 38 (0) vs 71 (7) |

| 34 GitHub questions | v20 | `gh` CLI |
|---|---:|---:|
| Quality | 9.38 | 9.68 |
| Quality without the one session that ended without an answer (Q11) | 9.66 | 9.67 |
| Facts right / missing / wrong or unsupported | 259 / 22 / 1 | 271 / 11 / 0 |
| Sessions that ended without an answer | 1 | 0 |
| Cost | $3.82 | $3.98 |
| New input tokens | 566,216 | 575,605 |
| Reply characters | 980,653 | 1,069,555 |
| Output tokens | **124,377** | 145,904 |
| Tool calls (failed) | **179 (0)** | 367 (14) |
| Model calls | **160** | 186 |

Cost ratio v20 / `gh`: 0.964 (0.88 to 1.05), new input 1.00 (0.905 to 1.104): no difference. Output 0.847 (0.778 to
0.92). Blind verdicts: 33 tied, 1 lost (Q11). On these questions the two agents are level in quality and cost; v20
needs half the tool calls and none failed.

## The line prefix against the 12-04 build

Both builds on 2.1.336, 68 questions, graded beside the same stored v19 answers.

| | 12-04 build (`a48a6284`) | Line prefix (`6e9272ae`) |
|---|---:|---:|
| Quality | 9.74 | 9.90 |
| Facts right / missing / wrong | 310 / 14 / 1 | 311 / 14 / 0 |
| Cost | $7.17 | **$6.76** |
| New input tokens | 1,037,709 | **942,235** |
| Reply characters | 1,679,016 | **1,525,716** |

A replay of 543 stored agent calls on both builds found 486 the same, 57 where live GitHub search results had moved,
and none that lost evidence. Counted with the model's tokenizer on 20 reply pairs, the prefix saves 5.1% per reply
(1.4% to 10.1%).

## Why the earlier ratios were wrong

| The same v20 build (`beb91289`), instruction and model, 34 GitHub questions | Cost | Output tokens |
|---|---:|---:|
| 2026-12-02, Claude Code 2.1.334 | $1.77 | 61,121 |
| 2026-12-03 evening, Claude Code 2.1.335 | $4.76 | 134,446 |

Agent behavior changed on 2026-12-03 between 11:39 and 17:59 with Claude Code 2.1.335 on both sides: thinking tokens
per session rose about tenfold and output tokens doubled in every arm. The stored `gh` and v19 answers were from
before that change. Ratios across it (v20 at 3.3 times the cost of `gh`; quality 9.84 against 8.38) compare two
periods, not two tools.

Since the same change, some sessions end on one sentence announcing the answer and never write it:

| Sessions without an answer / sessions | Before | After |
|---|---:|---:|
| MCP arms (v20, v19, variants) | 0 / 1,014 | 16 / 712 (2.2%) |
| `gh` and other shell arms | 0 / 170 | 0 / 34 |

The difference between MCP and shell arms is within chance (p = 0.47). All 16 ended a final turn that had no thinking
block; no final turn with one failed (0 of 662).

## Limits

| Limit | Effect |
|---|---|
| One pass | About ±10%; the quality gap to `gh` is one session |
| Nine v20 sessions of the 34-question round were run again | Their first run shared the code-search quota with a replay and 15 searches were refused |
| Stored v19 answers in the line-prefix comparison | They are from before the behavior change; only the two v20 columns of that table are comparable |
| Questions Octocode is developed against | As in the earlier rounds |

## Setup

| | |
|---|---|
| Manifests | [shared tools](../../../harness/rounds/20.0.0-2026-12-05-v19-v20-shared-tools-samehost.json), [`gh`](../../../harness/rounds/20.0.0-2026-12-05-v20-gh-samehost.json) |
| Runner / judge | `claude-sonnet-5-5` / `claude-opus-5-5`, blind, both answer orders |
| Raw records | `~/octocode-bench-20261202/campaign-shared-tools-samehost/`, `campaign-v20-gh-samehost/` |
