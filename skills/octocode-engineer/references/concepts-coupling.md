Load when measuring coupling (`Ca`, `Ce`, instability), diagnosing architecture smells (cycles, god modules, feature envy, parallel rules), or disambiguating look-alike styles, patterns, and roles.

# Coupling, smells and disambiguation

## Coupling and cohesion rules

- **Metrics as hypotheses:** Afferent `Ca` (incoming dependents) and efferent `Ce` (outgoing deps) yield instability `I = Ce / (Ca + Ce)` (`0` stable foundation, `1` volatile leaf). Depend toward lower `I` or higher abstractness (**Stable Dependencies** & **Stable Abstractions** principles); foundation value/wire modules (`I ≈ 0`, concrete) are normal when stable.
- **Minimize connascence across boundaries:** Prefer weak coupling across modules (name, type, explicit message/data) over strong coupling (shared mutable globals, implicit execution order, timing assumptions, or duplicated invariants).
- **Cohesion test:** Split a module when callers cluster into disjoint subsets touching disjoint state; merge pass-through wrappers that always change in lockstep with a single caller.

## Architecture smells and required controls

| Smell | Observed signal | Control before reporting |
|---|---|---|
| Cyclic dependency | `graphQuery` `cycles` / `dir-cycle` | Separate runtime cycles from type-only edges or intra-crate sibling `use super::` modules. |
| God / hub module | High fan-in + fan-out (`critical-file`) + mixed responsibilities | Rule out intentional composition roots (`main`), public barrels, and generated registries. |
| Boundary / layer violation | Import crosses declared layer rank (`path` outer ← inner) | Confirm an authoritative rule exists (test/config/doc); otherwise label `inferred`. |
| Leaky abstraction | Transport, SQL, or UI types in core signatures or errors | Trace consumer coupling when the outer technology changes ([contract trace](analysis-and-checks.md#model-wiring-contracts-and-data-flow)). |
| Parallel implementation | Same rule, allowlist, or state machine in `>= 2` places | Prove identical semantics and shared change pressure, not mere syntactic similarity. |
| Speculative abstraction | Single-implementation trait/factory or unused option flag | Check external plugin/test seams and public semver contracts before removing. |

## Disambiguating styles, roles and patterns (`declared` vs `observed`)

Folder and class names (`OrderService`, `facade/`) are **declared**; dependency direction, deployable units, owned data, and varying axes prove what is **observed**:

| Look-alike group | How to separate them in code |
|---|---|
| Monolith vs modular monolith vs microservices | One deployable with unguarded vs enforced module boundaries, vs independently deployed units owning separate data stores. |
| Layered vs clean / hexagonal vs functional core | Dependencies point to the layer below (layered), inward to core-owned ports (hexagonal), or isolate pure state transitions from an imperative effect shell. |
| Service vs facade vs orchestrator | Owns domain invariants/rules (service), hides a subsystem without adding rules (facade), or sequences multi-step stateful workflows/compensations (orchestrator). |
| Adapter vs gateway vs anti-corruption layer | Converts an interface shape (adapter), encapsulates remote I/O + retries/timeouts (gateway), or translates a foreign domain model (ACL). |
| Strategy vs state vs decorator vs proxy | Caller injects algorithm (strategy), object transitions behavior internally (state), wrapper adds behavior (decorator), or wrapper gates access/location/caching (proxy). |
| Event notification vs state transfer vs event sourcing | Emits id only, carries replica payload, or persists events as the canonical source of truth. |
