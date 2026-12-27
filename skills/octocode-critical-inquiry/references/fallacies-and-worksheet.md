Load when auditing external sources or draft reasoning for logical, statistical, Goodhart and second-order traps, or when asked for a formal breakdown.

# Logical Fallacy Guards and Reconstruction Worksheet

## Recurring reasoning, metric and workflow traps

| Failure mode | Signal | Countermeasure |
|---|---|---|
| **Equivocation (semantic drift)** | A key word (`value`, `risk`, `active user`, `resolved`, `latency`) shifts definition or unit across premises or sources. | Pin each load-bearing term to one operational definition and unit in Phase 1. |
| **Goodhart / proxy substitution** | Optimizing or citing an easy proxy (`closed issues`, `lines of code`, `p50`) as proof of the real goal (`durable fixes`, `tail safety`). | Audit where proxy and target diverge; hold quality guardrails constant (`p99`, reopen rate, denominator). |
| **Appeal to authority (*Verecudiam*)** | Accepting a claim from prestige, confident tone, official docs, repeated citations or model priors. | Open primary source lines, raw data or a deterministic reproduction. |
| **Affirming the consequent** | Observing `Q` when `P -> Q` and concluding `P` caused `Q`. | On Causal/Policy routes, list >= 2 rival causes `P2`, `P3` and run a probe where `P` and `P2` disagree. |
| **Vacuous / echoed corroboration** | Claiming `"0 errors"` when trigger `N = 0`, or counting two summaries of one observation as independent proof. | Verify positive trigger counts (`N > 0`) and trace citations back to distinct primary observations. |
| **Second-order / moved-risk blindness** | Local fix improves step 1 while shifting load, retries, cache misses or tail risk onto downstream consumers. | Trace one step past immediate output (consumers, queues, rollback containment) before concluding. |
| **False dichotomy & motte-and-bailey** | Treating two extremes as exhaustive, or retreating from a bold claim (*bailey*) to a truism (*motte*) under critique. | Test scoped/conditional third options and hold the conclusion to the exact scope proved. |

## Formal reconstruction and falsification worksheet

Use internally, or render explicitly when the user asks for a structured audit:

```text
Thesis & route: <claim + Deductive | Causal | Policy>
Operational definitions: <term = measurable construct + denominator + unit>

Premise 1 [EMPIRICAL-VERIFIED / UNVERIFIED-CLAIM]: <observation A + construct/denominator check>
Premise 2 [AXIOM / INDUCTIVE]: <rule or mechanism B>
Premise 3 (Enthymeme — bridge): <unstated condition C required for A + B -> Conclusion>
Premise 4 (Enthymeme — boundary): <unstated condition D that no rival force overrides B>
--------------------------------------------------------------------------------
Candidate Conclusion: <claim, diagnosis or decision>

Falsification & deterministic check:
- Deterministic offload: <script / query / finite table check run instead of prose math>
- Leading H predicts O = <must hold>, forbids F = <cannot hold> (trigger count N > 0)
- Auxiliary setup A_aux: <probe/binary/filter verified clean>
- Witness or rivals (H_alt1, H_alt2) & discriminating check: <counterexample or opposite prediction>
- Second-order / containment & invalidation trigger: <moved risk + observation that reverses verdict>
```

## Calibration and workflow guardrails

- **Keep jargon load-bearing, never decorative.** Surface plain domain language unless formal logic is requested.
- **Separate doing from checking in multi-actor work.** When composed with `octocode-workflows`, brief an independent falsifier with raw inputs and acceptance criteria rather than the author's conclusion.
- **2-strike reset.** Two missed predictions mean a broken framing — re-read raw ground truth and re-decompose.
