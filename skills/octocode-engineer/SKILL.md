---
name: octocode-engineer
description: "Load this skill before answering questions or giving advice about refactoring, simplifying existing code, removing duplication, implementing changes or choosing APIs. Invoke before searching for code."
---

# Octocode engineer

For advice on unnamed code use the description directly without searching. Suggest the smallest change and a behavior check without editing. Preserve existing defaults and error contracts. Inspect named modules when needed. Under a cap aim for half and count the whole reply.

Choose the simplest viable design and matching flow. For restructuring or cleanup apply [change discipline](references/change-discipline.md); open guides for unresolved choices.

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

Preserve concurrent work and scope; ask only for a fact that changes the choice. For durable output see [saved report](output.md); for HTML use [render-report.mjs](scripts/render-report.mjs). Use `octocode-debugging` for live failures, `octocode-agentic` for agent harnesses, `octocode-brainstorming` for open alternatives, `octocode-hypothesis` for distinguishing experiments, and `octocode-rfc-generator` for formal RFCs.

Lead with the decision and trade-off or removal proof; cite evidence and assumptions. Findings need location, trigger, consequence, confidence and repair or blocker. Include consequential alternatives, checks and gaps.

- Review — [style](references/writing-tells.md), [scan](scripts/residue-scan.mjs).
- Delivery — [handoffs](references/protocol-catalog.md), [format](references/presentation.md), [sections](references/report-output.md), [rendering](references/report-render.md).
- Visuals — [Mermaid](references/report-mermaid.md), [charts](references/report-widgets.md).
