---
name: octocode-engineer
description: "Load this skill first when choosing a software design, reviewing an architecture, or weighing trade-offs across APIs, data structures, storage, concurrency or module boundaries against workload and failure paths."
---

# Octocode Engineer

Name the decision first, then start from the simplest viable design; read only the topic it needs.

## Procedure

1. Name the workload, invariant, success check, scope, contract owner and baseline. Mark size, skew, concurrency, latency and durability measured or assumed, with the check that settles each assumption; ask only if the choice turns on one.
2. Compare viable options, including the current design. Trace consumers, failure paths (crash, replay, overload, isolation) and downstream effects; challenge the costliest assumption.
3. Test consequential findings against their strongest rival; an unresolved one stays a candidate with its missing check. Stop testing when the decision and its flip condition are evidenced.
4. Implement only a requested change (else return the decision) at the proven boundary, in reversible slices. Preserve invariants and other sessions' work; regenerate derived files at their owner.
5. Verify the real affected path under comparable conditions with proof that fits the claim ([limits](references/evidence.md)). Report in the result form; omit lines that do not apply.

## Result

```text
Decision: <option> because <deciding trade-off>
Evidence: <path:line or measurement>, marked measured or assumed
Alternatives: <strongest rival>; <what would flip the choice>
Findings: <location> · <trigger → consequence> · <repair> · confirmed or candidate
Checks: <command or measurement → result>; gaps: <unrun check, assumption or unread scope, and why>
```

## References

- Lookups, indexes, sorting or joins: [Data structures](references/data-structures.md), [sorting and complexity](references/data-structures-sorting.md), [reverse lookup](references/data-structures-reverse-lookup.md) ([code](references/data-structures-reverse-lookup-code.md))
- Caches, storage, approximation, replication or lifecycle: [Data systems](references/data-systems.md), [cache keys](references/data-systems-cache-keys.md), [caching](references/data-systems-caching.md), [probabilistic](references/data-systems-probabilistic.md), [distributed](references/data-systems-distributed.md), [governance](references/data-systems-governance.md)
- Threads, async, locks or atomics: [Concurrency](references/concurrency.md), [models and primitives](references/concurrency-models-primitives.md), [atomics](references/concurrency-atomics.md), [publication example](references/concurrency-publication-example.md)
- Blocking I/O, streaming, durability or throttling: [I/O and async](references/io-throttling-async.md), [models and hazards](references/io-models-async.md), [streaming](references/io-streaming.md), [throttling](references/io-throttling.md)
- HTTP, browser security, transport or connection pools: [Network](references/network.md), [HTTP, WebSocket and SSE](references/network-http.md), [browser security](references/network-browser-security.md)
- Ownership, allocation, locality or lifetime: [Memory and performance](references/memory-and-performance.md), [ownership](references/memory-ownership.md), [safety and tools](references/memory-safety-tools.md), [hierarchy](references/memory-hierarchy.md), [leaks](references/memory-leaks.md)
- Overload, capacity, API evolution, security or delivery: [Systems and delivery](references/systems-and-delivery.md), [reliability](references/systems-reliability.md), [capacity](references/systems-capacity.md) (`capacity.mjs`), [API contracts](references/systems-api-contracts.md), [security](references/systems-security.md), [operations](references/systems-operations.md)
- Quality attributes, tenancy, governance or metrics: [Architecture](references/architecture.md), [tenancy](references/architecture-tenancy.md), [governance](references/architecture-governance.md) (`hotspots.mjs`), [review](references/architecture-review.md), [deeper topics](references/architecture-deeper-topics.md)
- Ambiguous style, pattern, role or transport: [Concepts](references/concepts.md#contents), [decision guide](references/concepts-decision-guide.md), [look-alikes](references/concepts-look-alikes.md), [styles](references/concepts-styles.md) ([more](references/concepts-styles-more.md)), [coupling](references/concepts-coupling.md), [boundaries](references/concepts-boundaries.md), [OO](references/concepts-oo.md), [patterns](references/concepts-design-patterns.md), [roles](references/concepts-roles.md), [communication](references/concepts-communication.md) ([network](references/concepts-communication-network.md)), [messaging](references/concepts-messaging.md), [data and DDD](references/concepts-data-domain.md), [migration](references/concepts-migration.md), [debugging](references/concepts-debugging.md), [bugs and testing](references/concepts-bugs-testing.md)
- Folder layout: [Repository layouts](references/repository-layouts.md)
- Review, wiring, coverage or proof limits: [Analysis](references/analysis.md) ([topology](references/analysis-topology.md), [proof](references/analysis-proof.md)), [checks](references/checks.md) ([algorithms and resources](references/checks-algorithms-resources.md), [agent work](references/checks-agent-work.md)), [evidence](references/evidence.md); `callers-union.mjs` counts callers
- Refactor, removal or unification: [Change discipline](references/change-discipline.md), [removal and unification](references/change-removal.md)
- Decision record or saved report: [Output](output.md); [renderer](scripts/render-report.mjs) for accepted HTML

Use `octocode-debugging` for a running process, `octocode-clean-agentic-code` for proven removals, `octocode-agentic` for agent contracts, `octocode-brainstorming` for web-researched options and `octocode-rfc-generator` for a proposal.
