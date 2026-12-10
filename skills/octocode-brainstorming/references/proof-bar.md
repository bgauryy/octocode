Load when challenging a deciding claim, marking it `supported`, `contradicted` or `unresolved`, ranking options, or stating confidence. Use [proof protocols](proof-protocols.md) to select the standard and present the argument.

# Evidence and confidence

## Challenge and corroborate

Try to break every deciding claim before relying on it, the leading option's first.

1. Search against it: failures, limits, critiques, replications and the rival's best case ([query wording](research.md#write-queries)).
2. Validate counterevidence by the same [source rules](verification.md#validated-sources) as support.
3. Mark the claim:

| Status | Bar |
|---|---|
| `supported` | Validated, applicable evidence supports the exact scoped claim after a serious counterevidence check. A documented fact needs its primary deciding span; an empirical prediction needs matching observations and uncertainty; a causal explanation also needs discriminating evidence against material rivals and valid controls. A vendor/advocate needs independent agreement for favorable empirical claims; its own specification or admission of a limit is primary for that narrower fact. Support remains conditional, never empirical proof. |
| `contradicted` | Applicable counterevidence meets the stated refutation rule under valid assumptions and controls. State exactly which claim and conditions it defeats; an invalid setup or noisy outlier does not automatically falsify a mechanism. |
| `unresolved` | Thin, conflicting, inapplicable or unvalidated evidence, no serious counterevidence check, invalid controls, insufficient precision or surviving rivals that the test cannot distinguish. |

- Resolve conflicts by source quality and applicability, never by count or eloquence; report the conflict.
- Report `unresolved` claims as gaps; never round one up. A recommendation resting on one gets `low` confidence or the test that settles it.
- A claim that survived a real attempt to refute it is stronger than one that was only supported; say which attempts were made.
- A disconfirming search with no hits is not a passed experiment. A verified quote proves neither its interpretation nor the proposed mechanism. Distinguish unrun/invalid tests from the claim verdict; apply the [hypothesis outcome rules](hypothesis-testing.md#test-and-update).
- Reserve "proven under the stated premises" for a completed formal argument with checkable steps or a certificate. Keep the ledger's `claimStatus` vocabulary above for source evidence; describe formal proof completion and its premises in the argument itself.

## Your own judgment is not evidence

Your rating of an option, a worker's self-assessment and a critic's agreement are not evidence: without outside feedback, a model's self-correction of reasoning fails and its ranking of its own ideas is unreliable ([evidence](method-evidence-judging.md#self-evaluation)). Rank and revise options by verified ledger rows. A self-review may improve wording; it never settles a claim.

## Calibrated confidence

| Confidence | Evidence required |
|---|---|
| `high` | Every deciding claim meets its relevant evidence standard in matching conditions; material counterevidence is resolved. Empirical causal/general claims need independent, discriminating support with different failure modes, not repeated citations or repeated model agreement. |
| `medium` | Deciding claims have relevant primary support with a material applicability, independence or counterevidence gap. |
| `low` | A deciding claim is `unresolved`: indirect, promotional or thin evidence; unresolved alternatives; or an untested prescription inferred from other findings. |

A recommendation composed from supported parts is still an untested prescription: confidence in its predicted benefit is `low` until tested, even when the premises have strong support. Distinguish that uncertainty from confidence that a reversible test is the right next action. State the claims behind each level and the check that would move it. Never invent probabilities or promise certainty from one surviving hypothesis.
