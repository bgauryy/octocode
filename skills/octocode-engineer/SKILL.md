---
name: octocode-engineer
description: "Implement changes in an existing codebase, refactor or remove duplication. Advise on API design, architecture and trade-offs."
metadata:
  labels: "existing codebase, refactor, remove duplication, API design, architecture"
  related-skills: "octocode-debugging octocode-test-plan octocode-pr-review octocode-generate"
---

# Octocode engineer

For advice on unnamed code, use the description alone. Give the smallest viable change and a behavior check. Stop before editing.

For implementation inspect the affected contract and callers. Preserve defaults and errors unless the requested change requires otherwise. Reproduce the gap, change the owner, then check the new behavior and an unaffected case. For cleanup or restructuring use [change discipline](references/change-discipline.md).

When many callers remain, [scout with `clasify`](references/scout.md) for paths that change state. Verify the actual effect and preserve the caller inventory.

## Flows

| Request | Action sequence | Open 1-hop guide |
|---|---|---|
| **Design / choose** | Frame workload and invariants → compare failure paths and costs → verify deciding assumptions. | Matching [domain guide](#domain-guides), [evidence](references/evidence.md) |
| **Restructure / split** | Map ranks (`to_rank <= from_rank`) and pure-core/effect-shell boundaries → migrate in reversible slices; regenerate at the owner. | [Packages & surfaces](references/workspace-and-surfaces.md), [hierarchy](references/repository-layouts.md), [boundaries](references/concepts-boundaries.md) |
| **Review / audit** | Trace contracts and flows; use [hotspot analysis](scripts/hotspots.mjs) when useful → test rival explanations; mark unproven items `candidate`. | [Coupling & smells](references/concepts-coupling.md), [analysis & checks](references/analysis-and-checks.md), [architecture](references/architecture-and-governance.md) |
| **Clean up / debt** | Find candidates ([scan signals](scripts/scan-signals.mjs)) → verify callers and public entry points → remove proven dead code in small batches, replay checks and escalate masked errors. | [Cleanup & debt](references/cleanup-and-debt.md) |

## Domain guides

| Decision area | Open 1-hop guide |
|---|---|
| Lookups, indexes, joins, sorting, top-K, maps | [Data structures](references/data-structures.md) |
| Caches, B-tree/LSM, sketches, partitioning, outbox/idempotency | [Storage & caching](references/storage-and-caching.md) |
| Sync/async, threads, locks, atomics, streaming, throttling | [Concurrency & I/O](references/concurrency-and-io.md) |
| Ownership, allocators, locality, retention, sanitizers/profilers | [Memory & resources](references/memory-and-resources.md) |
| HTTP, SSE/WebSockets, APIs, TLS/DNS/SSRF, pools, cookies/CORS/CSP | [Network & API](references/network-and-api.md) |
| Timeouts/jittered retries, rate limits, Little/USL capacity, STRIDE/authz/crypto, SLOs | [Reliability & security](references/reliability-and-security.md) |

## Result

Preserve concurrent work. Ask only about blockers. For durable output see [saved report](output.md); for HTML use [render-report.mjs](scripts/render-report.mjs). If installed, use `octocode-debugging` for runtime failures or `octocode-rfc-generator` for a formal proposal.

Report the change or decision, trade-off, evidence, checks and gaps. For findings give location, trigger, impact, confidence and repair. Justify removals with verified callers and entry points.

- Review — [style](references/writing-tells.md), [scan](scripts/residue-scan.mjs).
- Delivery — [handoffs](references/protocol-catalog.md), [format](references/presentation.md), [sections](references/report-output.md), [rendering](references/report-render.md).
- Visuals — [Mermaid](references/report-mermaid.md), [charts](references/report-widgets.md).
