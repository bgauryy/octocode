# Output

<!-- report-contract {"statuses":["Confirmed","Likely","Refuted","Open"],"required":["Answer","Scope","Evidence","Gaps","Checks"],"anyOf":[]} -->

Use plain text or Markdown with source links.

## Response

BLUF with Claim–evidence: answer and confidence first, then each claim beside its exact source anchor, limits (material coverage gaps), next check only if needed. Add by result kind:

| Result | Adds |
|---|---|
| Decision | verdict, risk, verification |
| Root cause | cause, affected contract, fix, verification |
| Refactor | scope, preserved invariants, changes, and verification commands with exit codes |

## Saved result

Reports: `<workspace>/.octocode/octocode-research/<YYYY-MM-DD>-<slug>.md`; intermediate files in `<workspace>/.octocode/tmp/octocode-research/`. `<workspace>` = repository root, else the current directory, never a folder inside `.octocode/`. A user-named path wins; a scratch folder such as `.octocode/tmp/` does not (save here, link from scratch notes).

## Presentation choices

Separate observed behavior from inference.

| Format | Use when / why |
|---|---|
| `flowchart` / `sequenceDiagram` | Trace a verified dependency path / runtime interaction, with source anchors nearby. |
| `timeline` / `gitGraph` | Explain relevant chronology / branch history supported by repository evidence. |
| Evidence table / `graph` | Compare conflicting sources / inspect a larger relationship network; label unconfirmed edges. |

Use the [shared format guide](references/report-output.md#choose-the-format); load its Mermaid or widget reference only for that syntax.

## Saved report

Save when the result benefits from navigation or later retrieval, such as a diagram, evidence comparison, or several findings. Save every result when the user or project instructions say so; otherwise a concise answer can stay in chat.

Use the [shared header](references/report-output.md#report-header). Accepted `status` values: `Confirmed`, `Likely`, `Refuted`, `Open`.

After the `#` title use `## Answer` (conclusion and confidence), `## Scope` (repositories, refs, paths), `## Evidence` (claim and exact source), `## Gaps` (assumptions and unread or unproven scope) and `## Checks` (runs and results), in order. Add `## Next` for pending work only.

[Validate the final report](references/report-output.md#render-and-retrieve). Use [HTML](references/presentation.md#html-delivery) on request or acceptance.
