Load before validating a hypothesis plan or recording a POC result. `research-tree.mjs --help` owns the complete field contract; this page shows the workflow. Keep the prospective protocol in `plan.jsonl`, not a second editable Markdown card.

# Record and validate a hypothesis

Each plan row requires `kind:"fact"` or `kind:"hypothesis"`. Facts describe source-checkable propositions and keep the existing claim/rival/refutedBy/queries fields. A hypothesis also requires `protocol`; a local POC uses `method:"poc"` and may set `queries:[]`. A literature-based hypothesis uses `method:"source"` and both query directions. Source facts cannot carry a hidden protocol or POC result.

Fill the actual values before testing; these slots are a shape, not a completed protocol:

```json
{
  "version": 1, "method": "poc", "test": "<exact command and fixture>",
  "predictions": {"hypothesis": "<predicted result>", "rival": "<distinguishing result>"},
  "assumptions": ["<conditions needed for this inference>"],
  "controls": {"positive": {"check": "<sensitivity check>"}, "negative": {"check": "<artifact check>"}, "fidelity": {"check": "<target engagement>"}},
  "measures": "<variables, units, baseline, meaningful threshold and rationale>",
  "analysis": "<independent units, sampling/precision and uncertainty method>",
  "stoppingRule": "<predeclared stopping rule>",
  "outcomes": {"supports": "<support rule>", "refutes": "<refutation rule>", "inconclusive": "<uncertain result>", "invalid": "<broken test>"}
}
```

Each control needs a `check` or an explicit `notApplicable` reason. An empty assumptions array explicitly declares none. If essential design inputs are missing, report the gap before execution; do not fill it with invented thresholds or placeholders and call the protocol ready.

From the workspace root, run `node <skill-folder>/scripts/research-tree.mjs --plan <run>/plan.jsonl`. It reads only, never executes `protocol.test`, and returns `protocols[].digest`, execution status and `deepen[].reasons/action`; exit 2 names invalid input at file:line. Exit 0 means structurally valid input, not a settled scientific claim. `sourceCoverage`/`sourceCoverageCounts` describe source rows only; `none` can coexist with a supported POC verdict.

Preserve the validated pre-run plan as `<run>/plan.v1.jsonl` before execution. After a POC, append a `result` to the working row with the printed `protocolDigest`, `status` (`valid`, `invalid`, `inconclusive`), `claimStatus`, `observed`, `evidence` (an existing raw-results file) and `controls` outcomes (`pass`, `fail`, `notApplicable`). Omit `result` for an unrun test. A failed control requires `invalid`; invalid/inconclusive requires `unresolved`.

Validate the result with `node <skill-folder>/scripts/research-tree.mjs --plan <run>/plan.jsonl --previous-plan <run>/plan.v1.jsonl`. A result requires the matching pre-run snapshot; changed prospective content invalidates its digest. Keep old results and their snapshots intact.

To amend a protocol, copy the prior plan, change the prospective fields, increment `version` by one and add `amendment` with the reason and already-seen evidence. Validate against the prior snapshot before fresh runs, then preserve the newly validated pre-run snapshot. Never attach old results to the revised protocol; they remain with the old plan. Query/worker assignment changes alone do not revise the test.

The validator checks required declarations, distinct prediction/outcome text, control/result consistency, version continuity, protocol digests and artifact existence. It cannot prove that differently worded predictions discriminate, controls are adequate, observations are honest or the plan preceded data collection. Review those conditions and inspect the actual artifact before assigning a verdict.
