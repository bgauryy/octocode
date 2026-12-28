# Brainstorming phases

Use for separate brainstorming passes, evidence-backed comparisons and recovery. For a small choice, compare options directly.

## Understand and diverge

Steps 1–3. Reuse supplied or known prior work when applicable; use [report discovery](../output.md#saved-report) only when locating a saved result.

- Each perspective takes a lens that can change the decision, under a persona or constraint. Use a fresh worker containing only the shared frame and its assigned lens for isolated first responses; shared model/source biases still remain ([evidence](method-evidence.md#independent-passes)).
- With workers, use the [diverger brief](briefs.md#diverger-brief), writing `<run>/passes/<pass>.jsonl` before sharing other outputs. Without fresh contexts, run separate perspectives and explicitly avoid claiming independence; a single context cannot unsee its earlier ideas.
- For a requested search, try `node <skill-folder>/scripts/search.mjs --query "<the decision in plain words>" --query "alternatives to <the current plan>"`. Treat related searches as leads.
- Pool with `node <skill-folder>/scripts/pool-options.mjs --options <run>/passes/<pass-a>.jsonl --options <run>/passes/<pass-b>.jsonl` (or one `<run>/options.jsonl`). Compare mechanisms and predictions even when wording differs. Give true duplicates a `sameAs`, rerun, drop the infeasible and keep origins. `lastPassAddedNoOptions` is a novelty observation; continue if another relevant perspective could change the decision. Stop at justified decision sufficiency or a named resource/authority boundary.

| Trigger | Action | Why |
|---|---|---|
| Work may be interrupted or handed off | Keep a [checkpoint](../output.md#checkpoints) with the plan, deciding evidence and the next action. | Recovery, not routine reporting. |
| Requested steering, an explicit user stop, or a missing scope, spend or authority decision | Pause the work that depends on it; continue the other authorized work. | Respect the decision boundary. |
| Resume | Reopen the option list and any verified ledgers. Recheck evidence only if identity, applicability or claim changed. | Avoid repeated research. |
| Stopped | Deliver verified interim and what the next phase adds. | Preserve a usable handoff. |

## Compare and challenge

- Test each option against the same constraints. For a combination, check whether the parts can coexist at the requested scale, version and workload.
- For an evidence-backed decision, give each deciding claim an ID. Identify a supporting observation and a counterexample. Check the user's assumptions too.
- Seek the strongest objection first. For a costly choice, [imagine how it failed](judging.md#checks-for-critics-and-the-judge) and check the most consequential causes.
- Gather directly or use the [gatherer brief](brief-gatherer.md). Keep independent groups in separate ledgers. Recheck [quotes](claim-ledger.md) and group the verified rows by claim ID. Resolve conflicting evidence by scope and quality.
- Record any unresolved mechanism separately from the decision. If the user wants an experiment, hand off the claim, constraints and evidence to `octocode-hypothesis` when available. Preserve the original decision criteria.

## Scripts

Run `node <skill-folder>/scripts/<name>.mjs --help` for options. Scripts share the [network guard](../scripts/lib/net-guard.mjs) and [JSON errors](../scripts/lib/fail.mjs).
