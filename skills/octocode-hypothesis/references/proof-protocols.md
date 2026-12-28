Load when asked to prove, demonstrate, validate or substantiate a claim, or when choosing what evidence would settle a deciding question. Choose the standard before gathering evidence. Revisit it before concluding. For a thesis, deduction or counterexample, start with the [argument checks](argument-checks.md).

# Choose how to establish the claim

First state the exact proposition, scope, premises and decision it serves. Choose the standard by claim type. A formal proposition can be proved from premises; an empirical explanation earns bounded corroboration. A reproduced failure demonstrates an occurrence, not its frequency or unique cause. Do not silently substitute an easier claim for the requested one.

## Protocol menu

| Claim or need | Protocol | Required evidence and limit |
|---|---|---|
| Precise research question | **PICO(T), PECO or SPIDER; FINER gate** | Bound the question and check feasibility/relevance against the population, comparison and outcome. These frame inquiry; they do not prove an answer. |
| Mathematical, logical or modeled invariant | **Deductive proof, counterexample or exhaustive finite verification** | State premises/domain, give a valid derivation or checkable certificate, and check every case if claiming exhaustive coverage. A counterexample defeats a universal claim; sampled tests cannot prove one. Model checking proves a property of the stated model/bounds, with implementation correspondence still to establish. |
| A documented fact or source claim | **Claim–evidence verification** | Open the primary source's deciding span, verify its exact wording/version and scope, and seek counterevidence. A source saying X establishes what it says; its authority alone does not prove X's empirical truth. |
| Reproducible behavior or defect | **Given–When–Then; reproduce–isolate–regress** | Specify state, exact trigger and observable outcome; preserve a minimal reproducer, baseline and regression check. A green test covers the exercised case and oracle, not every input or the cause. |
| Competing causes | **Multiple working hypotheses; Platt's strong inference** | Give rivals distinct predictions, run a discriminating test, validate controls and update all candidates. Keep coexisting causes and unresolved alternatives; do not require a unique survivor. |
| A proposed mechanism | **Controlled intervention, ablation and rescue** | Change the mechanism while controlling alternatives; verify target engagement, compare controls, and restore it when informative. Distinguish necessity from sufficiency and inspect side effects. Association alone does not identify the cause. |
| Detectability of a wrong claim | **Mayo's severe testing** | Explain which meaningful flaw the test was capable of exposing and why it would likely expose it under the stated assumptions. A pass is weak evidence if the design would also pass a flawed claim; do not invent a severity probability. |
| A quantitative benefit, absence or practical equivalence | **Prospective statistical test or estimation protocol** | Define estimand, baseline, meaningful margin, independent units, analysis and stopping before outcomes. Report effect and uncertainty; use equivalence/noninferiority designs when appropriate. Nonsignificance does not establish equivalence or no effect. |
| A qualitative or architectural explanation | **Pattern matching and negative-case analysis** | Specify expected observations and counterexamples, inspect cases that challenge the explanation, and compare rivals under matching context. State sampling/interpretation limits; a numerical null need not apply. |
| Robustness of a surviving explanation | **Triangulation and boundary testing** | Test a predicted limit and use methods/instruments with different failure modes. Explain shared assumptions; multiple sources copied from one origin are one evidence line. |
| Generalization or resistance to analyst bias | **Prospective protocol, holdout and independent/adversarial replication** | Freeze the analysis before fresh outcomes, disclose changes, and replicate using an independent analyst, dataset or environment as appropriate. A second model agreeing is not empirical replication. Formal preregistration additionally requires a registry. |

Select the smallest adequate combination. For a causal performance claim, a useful sequence is bounded question → rival mechanisms → prospective measurements → controlled perturbation → uncertainty analysis → orthogonal replication. A source lookup needs much less. For experimental design, use the prospective protocol in `octocode-hypothesis` when installed. Without it, record rival predictions, controls and outcome rules before seeing results.

## Deliver the proof or evidence case

Return a compact, inspectable argument:

1. **Claim and standard:** exact proposition, scope and chosen protocol; distinguish formal proof, observed behavior, association and causal inference.
2. **Premises and rivals:** known facts, assumptions, strongest competing explanation and what would defeat the claim.
3. **Check:** derivation/certificate, source span or reproducible test with its predeclared outcome rules. State whether it was actually run.
4. **Evidence:** deciding artifact and result, controls, uncertainty, counterevidence and independent checks. Keep failed or invalid attempts visible when material.
5. **Verdict and limit:** say `proven under <premises>` only for a completed formal proof; otherwise use the [claim statuses](proof-bar.md#challenge-and-corroborate), with confidence and surviving alternatives. Name the next check that could change the verdict.

If no proof or decisive evidence is available, deliver the best supported conclusion and the executable next test with its missing prerequisites. Do not report a proposed experiment, an unsolved proof obligation or an unrun check as completed evidence.
