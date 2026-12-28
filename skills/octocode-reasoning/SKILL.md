---
name: octocode-reasoning
description: "Check logic, inference and feasibility. Distinguish necessary and sufficient conditions. Break down tasks, build a proof by deduction or contradiction, or find a counterexample."
metadata:
  labels: "logic, inference, necessary and sufficient conditions, proof, deduction, contradiction, counterexample, feasibility"
  related-skills: "octocode-critical-inquiry octocode-hypothesis octocode-consensus"
---

# Octocode Reasoning

Answer routine questions directly. For plan requests, stop before execution.

## Check the premises

State the claim, constraints and success condition. Separate facts from assumptions. Fix scope, units and quantifiers. Verify missing facts or make the answer conditional.

## Test the inference

Use the cheapest decisive calculation, query or test. Open only the relevant guide.

For many unread cases, [scout with `clasify`](references/scout.md) for a possible counterexample. Verify every premise and the violation in the same case. A low score leaves the proof open.

- **Break down work.** Work backward from success. Give each task inputs, output and a pass condition. Order dependencies, identify parallel work and check shared capacity. Verify the combined result independently.
- **Check an implication.** If P implies Q, P suffices for Q and Q is necessary for P. Q alone cannot establish P. An unobserved Q may still be true.
- **Prove or refute.** Seek a case satisfying every premise but violating the conclusion. One refutes a universal claim. Passing examples prove it only if exhaustive.
- **Use contradiction.** Assume the negated conclusion. Show which verified premise it contradicts and why the conflict depends on that assumption. For invariants and reductions see [deduction](references/operators-deduction-and-reduction.md).
- **Distinguish causes.** Find an observation rivals predict differently. For experimental design use `octocode-hypothesis` if installed.
- **Anticipate reactions.** Who benefits by changing behavior? For incentives or transferring a result use [strategy](references/operators-strategy-and-synthesis.md).

## When checking a contract

- Which wrong rule could still pass? Test interacting conditions alone, together and absent. Check the last valid and first invalid values.
- Trace promised state changes through indirect consumers. Verify the report, actual state and a nearby unaffected case. Check whether retries make progress.
- For extensible records, compare promised fields per item, including nested results, evidence, counts and required order. Accept added fields and reject incorrect required values. Compare whole records for fixed schemas.

## State the conclusion

If a check can pass while the goal fails, use independent evidence. Revisit only conclusions affected by failed premises. Stop when the acceptance criteria are met.

Lead with the decision, decisive evidence and limits. If blocked, give a feasible alternative. If the evidence is inconclusive, identify the missing premise or deciding test.

## Optional follow-up

- For a requested team review or persistent disagreement, use [independent checks](references/council.md).
- Only when asked to save or resume a decision, follow the [checkpoint guide](references/memory.md) before using the [local helper](scripts/brain.mjs).
