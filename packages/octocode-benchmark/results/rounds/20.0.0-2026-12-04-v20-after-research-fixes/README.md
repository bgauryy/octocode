# v20 after the research fixes, against stored v19 and `gh` answers: 68 + 34 questions

The v20 arm alone was run again, on release build `20.0.0+fc253506` (native SHA-256 `b19abbe4…91ce`), against the stored v19
and `gh` answers of the [third shared-tools run](../20.0.0-2026-12-03-v19-v20-shared-tools-3/README.md) and the
[third `gh` run](../20.0.0-2026-12-03-v20-gh-3/README.md), graded blind again in the same two-answer format.

## Result

v20 answered better than both. Every loss is a session that ended after a progress note ("I'm writing up the answer
now…") without the answer: 6 of 102 v20 sessions, against 3 of 170 sessions of earlier builds on the same host. Cost
against the stored arms is not comparable (see Limits); on the same host this build costs 0.87× the previous build on
the GitHub questions.

| | v20 vs v19, 68 questions | v20 vs `gh`, 34 questions |
|---|---|---|
| Quality, as graded | **9.62** vs 8.69 | **8.71** vs 8.57 |
| Won / tied / lost / unresolved | **21** / 42 / 2 / 3 | **11** / 18 / 4 / 1 |
| Losses | 2, both empty sessions (gh-Q10, wf-W2) | 4, all empty sessions (gh-Q11, Q17, Q21, Q30) |
| Quality without the empty sessions | **9.92** vs 8.67 (66 questions) | **9.87** vs 8.50 (30 questions) |
| Facts right / missing / wrong | **300 / 25 / 0** vs 261 / 50 / 5 | 228 / 54 / **0** vs 226 / 50 / 1 |

| By set (as graded) | v20 | other |
|---|---:|---:|
| 30 GitHub questions vs v19 | **9.50** | 7.83 |
| 30 questions on disk vs v19 | **9.98** | 9.62 |
| 4 GitHub workflows vs v19 | 7.50 | 9.00 (one empty v20 session) |
| 4 workflows on disk vs v19 | **10.00** | 7.88 |
| 30 GitHub questions vs `gh` | **8.57** | 8.45 |
| 4 GitHub workflows vs `gh` | **9.75** | 9.50 |

## Cost on the same host (Claude Code 2.1.335)

| 34 GitHub questions | Cost | Median time | Median input |
|---|---:|---:|---:|
| this build (`b19abbe4`) | **$4.16** | 30.7 s | 95.2k |
| earlier 12-03 build (`b0c122b9`) | $4.46 | 32.2 s | 108.3k |
| previous build, rerun (`beb91289`) | $4.76 | 31.8 s | 96.7k |

On the 68 questions: $7.60 against $7.71 for the earlier 12-03 build. One pass varies by about ±10%.

## Limits

| Limit | Effect |
|---|---|
| Stored v19 and `gh` answers ran on Claude Code 2.1.334; v20 on 2.1.335 | The host update alone raised the previous v20 build's cost 2.7× ([control](../../../harness/rounds/20.0.0-2026-12-03-v20-gh-4-control.json)), so cost and speed against the stored arms are not compared |
| Empty sessions | A session that ends on a progress note is graded 0; the rate (5.9% here, 1.8% earlier today) is one pass and may be host noise |
| One pass, questions Octocode is developed against | As in the earlier rounds |

## Setup

| | |
|---|---|
| Manifests | [shared tools](../../../harness/rounds/20.0.0-2026-12-03-v19-v20-shared-tools-5.json), [`gh`](../../../harness/rounds/20.0.0-2026-12-03-v20-gh-5.json); `bench run --arms v20`, stored arms copied into the new campaign |
| Runner / judge | `claude-sonnet-5-5` / `claude-opus-5-5`, blind, reverse-order regrade on gaps of 2 or more |
| Raw records | `~/octocode-bench-20261202/campaign-shared-tools-5/`, `campaign-v20-gh-5/` |
| Tool ratings of this build | [all tools](../20.0.0-2026-12-03-all-tool-ratings/README.md) |
