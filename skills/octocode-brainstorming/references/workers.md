Load when dispatching any worker (diverger, gatherer, critic, debater or judge): who sees what, what each writes and what you recheck.

# Workers

You are the orchestrator: you frame, plan, pool, judge and decide; workers only generate, gather or check. Each worker gets a brief ([diverger and critic](briefs.md), [gatherer](brief-gatherer.md), [debaters and judge](briefs-debate.md)) and sees nothing else of the conversation.

| Role | Dispatch when | Sees | Writes | You then |
|---|---|---|---|---|
| Diverger | Explore, one per pass that can change the decision | The frame and its own lens, persona or constraint; never another pass | `<run>/passes/<pass>.jsonl` | Pool with `pool-options.mjs`, judge `candidates`, keep origins |
| Gatherer | Check, independent groups of claims | Its claims and sources | `<run>/ledgers/<worker>.jsonl` | Reopen supplied passages or rerun `verify-claims.mjs` on public rows, group by claim ID and apply the [source checks](source-verification.md#validated-sources) |
| Critic | Challenge or recheck, when its check can change the decision | The conclusion and verified ledger, before others' verdicts | Issues with repairs | Verify new evidence before it counts |
| Debaters, judge | Only when the [debate gate](judging.md#debate-when-and-how) holds | The resolution and verified ledger | Cases; a verdict | Recheck a close verdict in reverse order |

- Dispatch workers in fresh contexts containing only their inputs; each commits before reading others' outputs. This isolates first responses but does not remove shared model/source bias. If fresh contexts are unavailable, call the passes separate perspectives, not independent reasoning.
- A worker's rating, ranking, confidence or "verified" is a claim, not a result: count only what you re-verified ([evidence](method-evidence-judging.md#self-evaluation)).
- Consider a different model for a diverger or critic when authorized: pooling across vendors widens options ([evidence](method-evidence.md#independent-passes)); for critics the gain is untested ([evidence](method-evidence-judging.md#model-heterogeneity)).
- Workers never spawn actors, edit another worker's file or see keys. A worker that returns nothing usable gets one re-brief naming the gap; after that its claims are named gaps.
