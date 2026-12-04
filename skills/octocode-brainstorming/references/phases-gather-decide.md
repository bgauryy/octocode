Load for steps 6–9 of deep or delegated research: gathering with workers, combining and deepening, checking and deciding. Steps 2–5, checkpoints and recovery are in [phases](phases.md).

# Brainstorming phases: gather, combine, check and decide

## Gather: leads, then findings

Step 6. Delegate only independent groups whose answers can change the decision, each with the [gatherer brief](brief-gatherer.md#gatherer-brief), its plan rows and its own ledger path `<run>/ledgers/<worker>.jsonl`. Small scopes and a fast model suit gathering; you keep judgment. Keep keys out of briefs. A gatherer copies each deciding quote from `read-page.mjs` into its [ledger](claim-ledger.md) with `decides` set to the claim id, and runs `verify-claims.mjs` on that ledger. The orchestrator owns deciding-file downloads and their provenance: [verification and assets](verification.md#when-a-deciding-source-is-a-file).

## Combine and deepen

Step 7. Rerun [verify-claims.mjs](../scripts/verify-claims.mjs) on each source ledger before counting it: `node <skill-folder>/scripts/verify-claims.mjs --ledger <run>/ledgers/<worker>.jsonl --out <run>/ledgers/<worker>.verified.jsonl` (`--reuse` on reruns; [verification](verification.md#run-the-verifier)). Join with `research-tree.mjs --plan <run>/plan.jsonl --verified <run>/ledgers/<worker>.verified.jsonl`, one `--verified` per ledger; POC results also pass the matching `--previous-plan` snapshot. Its `deepen` includes missing, invalid, conflicting and unresolved verdicts regardless of source balance. Follow each reason/action using the [validation loop](poc-loop.md), not another source round by default. Map `unplanned` rows to a claim or report their unchecked relevance.

## Check

Evaluate each empirical test against its [locked protocol](hypothesis-testing.md#test-and-update): assumptions, controls, uncertainty and all rivals' predictions. Store its result and raw artifact path in the [protocol record](protocol-record.md); source-ledger verification and `decidingClaims` cover quotes, while `research-tree.mjs` also checks POC recording consistency. Review scientific adequacy and the artifact yourself. Check formal proof obligations directly; use the [protocol menu](proof-protocols.md) to select the standard.

Step 8. Apply every [validated-source check](verification.md#validated-sources) to each deciding row. Run the [contradiction pass](proof-bar.md#challenge-and-corroborate) on every deciding claim, judging it against its supporting and disconfirming rows. Mark the status on its ledger rows (`decides`, `direction`, `claimStatus`) and rerun the verifier on all ledgers (repeated `--ledger`, no `--out`, `--reuse` a [concatenated verified copy](verification.md#run-the-verifier) so no page is fetched twice): its `decidingClaims` gives each claim's support, refutation, sources and conflicting statuses. Dispatch an [independent critic](briefs.md#critic-brief) when its check can change the decision. Debate only when the [settling-test gate](judging.md#debate-when-and-how) holds. Verify new evidence before it counts.

## Decide

Return the [proof or evidence case](proof-protocols.md#deliver-the-proof-or-evidence-case) when the user asks to prove a claim. Name surviving rivals and invalid/unrun tests. A decision can be justified before its mechanism is uniquely identified; state both conclusions separately.

Step 9. Build the option table from verified source evidence and reviewed POC results; compare the same criteria one at a time. Apply the [bias and claim checks](judging.md#checks-for-critics-and-the-judge), close each claim with its verdict and [recompose](critical-thinking.md#decompose-then-recompose) the sub-answers. Give [confidence](proof-bar.md#calibrated-confidence), the smallest next action and the check that could change the choice. Stop when the decision is sufficiently supported or a named boundary prevents further useful checks; a stalled unresolved claim remains unresolved.
