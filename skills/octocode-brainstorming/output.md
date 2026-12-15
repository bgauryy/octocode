# Output

<!-- report-contract {"statuses":["Recommended","Open","Rejected"],"required":[],"anyOf":[]} -->

## Response

Before answering, remove unsupported claims about users, constraints, costs or outcomes. If a requested estimate lacks a basis, say what data would support it. Keep hypothetical examples conditional.

Fit the requested length. Keep the decisive evidence or counterexample and remove repetition first. Count headings and bullets too. For ideas only, preserve the user's ideas, state shared constraints once, give distinct options and their trade-offs, then stop. If an estimate is unsupported, say so once. Omit testing plans unless requested.

For a thesis, give the position, supporting reason, strongest objection and revision condition. If people adapt, include a likely response and what would change it.

For a recommendation, lead with the choice and confidence, then the deciding claims, strongest objection and useful next check. Apply the evidence guidance below to claims that the decision depends on.

- Cite deciding claims at the supporting sentence with exact URLs of [validated sources](references/source-verification.md#validated-sources) only. An unvalidated lead appears only as a named gap. Label inference, secondary evidence and unchecked scope.
- Give each deciding claim its [status](references/proof-bar.md#challenge-and-corroborate) (`supported`, `contradicted`, `unresolved`) and say which disconfirming searches it survived. Several claims or options sharing criteria read best as a table: option or claim, origin, status, supporting sources and, in the same row, the sources against it or its limits.
- Include dates, source context and applicability limits when they affect the conclusion. Check numbers, dates and claimed benefits against the evidence.
- Explain [confidence](references/proof-bar.md#calibrated-confidence); never invent probabilities.
- When asked to prove a claim, deliver the [proof or evidence case](references/proof-protocols.md#deliver-the-proof-or-evidence-case): exact claim and standard, premises/rivals, performed check, deciding artifacts, verdict and limit. Separate formal proof from empirical corroboration.
- State the recommendation as plain claims, checked against [writing tells](references/writing-tells.md).
- For a costly or irreversible choice, end with the decision the user must make and the deciding source to check themselves.
- When judging an existing plan or artifact, separate what the evidence says to keep, change and drop.
- When a search vendor failed in a way the user can fix (`keyRejected`, `quotaExceeded`), say so in one line with the `fix` that `search.mjs` printed; omit vendors that worked.
- Include verification counts only when they explain a material evidence gap. No routine roster, state dump or repeated source metadata.
- End with named gaps: claims, methods or sources not researched or not read, so missing evidence is not mistaken for evidence of absence.

A `Sources` list can collect validated references when useful; adjacent citations suffice for a short answer. Formal arguments and reproducible measurements can establish claims without web sources: give their premises or execution artifacts. With no applicable evidence or completed argument, say so and give the gaps instead of a recommendation that looks supported.

## Checkpoints

Keep a recovery note only when interruption or handoff is likely: current question, supported interim answer, deciding evidence paths, unresolved choice and next action. Include option lists or ledger paths only when used. Use the run's existing notes rather than creating a second state record; without one, use `<run>/state.md`.

When to pause or resume work: [recovery table](references/phases.md#understand-and-diverge).

## Think together

Show the user's view, options labeled by origin (user, yours, found), and the question most likely to change the choice. Separate known facts, assumptions and researched evidence.

## Presentation choices

Beyond the comparison table the [response](#response) uses, add a diagram only for structure the text cannot show, and keep a short result in prose. Explain plotted scales and estimates. Follow the [shared format guide](references/report-output.md#choose-the-format) only for the selected format; load specialized syntax on demand.

## Saved report

Keep brief answers in chat. Save on request, project requirement or durable handoff. Use the requested destination or `<workspace>/.octocode/octocode-brainstorming/<YYYY-MM-DD>-<slug>.md` under the project root or working directory.

Write a title, recommendation and supporting evidence; add alternatives, dissent, limits and next action where they carry information. Link ledgers only when they exist. No fixed section order or empty required sections.

A saved report starts with the [shared header](references/report-output.md#report-header) (`status`, `question`): the final contract check, catalog and HTML use it. Ordinary replies need no header. Accepted `status` values: `Recommended`, `Open`, `Rejected`.
[Validate the final report](references/report-output.md#render-and-retrieve). Use [HTML](references/presentation.md#html-delivery) on request or acceptance.
