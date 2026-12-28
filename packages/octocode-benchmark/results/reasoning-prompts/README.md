# Greek logic cues and task decomposition

**Ordinary English tied on both scheduling briefs and covered more of the engineering checklist in one follow-up.** This pilot gives no reason to require Greek wording. It measures the plans produced under each prompt. It cannot tell us what language a model used internally.

| Prompt | Simple schedule | Complex schedule | Engineering follow-up |
|---|---:|---:|---:|
| Ordinary English | 5/5 | 5/5 | 6/10 |
| Ancient Greek logic cues | 5/5 | 5/5 | 4/10 |
| Matched English logic cues | 5/5 | 5/5 | 3/10 |

See the [council retest](council/README.md) for a comparison with the previous skill, matched methods and anonymous engineering plans.

The [matched-label trial](labels/README.md) then compared identical procedures on three fresh engineering briefs with two blind reviewers.

The [repository trial](repository/README.md) measures whether agent-written tests catch regressions in working Octocode code.

## How to repeat the comparison

Use one fresh agent per prefix in [fixture.json](fixture.json), with the same model and settings, no prior conversation, no tools and no feedback. Append a newline and the common task. The ordinary prompt is the baseline. The matched control gives English equivalents of the Greek instructions to separate the effect of adding structure from changing its language.

Each agent answered the two scheduling briefs together. The three [responses](answers.json) were identical. Award one point per brief for each of the following.

1. Exactly the required products.
2. Exactly the immediate dependency sets.
3. All tasks scheduled after their required inputs.
4. Valid worker assignments without worker or lab conflicts.
5. A feasible optimal schedule with the right completion time and deadline verdict.

Run `node packages/octocode-benchmark/results/reasoning-prompts/score.mjs` from the repo root. The checker enumerates start orders and eligible workers to compute the minimum completion times of 5 and 14. It checks an optimal witness and rejects order and capacity violations in an all-at-zero plan. The primary test was whether Greek beat ordinary English on the sum. A tie leaves the hypothesis unresolved.

## Follow-up after the ceiling tie

For the separate [engineering brief and responses](followup.md), use the same prefixes and new agents. The scoring criteria were set before collecting this second set of responses. Each explicitly covered item earns one point. Scores are separate from the scheduling test.

| Check | Ordinary | Greek | Matched |
|---|---:|---:|---:|
| Explicit work dependency or parallelism | 1 | 0 | 0 |
| Deliverable and observable check for every workstream | 0 | 0 | 0 |
| Shared implementation feeding the adapters | 1 | 0 | 0 |
| Separate identities for equal rows | 1 | 1 | 1 |
| Serialized UTF-8 size including continuation | 1 | 1 | 1 |
| Disclosed oversized singleton with forward progress | 1 | 1 | 0 |
| Immutable snapshot or explicit revision rejection | 1 | 1 | 1 |
| Retry returns both the same page and the same next call | 0 | 0 | 0 |
| Walk both interfaces to completion against an independent ordered fixture | 0 | 0 | 0 |
| Exact fit and just over the boundary | 0 | 0 | 0 |

Ordinary English put policy agreement before implementation and made both adapters consume the engine's continuation. Greek specified shared pagination at the adapter layer and advancing past emitted rows, including a proposed oversized singleton. Matched English left progress after an oversized row unspecified. All three mentioned retries, reconstruction and boundaries. None explicitly checked the next call on retry, named an independent fixture or specified both sides of the byte limit.

## Limits

One response per condition per round, using the same default agent model. The follow-up was scored manually with prompt identities visible. Counting “share pagination logic” as engine ownership would give Greek one more point. These small differences could change with another sample or grader. No latency, token savings, general language advantage or before/after skill improvement was measured. For stronger evidence, repeat with fresh instances, held-out briefs, counterbalanced ordering and blind grading.
