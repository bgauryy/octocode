# Octocode v20 vs v19 vs the `gh` CLI: 10 GitHub questions, side by side

On 2026-12-12 the three answered the same 10 questions in turns, once each, with GitHub tools only.

- **Quality: about equal** (9.0, 9.1, 9.1). Against `gh`, v20 lost one question (Q2) and tied nine. Against v19 it won one (Q22),
  lost one (Q2) and tied eight. A win or loss is a gap of 2 or more points in both gradings.
- **vs v19:** v20 cost 0.82× per question, with 47% fewer reply characters.
- **vs the `gh` CLI:** v20 cost **1.23×** per question. `gh` was cheaper on 7 of 10. v20 finished sooner and had fewer failed calls.

One pass over 10 questions shows a direction, not a settled ratio ([METHOD.md](../../../METHOD.md#compare)).
It reverses the [2026-12-10 round](../20.4.0-2026-12-10/COMPARISON.md), where v20 cost 0.96× of `gh`: [why](#why-this-differs-from-2026-12-10).

## Result

| 10 GitHub questions | **v20** (`github` preset, 6 tools) | v19 (4 GitHub tools) | `gh` CLI |
|---|---:|---:|---:|
| Answer quality (0–10) | 9.0 | 9.1 | 9.1 |
| Facts right / missing / wrong / unsupported (74, on 8 questions) | 63 / 9 / 1 / 1 | **66 / 7 / 1 / 0** | 64 / 9 / 1 / 0 |
| Cost | $0.46 | $0.56 | **$0.38** |
| Tool calls (failed) | 40 (2) | **39 (0)** | 46 (9) |
| Model calls | 40 | **36** | 49 |
| Session time, total | **182 s** | 186 s | 216 s |
| Reply characters | 66,165 | 125,427 | **48,747** |
| New input + output tokens | 75,300 | 96,507 | **60,245** |
| Total tokens, with cache re-reads | 651,636 | 783,652 | **372,959** |
| Thinking tokens | 739 | 1,169 | 785 |

| Per question, geometric mean (95% interval) | v20 / `gh` | v20 / v19 |
|---|---:|---:|
| Cost | 1.23 (1.02–1.48), v20 lower on 3 of 10 | 0.82 (0.66–1.03), v20 lower on 7 of 10 |
| New input + output tokens | 1.26 (1.05–1.53) | 0.78 (0.59–1.02) |
| Output tokens | 0.93 (0.77–1.11) | 0.96 (0.84–1.11) |
| Model calls | 0.82 (0.63–1.03) | 1.10 (0.96–1.28) |
| Reply characters | 1.46 (1.02–2.07) | 0.45 (0.26–0.75) |

## Per question

Quality is the mean of the gradings; a question whose first scores differ by 2 or more is graded again in reverse order.

| Question | What it needs | v20 | v19 | `gh` |
|---|---|---:|---:|---:|
| Q2 | Find a repository, prove an absence | 6.5 · **$0.030** | **9.5** · $0.067 | 9 · $0.039 |
| W4 | Filter an organization's repositories | 10 · $0.032 | 10 · $0.041 | 10 · **$0.026** |
| Q26 | Map a documentation folder | 9 · $0.049 | 9 · $0.088 | 9 · **$0.037** |
| Q24 | Every call site of a function | 8 · **$0.036** | 9 · $0.060 | 8 · $0.042 |
| Q6 | Trace code across two repositories | 10 · $0.045 | 9 · $0.061 | 10 · **$0.031** |
| Q13 | An issue and the pull request that fixed it | 10 · **$0.054** | 10 · $0.066 | 10 · $0.066 |
| W3 | The pull request that added an option, and its first release | 9 · $0.049 | 9 · $0.038 | 9 · **$0.026** |
| Q22 | Compare two release tags | 9.5 · $0.058 | 7.5 · $0.043 | 9 · **$0.030** |
| Q25 | One file's patch and review thread | 9 · $0.069 | 9 · **$0.051** | 9 · $0.053 |
| Q3 | What a commit changed, and where that code is now | 9 · $0.034 | 9 · $0.041 | 8 · **$0.027** |

The questions were chosen before the run by the GitHub tools their text calls for, never by earlier scores. Each of
v20's six GitHub tools is needed by at least two.

**What cost v20:** the $0.078 gap to `gh` over the 10 questions, at the prices fitted from the sessions.

| Cause | v20 minus `gh` |
|---|---:|
| Larger replies (35,735 tokens against 24,314) | +$0.046 |
| Cache re-reads, mostly the larger tool definitions (first prompt 13.8k tokens against 5.5k) | +$0.026 |
| Other new input | +$0.020 |
| Shorter output | −$0.014 |

- **Reply size.** `ghGetHistoryItem` wrote 68% of v20's reply characters. On Q22 its comparison listed all 119 changed files and 61 commits (13,054 characters). The `gh` call picked its fields with `--jq` (4,911).
- **Two refused calls**, each a wasted turn: `fields`, a `ghSearchHistory` field, sent to `ghGetHistoryItem`; and a `cursor` sent together with the `queries` it continues.
- **One wrong fact (Q2).** v20's agent read `export default is;` as the whole public surface. The tool's reply was correct; the agent did not look for named exports.

## Why this differs from 2026-12-10

The model behaved differently. The same v20 build answered the same 8 questions on the same Claude Code version
(`2.1.341`) and model name on both days:

| 8 GitHub questions, `github` preset | Cost | Thinking tokens | Output tokens |
|---|---:|---:|---:|
| v20 of 2026-12-10, run on 2026-12-10 | $1.16 | 10,318 | 34,228 |
| The same build, run on 2026-12-12 | $0.48 | 574 | 15,139 |
| This build, run on 2026-12-12 | $0.46 | 424 | 15,163 |

Less thinking made every arm cheaper, and `gh` most: on this round's 10 questions, `gh` fell from $1.08 to $0.38 and v20
from $0.91 to $0.46. Costs from the two days must not be compared with each other.

**Likely cause: the host's default effort.** Neither round set one. The same old build answered one question (Q5) again at
fixed levels: only `xhigh` thinks and costs as 10 December did. One question, one run per level.

| Q5, v20 of 2026-12-10 | Thinking tokens | Cost |
|---|---:|---:|
| 2026-12-10, effort not set | 3,776 | $0.320 |
| 2026-12-12, effort not set | 54 | $0.051 |
| 2026-12-12, `low` | 0 | $0.059 |
| 2026-12-12, `medium` | 35 | $0.086 |
| 2026-12-12, `high` | 253 | $0.113 |
| 2026-12-12, `xhigh` | 3,536 | $0.307 |

## What changed since the 2026-12-10 build

These compare the two v20 builds without a model, so the change above does not touch them.

| | v20 of 2026-12-10 | This build |
|---|---:|---:|
| First-call prompt, 11 tools (12 before the merge) | 23,277 tokens | **21,564** (−7%) |
| First-call prompt, `github` preset | 13,841 tokens | 13,745 (−1%) |
| 325 stored calls replayed: reply characters over all pages | 2,224,656 | 2,232,972 (+0.4%) |
| 325 stored calls replayed: evidence lost | | **0** |

v19 starts at 31,927 tokens with its 8 tools. The replay flags 6 calls; each was checked by hand. Five differ only in a
count of masked values, which the masking fixes changed. One differs in a `(hits 1, 4, 6…)` list that repeated the hit
lines shown below it.

## Setup

| | |
|---|---|
| Builds | `octocode-mcp` `20.4.0+075794c0` with uncommitted changes, release build `d2e0fa99…`; `octocode-mcp@19.1.0`; `gh` 2.96.0 |
| Order | Interleaved: the three arms answer a question one after the other, and the first arm rotates |
| Host, runner, judge | Claude Code `2.1.341`; `claude-sonnet-5-5`; `claude-opus-5-5`, blind |
| Effort | not set: the host's default |
| Limits | One pass, 10 questions, no local code. The machine was short of memory, so session times are indicative. Runner and judge are from one model family |
