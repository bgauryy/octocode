Load when defining measurable quality scenarios, choosing multi-tenant isolation, adding build-time architecture fitness functions, ranking repository hotspots, or running a system architecture review.

# Architecture, tenancy, governance and review

## Measurable quality scenarios

Judge options against numeric scenarios rather than pattern preference:
- **Scenario form:** `stimulus + source + environment -> artifact -> response + numeric bound` (for example, *"When one upstream zone stalls at peak load, checkout serves cached catalog reads with p99 <= 400 ms and zero double charges"*).
- **Explicit trade-off pairs:** Name both sides of every boundary — p50/p99 latency vs batch throughput; availability/RTO/RPO vs consistency window; isolated pure core testability vs adapter indirection; headroom vs cost. Distribute into separate services only when independent scaling, deployment cadence, or data ownership justifies partial failure and operational overhead.

## Multi-tenant isolation

| Model | Trade-off | Non-negotiable control |
|---|---|---|
| Pool (shared compute & storage) | Lowest cost, fastest onboarding; noisy-neighbor and query-leak risk | Derive tenant ID from authenticated server identity on every request; include tenant in every SQL predicate/RLS policy, cache key, queue event, and rate limit. |
| Bridge (shared compute, separate schema/prefix) | Moderate isolation and migration effort | Connection/context middleware binds schema per request; per-tenant quotas and encryption keys where required. |
| Silo (dedicated stack per tenant) | Strongest blast-radius and compliance isolation; highest cost | Automate provisioning, offboarding, and version drift; list remaining shared planes (DNS, auth, control plane). |

## Fitness functions and hotspot metrics

- **Rules in the build:** Enforce acyclic layer ranks, forbidden imports, binary/bundle/RSS budgets, and contract parity in CI ([boundaries and contracts](concepts-boundaries.md#acyclic-dependency-direction)); a prose-only rule stays `inferred`.
- **Rank refactoring hotspots:** Run `node <skill-folder>/scripts/hotspots.mjs --since <YYYY-MM-DD> --top 20 [pathspec ...]` ([hotspots.mjs](../scripts/hotspots.mjs); read-only git, `--complexity indent|lines`, exclude generated trees such as `':(exclude)dist'`). High `commits × complexity` plus co-change coupling identifies where modularization pays off fastest; compare scores only across identical `--since`, `--complexity`, and pathspecs.

## System review checklist

1. **Boundaries & ownership:** Acyclic module/crate graph, core free of UI/ORM/transport types, one source of truth per state/rule.
2. **Data & evolution:** Transaction/aggregate boundaries, expand–migrate–contract compatibility, idempotent replay, tested backup restore.
3. **Runtime & capacity:** Critical-path p99, bounded queues/pools, cooperative cancellation, lock ordering, measured sizing under skew.
4. **Security & operations:** Trust-boundary authz per resource, secret isolation/rotation, RED/USE telemetry, canary rollback gates.
