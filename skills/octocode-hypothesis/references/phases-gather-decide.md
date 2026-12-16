Use for steps 6–9 when joining evidence from multiple sources, reviewing results or resuming a [saved plan](../output.md#checkpoints).

# Gather, combine, check and decide

## Gather: leads, then findings

Step 6. Delegate only independent groups whose answers can change the decision, each with the [gatherer brief](brief-gatherer.md#gatherer-brief), its plan rows, [reviewed routes](hypothesis-research.md#plan-and-retrieve) and its own ledger path `<run>/ledgers/<worker>.jsonl`. Small scopes and a fast model suit gathering; you keep judgment. Keep keys out of briefs. A gatherer copies each deciding quote from `read-page.mjs` into its [ledger](claim-ledger.md) with `decides` set to the claim id, and runs `verify-claims.mjs` on that ledger. The orchestrator owns deciding-file downloads and their provenance: [verification and assets](source-verification.md#when-a-deciding-source-is-a-file).

## Combine and deepen

For research ideas, compare the closest precedent to the candidate. If the prediction is already established, identify a meaningful extension or label the work a replication. Carry unresolved disagreements and missing conditions into the [next prediction](hypothesis-generation.md#generate-challenge-and-refine). On resume, reuse verified work and select only open checks from the route preview.

Step 7. Rerun [verify-claims.mjs](../scripts/verify-claims.mjs) on each source ledger before counting it: `node <skill-folder>/scripts/verify-claims.mjs --ledger <run>/ledgers/<worker>.jsonl --out <run>/ledgers/<worker>.verified.jsonl` (`--reuse` on reruns; [verification](source-verification.md#run-the-verifier)). Join with `research-tree.mjs --plan <run>/plan.jsonl --verified <run>/ledgers/<worker>.verified.jsonl`, one `--verified` per ledger; POC results also pass the matching `--previous-plan` snapshot. Its `deepen` includes missing, invalid, conflicting and unresolved verdicts regardless of source balance. Follow each reason/action using the [validation loop](poc-loop.md), not another source round by default. Map `unplanned` rows to a claim or report their unchecked relevance.

## Check

Evaluate each empirical test against its [locked protocol](hypothesis-testing.md#test-and-update): assumptions, controls, uncertainty and all rivals' predictions. Store its result and raw artifact path in the [protocol record](protocol-record.md); source-ledger verification and `decidingClaims` cover quotes, while `research-tree.mjs` also checks POC recording consistency. Review scientific adequacy and the artifact yourself. Check formal proof obligations directly; use the [protocol menu](proof-protocols.md) to select the standard.

Step 8. Apply every [validated-source check](source-verification.md#validated-sources) to each deciding row. Run the [contradiction pass](proof-bar.md#challenge-and-corroborate) on every deciding claim, judging it against its supporting and disconfirming rows. Mark the status on its ledger rows (`decides`, `direction`, `claimStatus`) and rerun the verifier on all ledgers (repeated `--ledger`, no `--out`, `--reuse` a [concatenated verified copy](source-verification.md#run-the-verifier) so no page is fetched twice): its `decidingClaims` gives each claim's support, refutation, sources and conflicting statuses. Check the strongest objection against the original protocol. If a separate reviewer is available, ask them to assess the controls and competing explanations before seeing your verdict. Verify new evidence before it counts.

## Decide

Return the [proof or evidence case](proof-protocols.md#deliver-the-proof-or-evidence-case) when the user asks to prove a claim. Name surviving rivals and invalid/unrun tests. A decision can be justified before its mechanism is uniquely identified; state both conclusions separately.

Step 9. Compare observed outcomes with each prediction under the same conditions. Reconcile differences in scope and measurement. Give [confidence](proof-bar.md#calibrated-confidence) and the check that could change the conclusion. A stalled unresolved claim remains unresolved.
