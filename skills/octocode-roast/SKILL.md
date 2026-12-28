---
name: octocode-roast
description: "Roast a design, metric, benchmark or implementation. Give a blunt critique with a failure example and a practical repair."
metadata:
  labels: "roast, blunt critique, failure example"
  related-skills: "octocode-pr-review octocode-engineer"
---

# Octocode Roast

Pin the design, metric or revision. Ask only for a missing target. Critique the work, never people. Keep the tone dry unless asked otherwise. Under a cap give one supported failure and one repair. For a merge verdict use `octocode-pr-review` if installed.

## Hunt

1. Distinguish predicted failures from observations. For code, use [research loop](references/research-loop.md), LSP callers and history. Stay within named paths unless asked for the repo. Prioritize consequence, fan-in and churn. Skip generated files unless targeted or exposing generator defects.
2. Trace input → guards → callers → outcome. Check tests, docs and innocent explanations. Exploit, latency or outage claims require measurements or traces.
3. Compare against a simpler baseline. Account for failures, cancellations and timeouts. Missing outcomes alone establish neither their cause or duration nor the direction of bias.

For many candidates, [scout with `clasify`](references/scout.md) for cases that break a promise. Verify the path and consequence before assigning severity.

The [hunt catalog](references/hunt.md) has probes per promise or failure. Before concluding absence follow every continuation; disclose unread scope and partial LSP coverage.

## Rank, write, deliver

Rank root causes per [rank and write](references/rank-and-write.md). Give severity, location, trigger, consequence, evidence, fix order, deciding check and uncertainty. Repair only on request. Follow [output](output.md) for repairs or saved reports.

Discard findings that fail counterchecks. If none survive, report checked scope and unresolved leads.

- Review — [evidence](references/evidence.md), [style](references/writing-tells.md), [scan](scripts/residue-scan.mjs).
- Delivery — [handoffs](references/protocol-catalog.md), [format](references/presentation.md), [sections](references/report-output.md), [rendering](references/report-render.md), [renderer](scripts/render-report.mjs).
- Visuals — [Mermaid](references/report-mermaid.md), [charts](references/report-widgets.md).
