Load when tracing wiring, contracts, data flows, dependency graphs, algorithms, efficiency, or proof strength.

# Analysis, traces and verification checks

## Model wiring, contracts and data flow

- **Wiring map:** Record `module/layer -> responsibility -> owned invariants -> public contract -> allowed dependencies` and trace `trigger -> decision -> transformation -> side effect -> result/error`.
- **Contract trace:** Walk `schema/declaration -> ingress validation -> adapter -> implementation -> consumer` across normal, invalid, denied, partial-failure, retry, timeout, cancellation, and version-skewed inputs. Static types prove only checked call sites; field names never prove shared semantics.
- **Data-flow trace:** Walk `origin -> ingress authn/authz -> transforms -> storage/cache/queue -> egress/logs/deletion`; treat external or peer inputs as untrusted until validated at the executing boundary.

## Graph and semantic controls

Topology triages file edges; it never proves symbol identity, control flow, or runtime cost:

| Question | Narrowest tool lane | False explanation to rule out |
|---|---|---|
| Affected scope / coupling | `graphQuery` `dependents`/`deps`/`impact` + `lspSearch` references | Barrel re-exports, dynamic/CLI registration, or consumers outside scanned roots. |
| Layer crossing or cycle | `graphQuery` `path` / `cycles` (`runtime` field) + declared layer rule | Type-only edges (`typesOnly`) or intra-crate sibling `use super::` modules in Rust. |
| Caller count or dead export | Combine `graphQuery` `callers` + `lspSearch` references (`includeDeclaration: false`) | Subpath exports, framework/plugin hooks, tests, or generated code (`cargo metadata` / `lspSearch` for Rust). |

## Algorithm, efficiency and agent-slice checks

- **Algorithms:** State `preconditions -> postconditions + invariants -> termination measure -> cost` in named variables. Test empty/singleton/off-by-one/overflow/Unicode/duplicate/adversarial inputs and differential oracles; example tests alone are not proof.
- **Efficiency & resources:** Measure p50/p99 latency, throughput, and allocation/handle retention under comparable cold/warm workloads before blaming a symbol; release every file, socket, lock, timer, listener, and child process on error and cancellation paths.
- **Agent-authored slices:** Re-check dependency edges, clean-environment builds, reachable stubs, unverified dependencies, and negative gate tests (a guard must fail when given invalid input).

## Claim limits and ranking

- Label figures **measured**, **documented**, or **assumed** ([evidence](evidence.md)). Complexity is not wall-clock latency; concurrency and memory-safety claims require execution checks (stress, race detector, sanitizer).
- Rank findings by `evidence strength × consequence × actionability`; keep any finding with an unruled-out rival labeled `candidate` and name the check that settles it.
