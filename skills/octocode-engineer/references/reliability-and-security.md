Load when designing overload resilience, retries/timeouts, rate limiters, capacity estimates, security/authz/cryptography, or SRE telemetry and rollouts.

# Reliability, capacity, security and operations

## Overload, retries, circuit breakers and rate limiting

- **Bounded calls:** Propagate caller deadlines (inner timeout `<` outer timeout); retry transient `429`/`503`/network faults with **exponential backoff + full jitter** (`random(0, min(cap, base · 2^attempt))`), capped attempts, and a **retry budget** at one layer only (3 layers × 3 attempts = `27×` storm!), strictly on idempotent or key-deduped operations.
- **Containment:** Isolate dependencies/tenants with **bulkheads** (separate pools/semaphores) and **circuit breakers** (`closed -> open -> half-open`); shed excess load early (`429`/`503` + `Retry-After`), separate **liveness** (restart hung process) from **readiness** (stop routing traffic), and quarantine poison messages to a monitored DLQ.
- **Rate limiters:** Token bucket (rate `r`, burst `b`), sliding-window counter (`O(1)` memory, smooth boundaries), or adaptive concurrency limits (AIMD on queue latency).

## Back-of-envelope capacity laws

| Law | Formula | Engineering implication |
|---|---|---|
| Little's law | `L = λ · W` | `200 req/s × 0.05 s = 10` concurrent in-flight slots minimum. |
| Queueing (`M/M/1`) | `W = S / (1 − ρ)` | Latency explodes nonlinearly past `ρ ≈ 0.7–0.8` (`10×` at `ρ = 0.9`). |
| Amdahl & USL | `C(n) = n / (1 + α(n−1) + βn(n−1))` | Contention `α` caps ceiling at `1/α`; coherency `β > 0` makes throughput **drop** past `n* = √((1−α)/β)`. |
| Tail fan-out & serial SLA | `P_slow = 1 − (1 − p)^N`; `A = ∏ A_i` | `N = 100` fan-out at `p = 1%` yields `63%` slow requests; 3 serial `99.9%` hops yield `99.7%` (`MTBF/(MTBF+MTTR)`). |

## Security, authorization and cryptography

- **STRIDE & zero trust:** Validate/parse inputs at every trust boundary; parameterize SQL/commands; check **object-level (BOLA)** and **function-level (BFLA)** authorization on the server per request using least-privilege RBAC/ABAC/ReBAC scopes.
- **Secrets & crypto:** Store secrets in vaults/keychains (`Zeroizing` in memory, never in code, argv, URLs, or logs); hash passwords with **Argon2id** (never bare SHA-256); use TLS 1.3 and AEAD (**AES-GCM** / **ChaCha20-Poly1305**) with CSPRNG nonces (never reused) and constant-time MAC/token comparison; pin lockfiles and CI action SHAs.

## Observability, SLOs and safe rollouts

- **Telemetry:** Track **RED** (rate, errors, duration histograms — never average percentiles) on services and **USE** (use, saturation, errors) on resources; propagate W3C trace IDs, bound metric label cardinality (no user IDs/URLs in labels), and alert on **SLO error-budget burn rate**.
- **Progressive delivery:** Ship small batches through expand–migrate–contract, feature flags, or canaries with pre-defined automatic rollback gates and rehearsed backup restores.
