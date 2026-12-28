# Generate hypotheses from a research gap

Use this when the user wants a research direction or asks what is new. A useful result can be a replication, a narrower claim or a reason to drop the idea.

## Locate the gap

Start with the closest observation or prior result. What did it measure, against which baseline, and where does its evidence stop? Look for a disagreement, an unexplained exception, a missing comparison or a condition that could reverse the result. Explain which decision depends on closing that gap.

Try to find someone who already answered the question. Use the [source routes](hypothesis-research.md) to check the mechanism, synonyms and predicted outcome, including failures and null results. Compare conditions and measurements in the closest primary work. Use the existing [claim ledger](claim-ledger.md) for external facts. Respect a supplied-only scope and identify the relevant local evidence.

- **Same claim and conditions.** Credit the precedent. Explain why replication matters or move on.
- **Partial overlap.** Name exactly what changes and why it could change the prediction. A new setting alone may add little.
- **No close match found.** Say where you looked and what was inaccessible. Leave originality unresolved. With no search, state which comparison is missing.

## Generate, challenge and refine

Vary the explanation across mechanisms, boundary conditions and measurement artifacts. Start from the observation, the user’s idea or an anomaly in prior work. Ask what could reconcile conflicting observations, what would happen if a key assumption failed, or which interaction might be hidden by an average. An analogy can suggest a mechanism. Its transfer still needs evidence.

For each serious candidate, state the strongest rival’s prediction explicitly. Use the **same feasible test** for both. Compare their predicted observations side by side. If they agree, change the intervention, measurement or boundary condition. Keep distinct mechanisms visible when the available test cannot separate them. Merge paraphrases only after checking the underlying claim and prediction.

When deciding between candidates, ask which observation could rule out the most consequential rival at the lowest cost. If a test helps choose an action but leaves the explanation open, say so.

Challenge the most fragile assumption against prior work or a counterexample. If it fails, drop the candidate or describe what changed and derive a fresh prediction. Preserve already-seen outcomes as exploratory. When every candidate shares the same weakness, reopen the gap before generating more variants.

For a research proposal, a compact **Hypothesis** section can read “Under [conditions], [mechanism] predicts [observable change] relative to [baseline]. Under the same test, [rival] predicts [different observation]. I would revise the hypothesis if [falsifier].” For descriptive or predictive work, state the relationship without implying causation.

Explain what each outcome would change. Keep feasibility, originality and evidential support separate. A vote or a higher rank cannot settle any of them. For ideas only, label the proposal untested and name missing inputs. Before testing, use the [prospective protocol](protocol-record.md).

## Example

Suppose a benchmark shows that batching speeds up large builds. Repeating the same comparison under a new name adds little. The open question is whether the gain comes from fewer process starts or better reuse of cached inputs.

Cross batching on/off, fresh/persistent workers and cold/warm input caches. Replay the same build in each condition, reset to the assigned state and verify startup counts, cache hits and identical outputs. A “clean build” label alone says nothing conclusive about hit rates. If startup dominates, the batching advantage should shrink with a persistent worker. If input reuse dominates, the advantage should track cache hits even with startup removed. If persistence also changes cache lifetime, separate those effects before interpreting the result. The answer guides whether to invest in worker reuse or cache policy.

## Basis and limits

[Google DeepMind](https://deepmind.google/blog/co-scientist-a-multi-agent-ai-partner-to-accelerate-research/) describes clustering, critique and revision. Its [technical report](https://arxiv.org/html/2502.18864v1) discusses missed prior work and limits of automated ranking. [Si and colleagues](https://arxiv.org/abs/2409.04109) report repetition and self-evaluation problems in NLP ideation. These sources motivate the procedure. Its benefit for Octocode remains unmeasured.
