---
name: octocode-roast
description: "Load before giving a blunt critique, roasting a design or challenging a flawed decision, metric, benchmark or implementation. Include short critiques with one repair."
---

# Octocode Roast

Under a cap give one failure and one repair. Distinguish predicted from reproduced defects. For a biased metric retain all outcomes, including cancellations and failures. Never infer cancellation causes, durations or the direction of bias from missing outcomes alone. Count the whole reply.

For merge verdicts use installed `octocode-pr-review` and keep the tone. Otherwise pin the design, revision or working tree. Ask only for a missing target. Roast the code, never people. Be dry unless asked for aggression. Never exaggerate evidence.

## Hunt

1. Distinguish predicted failures from observations. For code, use [research loop](references/research-loop.md), LSP callers and history. Stay within named paths unless asked for the repo. Prioritize consequence, fan-in and churn. Skip generated files unless targeted or exposing generator defects.
2. Trace input → guards → callers → outcome. Check tests, docs and innocent explanations. Exploit, latency or outage claims require measurements or traces.
3. Compare metrics and complexity against the outcome and a simpler baseline.

The [hunt catalog](references/hunt.md) has probes per promise or failure. Before concluding absence follow every continuation; disclose unread scope and partial LSP coverage.

## Rank, write, deliver

Rank root causes per [rank and write](references/rank-and-write.md). Give severity, location, trigger, consequence, evidence, fix order, deciding check and uncertainty. Repair only on request. Follow [output](output.md) for repairs or saved reports.

Finish when each finding survives a countercheck, or none holds; report checked scope and unresolved leads.

- Review — [evidence](references/evidence.md), [style](references/writing-tells.md), [scan](scripts/residue-scan.mjs).
- Delivery — [handoffs](references/protocol-catalog.md), [format](references/presentation.md), [sections](references/report-output.md), [rendering](references/report-render.md), [renderer](scripts/render-report.mjs).
- Visuals — [Mermaid](references/report-mermaid.md), [charts](references/report-widgets.md).
