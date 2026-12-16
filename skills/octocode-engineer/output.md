# Output

<!-- report-contract {"statuses":["Proposed","Accepted","Done","Partial","Needs work"],"required":["Findings","Decision","Checks"],"anyOf":[]} -->

Lead with the decision, review verdict, or cleanup outcome in the [result form](SKILL.md#result), followed by material trade-offs, deferred candidates, and remaining uncertainty. Answer in chat unless a saved report is requested or required by project instructions.

## Design, review and cleanup answers

- **Design:** Recommend the simplest option that satisfies the workload bound; state the failure mode that flips the choice and its settling check.
- **Architecture / code review:** Order findings by `evidence strength × consequence × actionability` ([claim limits and ranking](references/analysis-and-checks.md#claim-limits-and-ranking)); cite exact `path:line` evidence and name missing checks rather than inventing scores.
- **Cleanup & debt:** Tie every removal or unification to its zero-caller/equivalence proof and replayed check; list deferred items and SBAR blockers (error masking, test gaming, unverified dependencies, credentials) separately under `Findings`.

## Decision record

For consequential changes, record problem, constraints, decision, rationale, alternatives, accepted risks, and acceptance check (plus migration/rollback). Compare options in a table and draw changed boundaries at one C4 level, marking unproven edges `inferred` ([format guide](references/report-output.md#choose-the-format)).

## Saved report

Default report path: `<workspace>/.octocode/octocode-engineer/<YYYY-MM-DD>-<slug>.md` (repository root, else current directory, without nesting `.octocode/`; user-named paths win). Use the [shared header](references/report-output.md#report-header), a title, and `## Findings`, `## Decision`, `## Checks` (`None.` when empty). Accepted `status` values: `Proposed`, `Accepted`, `Done`, `Partial`, `Needs work`. For Markdown validation or requested HTML, follow [rendering and retrieval](references/report-output.md#render-and-retrieve) and [presentation](references/presentation.md#html-delivery).
