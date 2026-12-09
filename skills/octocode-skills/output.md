# Output

<!-- report-contract {"statuses":["Ready","Needs work"],"required":["Unchecked"],"anyOf":[["Findings","Changes"]]} -->

## Response

Lead with **Ready** or **Needs work** for the checked scope, followed by findings or changes, [evidence](references/evidence.md), checks run, and unchecked areas. Separate structural lint facts, editorial flow judgment, and observed host activation; rate only against stated criteria ([rating axes](references/check-skills.md#1-define-test-prompts-and-rate-agent-flow-quality)).

- **Review / audit:** Order material findings by impact (`location · trigger · impact · smallest repair · deciding check`); assess each skill in a collection separately.
- **Edits / shortening:** Report modified files, validation (`skill-review.mjs` [fields](references/check-skills.md#2-run-structural-command-tell-and-size-checks)), and separate `discovery`, `entry`, and `routedTotal` byte counts (`--sizes`) without claiming unmeasured latency/token wins.
- **Discovery & install:** For discovery, report source URL + ref, path/name, fit, host requirements, license, and risks; for install/sync, report `--dry-run` plan, applied destinations, conflicts, and verification (file existence is not host activation).

## Saved report

Save a separate review only when requested or needed for handoff under `<workspace>/.octocode/octocode-skills/<YYYY-MM-DD>-<slug>.md` (user-named paths win). Use the [shared header](references/report-output.md#report-header), a title, `## Findings` or `## Changes` (labeling `lint`, `editorial`, or `activation` + severity justification), and `## Unchecked`. Accepted `status` values: `Ready`, `Needs work`. For HTML, follow [render commands](references/report-output.md#render-and-retrieve), [presentation](references/presentation.md#html-delivery), and [render-report.mjs](scripts/render-report.mjs).
