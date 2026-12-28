# Form, challenge and update hypotheses

## Form competing explanations

For design only, stop at a proposal. If groups share resources or influence each other, [check interference before randomization](interference.md).

For a research gap or novelty claim, start with [hypothesis generation](hypothesis-generation.md). Separate the observation, proposed explanation and proposed action. State what is known, inferred and unknown. Generate enough distinct mechanisms to expose the decision's uncertainty; do not fill a fixed quota. Consider an internal cause, an external/environmental cause and a measurement artifact when plausible, plus no meaningful effect. Keep user and agent ideas labeled by origin.

Do not force causes to be mutually exclusive: contention and allocation can both matter. Record overlap and interactions; build an exclusive branch only where its predictions justify one. A descriptive or predictive hypothesis can be useful without a causal mechanism; label its claim type and limit the conclusion accordingly.

Write each explanation as: **If H holds under assumptions A, then test T should produce prediction P, unlike rival R.** Choose a prediction that can fail. Opposite signs are useful but unnecessary: different magnitudes, distributions or boundary behavior can discriminate too. Evidence all rivals predict is context, not a deciding test.

For each proposed cause, identify two conditions that differ in that factor alone. With two binary factors use all four combinations when feasible. Comparing only A on/B off with A off/B on confounds them. Check the intended state changed and the other stayed fixed. If one intervention necessarily changes both, report the limit. For performance comparisons [isolate transfer and compute costs](resource-costs.md) on matched inputs.

## Record the protocol

Store each hypothesis in its `kind:"hypothesis"` plan row with the [structured protocol](protocol-record.md); keep `claim`, `rival` and `refutedBy` as its compact projection. `research-tree.mjs` validates its declared fields, version history against a prior snapshot, digest-bound POC results and artifact existence. Keep a single editable protocol source in `plan.jsonl`; preserve prior snapshots and link overlapping rivals by id. The ledger's `hypothesis` text is context, not a second protocol.

| Slot | Record before targeted search or new test outcomes |
|---|---|
| Question and scope | Decision, claim type, system/sample, baseline, workload, versions and applicable conditions; link the [bounded question](research-questions.md#research-question). |
| H and mechanism | Falsifiable explanation or predicted relationship; identify the proposed causal path when making a causal claim. |
| Rivals | Strongest alternative, no meaningful effect, plausible artifacts and coexisting causes; state what differs in their predictions. |
| Prediction | If H and its assumptions hold, what observable result should T produce? Give each material rival's prediction for the same test. |
| Variables and measures | Changed/exposed variable, measured outcome, unit of analysis, instrument, baseline and decision-relevant effect threshold with its rationale. Mark unknown quantities as design gaps. |
| Assumptions and controls | Confounders and dependencies; negative control for spurious effects, positive/sensitivity control for detectability, and a check that the intervention reached its target. Explain a control's inapplicability rather than inventing one. |
| Sampling and analysis | Independent units, repetitions, order/randomization or blocking, exclusions, estimator and uncertainty; justify sample size by precision/power or a design-specific criterion. State the statistical null and alternative when appropriate; use explicit counterexamples for qualitative work. |
| Outcome rules | Conditions that contradict H, support it, leave rivals unresolved, or invalidate the test. Define an inconclusive region and stopping rule before looking at outcomes. |
| Provenance and revision | Protocol version, evidence already seen, commands/data/analysis identity and authorization limits. Preserve the prior prediction when revising. |

On the light path, communicate **H; rival; distinguishing check; assumptions; falsifier; result/uncertainty** compactly. A hypothesis still needs the structured protocol before testing; use `kind:"fact"` only for source-checkable facts, not to bypass experiment checks. A missing instrument or baseline means propose the test and name the gap; do not invent a measurement. Use the [POC loop](poc-loop.md) when execution can settle it.

Do not equate a statistical null with "all differences are noise." For a decision requiring benefit greater than margin δ, a suitable formulation is H0: benefit ≤ δ, H1: benefit > δ. Other designs need different nulls. Failure to reject H0 does not establish no effect; equivalence requires its own justified bounds and analysis. A statistical alternative need not be directional unless the question warrants it. Avoid arbitrary effect targets, sample sizes or significance cutoffs.

Lock the protocol before fresh outcomes, not before all background reading. For already-seen results, label the analysis exploratory and use held-out data or a new run for a confirmatory test. Record amendments and why; never overwrite a failed prediction to make it pass. A local saved plan is a prospective protocol, not formal preregistration or a Registered Report. Use a registry only when that additional process is needed.

## Test and update

1. Choose the feasible, authorized test with the greatest decision-relevant separation between rivals for its cost. A lookup establishes a documented fact; an observational comparison establishes an association under its limits. Use causal wording only with a design and assumptions that identify a causal effect; changing code alone does not control confounding.
2. Check instrumentation, controls and intervention fidelity before interpreting the outcome. Keep workload and environment comparable; use independent samples and counterbalance run order when drift or warming matters. If assumptions or controls fail, mark the test invalid and repair the setup; do not retire H on that result.
3. Compare raw outcomes and uncertainty with the locked rules. Report effect size and applicability, not just a p-value, source count or pass/fail. Shared inputs, copied sources, repeated model opinions and repeated runs through one faulty instrument are not independent corroboration.
4. Update each hypothesis: `supported`, `contradicted` or `unresolved` under the [evidence bar](proof-bar.md#challenge-and-corroborate). Record whether a test was unrun, valid or invalid separately from the claim verdict. A verified quotation establishes source fidelity; it does not establish a mechanism. An unfavorable effect can contradict a benefit claim without refuting its proposed mechanism.
5. For a consequential surviving mechanism, seek a test with different failure modes: intervention/ablation, a predicted boundary or stress case, an independent instrument/dataset, or replication in another environment. Distinguish necessity from sufficiency; check intervention side effects. Explain which rival each line rules against and which assumptions remain shared.
6. Split a survivor into sub-hypotheses only when that changes the next test or recommendation. If all candidates fail, reopen the explanation set and check shared assumptions. Stop when evidence suffices for the stated decision, an authority/resource boundary is reached, or no feasible discriminating test remains. Report surviving rivals and the test that could separate them; never force a unique winner.

Read a failed deterministic prediction as **(H and A and T) implies P; not P challenges that conjunction**. Check A and T before attributing failure to H. Noisy predictions need the planned uncertainty analysis; one surprising sample is not deductive falsification. Observing P cannot prove H because a rival can also predict P. Treat survival as bounded corroboration, not certainty.

## Example and method sources

Use the [latency example and methodological sources](hypothesis-example.md) for a worked card or the basis and limits of these procedures.
