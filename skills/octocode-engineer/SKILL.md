---
name: octocode-engineer
description: "Load this skill first when choosing how to implement, restructure or clean up code: package/crate boundaries, folder/file hierarchy, protocol contracts, separation of concerns, APIs, data structures, storage, concurrency, refactors, dead code, duplicate helpers or agent leftovers."
---

# Octocode engineer

Pick the flow that matches the request, start from the simplest viable design, and open only the guides on that route.

## Flows

| Request | Action sequence | Open 1-hop guide |
|---|---|---|
| **Design / choose** (API, structure, storage, concurrency, resilience) | Frame workload + invariant + numeric bound → compare simplest option vs strongest rival across crash, replay, overload, and cancel paths → verify critical-path cost. | Matching [domain guide](#domain-guides), [evidence](references/evidence.md) |
| **Restructure / split** (crates/packages, folders/files, ports, protocols) | Map layer ranks (`to_rank <= from_rank`) and pure-core vs effect-shell boundaries → migrate in reversible vertical slices and regenerate derived files at their owner. | [Packages & surfaces](references/workspace-and-surfaces.md), [hierarchy](references/repository-layouts.md), [boundaries](references/concepts-boundaries.md), [change discipline](references/change-discipline.md) |
| **Review / audit** (architecture, coupling, smells, hotspots, agent slices) | Trace wiring/contracts/flows and rank churn × complexity (`hotspots.mjs`) → test each claim against its rival explanation; keep unproven items `candidate`. | [Coupling & smells](references/concepts-coupling.md), [analysis & checks](references/analysis-and-checks.md), [architecture](references/architecture-and-governance.md) |
| **Clean up / debt** (dead code, duplicates, suppressions, deps, residue) | Scan candidates (`scan-signals.mjs`) → prove zero live callers (`lspSearch` + barrels/exports) → remove in small batches, replay checks, and escalate masked errors in SBAR. | [Cleanup & debt](references/cleanup-and-debt.md), [change discipline](references/change-discipline.md) |

## Domain guides

| Decision area | Open 1-hop guide |
|---|---|
| Lookups, indexes, sorting, joins, top-K, bidirectional maps | [Data structures](references/data-structures.md) |
| Caches, B-tree/LSM storage, sketches, partitioning, outbox/idempotency | [Storage & caching](references/storage-and-caching.md) |
| Sync vs async, threads, locks, atomics, lossless streaming, throttling | [Concurrency & I/O](references/concurrency-and-io.md) |
| Ownership, allocators, cache locality, leak retention slopes, sanitizers/profilers | [Memory & resources](references/memory-and-resources.md) |
| HTTP, SSE/WebSockets, additive APIs, TLS/DNS/SSRF, pools, cookies/CORS/CSP | [Network & API](references/network-and-api.md) |
| Timeouts/jittered retries, rate limits, Little/USL capacity, STRIDE/authz/crypto, SLOs | [Reliability & security](references/reliability-and-security.md) |

## Result

Keep edits within authorized scope, preserve concurrent work, and ask only for a missing fact that flips the choice (for durable output see [saved report](output.md); for HTML run [render-report.mjs](scripts/render-report.mjs)). Use `octocode-debugging` for live failures, `octocode-agentic` for agent harnesses, `octocode-brainstorming` for web options, and `octocode-rfc-generator` for formal RFCs.

```text
Decision: <option or cleanup outcome> because <deciding trade-off or absence/equivalence proof>
Evidence: <path:line or measurement>, marked measured, documented, or assumed
Alternatives: <strongest rival or deferred item>; <what would flip or settle it>
Findings: <location> · <trigger → consequence> · <repair, removal, or SBAR blocker> · confirmed or candidate
Checks: <command or measurement → result>; gaps: <unrun check, assumption, or unread scope>
```
