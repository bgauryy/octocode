# v20 final build against `gh` and v19: one pass each

The last comparison of the 12-05 work. Every arm ran fresh on Claude Code 2.1.336 in one window, with nothing else
using the GitHub quota, and every prompt ended with the same sentence asking for the full answer in the last
message. One pass; one pass varies by about ±10% in tokens and about ±0.3 in quality (v19 scored 9.47 and 9.75 on
the same questions two hours apart).

The v20 build is `20.0.0+92775355`, a release build (native SHA-256 `e94ebe7a…2b8b`): the
[same-version round's](../20.0.0-2026-12-05-v20-same-host/README.md) build plus one row grammar, one path rule,
the instruction rewrite, smaller reply rows, the `clasify` scoring changes and the engine fixes.

## Result

| 34 GitHub questions | v20 | `gh` CLI |
|---|---:|---:|
| Quality | **9.76** | 9.47 |
| Quality without Q4, where the `gh` session ended without an answer | 9.75 | 9.76 |
| Facts right / missing / wrong or unsupported | 268 / 13 / 1 | 260 / 22 / 0 |
| Sessions that ended without an answer | **0** | 1 |
| Sessions with a rate-limited call | **0** | 3 |
| Cost | $4.28 | $4.47 |
| New input tokens | 630,436 | 652,444 |
| Reply characters | 1,078,330 | 1,196,100 |
| Output tokens | **141,506** | 160,363 |
| Tool calls (failed) | **216 (1)** | 402 (15) |
| Model calls | **168** | 198 |
| Time, all sessions | 1,258 s | 1,246 s |

Cost ratio v20 / `gh`: 0.978 (95% interval 0.905 to 1.056); new input 0.987 (0.889 to 1.098): no difference. Output
0.895 (0.838 to 0.963). Blind verdicts: v20 won 1 (Q4), tied 33, lost 0. The two agents are level in quality and
cost; v20 needs about half the tool calls, and its calls do not fail or hit rate limits.

| 68 questions | v20 | v19 (19.1.0) |
|---|---:|---:|
| Quality | **9.88** | 9.75 |
| Facts right / missing / wrong or unsupported | 312 / 11 / 2 | 312 / 12 / 1 |
| Sessions that ended without an answer | 0 | 0 |
| Cost | **$6.91** | $15.06 |
| New input tokens | **940,254** | 2,257,182 |
| Reply characters | **1,506,620** | 4,135,886 |
| Tool calls (failed) | **355 (2)** | 621 (66) |
| Model calls | **303** | 473 |
| Time, all sessions | **2,064 s** | 3,228 s |

Cost ratio v20 / v19: 0.424 (0.375 to 0.477); v20 cost less on all 68 questions. New input 0.381 (0.334 to 0.432).
Blind verdicts: v20 won 1, tied 67, lost 0.

| By set | Quality, v20 vs v19 | Cost, v20 vs v19 | Tool calls (failed), v20 vs v19 |
|---|---|---|---|
| 30 GitHub questions | 9.77 vs 9.60 | **$4.09** vs $6.26 | 204 (0) vs 224 (3) |
| 30 questions on disk | 10.00 vs 9.90 | **$1.77** vs $5.88 | 98 (1) vs 283 (52) |
| 4 GitHub workflows | 9.75 vs 9.75 | **$0.34** vs $0.78 | 19 (0) vs 31 (0) |
| 4 workflows on disk | 10.00 vs 9.75 | **$0.71** vs $2.13 | 34 (1) vs 83 (11) |

## What the final build changed, and what it did not

Session tokens did not move against the same-version round's build: on the 30 GitHub questions of the v19 round
v20's replies were 973,113 characters then and 973,309 now, and on the 30 disk questions 316,059 and 317,999. File
content is most of a session, and the instruction rewrite did not change how much agents read. What changed is
measured outside the sessions:

| Check | Result |
|---|---|
| Replay of 339 stored agent calls, previous build against this one | 327 the same, 10 where live GitHub data moved, 0 that lost evidence; reply characters 2,796,018 → 2,645,984 (-5.4%) |
| Per tool on that replay | lspSearch -37.3%, ghCloneRepo -30.3%, ghSearchHistory -23.6%, structureSearch -18.5%, ghSearchRepo -9.5%, localSearch -3.4%; file reads under 1% |
| End-to-end suite, CLI and MCP, every page walked | 35 cases, 226 checks, 0 failed (integrated build); local tier 150 checks, 0 failed (release build) |
| Release gates | 16 of 16, the end-to-end local tier now among them |
| Sessions without an answer | 0 of 102 v20 sessions (2 of 102 in the two earlier same-version rounds) |

Defects fixed on the way: a path copied from a listing failed in the next call; repository descriptions over about
7,550 characters were cut without saying so; a listing cut by size or time stated its window's row count as the
total; a mistyped cursor was answered as "restart" with nothing to restart; a language server started in sessions
that never asked for one.

## Limits

| Limit | Effect |
|---|---|
| One pass | Differences under about 10% in tokens and 0.3 in quality are noise |
| A no-answer session decides the quality gap to `gh` | Without Q4 the two are level (9.75 and 9.76) |
| The `gh` arm shares the token and the quota | Three of its sessions met a rate limit; v20 paces its own calls and had none |
| Questions Octocode is developed against | As in the earlier rounds |

## Setup

| | |
|---|---|
| Manifests | [`gh`](../../../harness/rounds/20.0.0-2026-12-05-final-gh.json), [v19](../../../harness/rounds/20.0.0-2026-12-05-final-v19.json) |
| Runner / judge | `claude-sonnet-5-5` / `claude-opus-5-5`, blind, both answer orders |
| Raw records | `~/octocode-bench-20261202/campaign-final-gh/`, `campaign-final-v19/` |
