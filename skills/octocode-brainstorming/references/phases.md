# Brainstorming phases

Load for deep, delegated or resumable research. The ordinary loop is the steps in `SKILL.md`; this page adds orchestration, checkpoints and recovery to steps 1–5, [gather to decide](phases-gather-decide.md) to steps 6–9, and [workers](workers.md) says who sees what. `<run>` is the run folder `SKILL.md` names.

```mermaid
flowchart TD
  A["Bound question and generate options"] --> B["Choose proof standard; hypotheses and predictions"]
  B --> C["Critique; gather sources or run POC"]
  C --> D["Check controls, rivals and results"]
  D --> E{"Evidence sufficient for decision?"}
  E -->|Yes| F["Report argument, limits and next action"]
  E -->|Actionable gap| B
  E -->|No feasible next check| G["Report unresolved claims and blocker"]
```

## Understand and diverge

Steps 1–3. Reuse supplied or known prior work when applicable; use [report discovery](../output.md#saved-report) only when locating a saved result.

- Each perspective takes a lens that can change the decision, under a persona or constraint. Use a fresh worker containing only the shared frame and its assigned lens for isolated first responses; shared model/source biases still remain ([evidence](method-evidence.md#independent-passes)).
- With workers, use the [diverger brief](briefs.md#diverger-brief), writing `<run>/passes/<pass>.jsonl` before sharing other outputs. Without fresh contexts, run separate perspectives and explicitly avoid claiming independence; a single context cannot unsee its earlier ideas.
- Then one exploratory search for options nobody listed: `node <skill-folder>/scripts/search.mjs --query "<the decision in plain words>" --query "alternatives to <the user's current plan>"`; its `related` searches and questions are leads.
- Pool with `node <skill-folder>/scripts/pool-options.mjs --options <run>/passes/<pass-a>.jsonl --options <run>/passes/<pass-b>.jsonl` (or one `<run>/options.jsonl`). Give true duplicates a `sameAs`, rerun, drop the infeasible and keep origins. `lastPassAddedNoOptions` is a novelty observation; continue if another relevant perspective could change the decision. Stop at justified decision sufficiency or a named resource/authority boundary.

| Trigger | Action | Why |
|---|---|---|
| Work may be interrupted or handed off | Keep a [checkpoint](../output.md#checkpoints) with the plan, deciding evidence and the next action. | Recovery, not routine reporting. |
| Requested steering, an explicit user stop, or a missing scope, spend or authority decision | Pause the work that depends on it; continue the other authorized work. | Respect the decision boundary. |
| Resume | Continue the unfinished phase; rerun `research-tree.mjs --plan <run>/plan.jsonl --verified <run>/ledgers/<worker>.verified.jsonl` (one `--verified` per worker) to see what is open; reopen evidence only if identity, applicability or claim changed. | Avoid repeated research. |
| Stopped | Deliver verified interim and what the next phase adds. | Preserve a usable handoff. |

## Plan and critique

Steps 4–5. The plan is the contract between you and workers: one [plan row](research-questions.md#research-plan) per claim, its kind, rival, falsifier and source queries or local POC. `research-tree.mjs --plan` validates required fields and the [hypothesis protocol record](protocol-record.md), groups workers and reports unresolved actions. Give gatherers claims sharing sources; give a POC owner the complete prospective record. [Merge or drop](research-questions.md#research-question) questions first.

Critique the plan before dispatch, then fix it and rerun the check; a weak rival or a disconfirming query that cannot find counterevidence wastes the whole round:

- Each rival is the strongest one, not a straw man.
- Each disconfirming query could really find failures, limits, critiques or the rival's best case.
- The evidence sought is likelier under the claim than under its rival ([hypotheses](critical-thinking.md#hypotheses-before-targeted-search)).
- A causal/performance test carries its [protocol card](hypothesis-testing.md#record-the-protocol), control checks and inconclusive/invalid outcomes; a source search is not a substitute for missing execution evidence.
- Predictions may overlap; a material surviving rival keeps the mechanism unresolved even when the outcome improves. Check orthogonal methods before claiming broad causal support.
- The user's own assumptions are claims too.
- A costly or irreversible choice adds its [premortem](judging.md#checks-for-critics-and-the-judge) causes as claims.
- A claim nothing could refute is a framing: sharpen or drop it.

## Scripts

Run `node <skill-folder>/scripts/<name>.mjs --help` for options and `node --test '<skill-folder>/scripts/tests/*.test.mjs'` for tests. Scripts share the [network guard](../scripts/lib/net-guard.mjs) and [JSON errors](../scripts/lib/fail.mjs).
