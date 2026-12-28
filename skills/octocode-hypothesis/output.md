# Output

<!-- report-contract {"statuses":["Recommended","Open","Rejected"],"required":[],"anyOf":[]} -->

## Response

Before answering, check each number against its original metric, scope and baseline. Remove unsupported attributions. “No control was reported” leaves control use unknown. Treat a proposed control as a future step. Never turn a conditional prediction into an observed result.

Mark unreported differences unknown. In a short reply combine the verdict, reason and decisive check. For example, “No. The groups also differed in age. Compare treatments within each age band.”

Fit the requested length. Keep the decisive evidence or counterexample and remove repetition first. Count headings and bullets too. Use only the applicable guidance below.

Lead with what the proposed test could teach us or what the observed result supports. Keep the user's search limits visible.

- For a deduction, give the assumptions and proof or counterexample. Flag inconsistency or vacuity. State what remains to be checked outside the model.
- For a strategic explanation, compare the predicted response with a nonstrategic rival. Identify shared capacity, spillover and the unit of comparison where relevant.
- For [generation](references/hypothesis-generation.md), name the closest precedent, remaining gap, conditions, mechanism and baseline. Give rival predictions under the same test, a falsifier and what would change the decision. Mark proposals **untested**. State where originality remains unknown.
- For a design, give the intervention, measurements, controls, uncertainty, stopping rule and outcome rules. Name missing inputs and stop before execution.
- For results, compare each prediction with the observation and its [status](references/proof-bar.md#challenge-and-corroborate). Distinguish unrun, invalid and inconclusive tests. Report deviations, surviving rivals, [confidence](references/proof-bar.md#calibrated-confidence) and the cheapest next discriminating check.
- Cite supplied passages or reproducible local artifacts directly. Cite public claims at their [verified source](references/source-verification.md#validated-sources). Include counterevidence, applicability limits and consequential gaps. Explain any actionable provider error with the fix returned by the search script.
- Use plain language and [check the draft](references/writing-tells.md). A formal proof needs explicit premises and a completed argument. Empirical corroboration stays conditional.

## Checkpoints

Keep a recovery note only when interruption or handoff is likely: current question, supported interim answer, deciding evidence paths, unresolved choice and next action. Add hypotheses or ledger paths only when used. Use the run's existing notes rather than creating a second state record; without one, use `<run>/state.md`.

On resume, check the preserved plan version and [rejoin verified evidence](references/phases-gather-decide.md#combine-and-deepen). Continue only the outstanding checks.

## Presentation choices

Use a table when comparing rival predictions. Add a diagram only for structure the text cannot show, and keep a short result in prose. Explain plotted scales and estimates. Follow the [shared format guide](references/report-output.md#choose-the-format) only for the selected format; load specialized syntax on demand.

## Saved report

Keep brief answers in chat. Save on request, project requirement or durable handoff. Use the requested destination or `<workspace>/.octocode/octocode-hypothesis/<YYYY-MM-DD>-<slug>.md` under the project root or working directory.

Give the question, predictions and evidence. State what remains untested and which result would change the decision. Link ledgers only when they exist. No fixed section order or empty required sections.

A saved report starts with the [shared header](references/report-output.md#report-header) (`status`, `question`): the final contract check, catalog and HTML use it. Ordinary replies need no header. Accepted `status` values: `Recommended`, `Open`, `Rejected`.
[Validate the final report](references/report-output.md#render-and-retrieve). Use [HTML](references/presentation.md#html-delivery) on request or acceptance.
