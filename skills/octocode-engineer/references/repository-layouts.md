Load when designing intra-package directory hierarchy, module placement, file granularity, or separation of concerns. For crate/package splits and separating prod, test, dev, and docs read [packages and surfaces](workspace-and-surfaces.md); for ports and wire contracts read [boundaries and contracts](concepts-boundaries.md).

# Hierarchy, folders, files and separation of concerns

## Hierarchy and folder rules

| Rule | Action | Check |
|---|---|---|
| Root hygiene | Keep `src/` or package root to the entry barrel (`lib.rs`, `index.ts`, `main.*`) plus cohesive domain directories; leave zero loose peer files at root. | `ls src/` shows only the entry barrel and domain folders. |
| Capability or stage folders | Group by domain capability or execution flow (`context/ -> providers/ -> governance/ -> tools/ -> server/`), not technical nouns (`helpers/`, `types/`, `managers/`). | Changes to one capability stay inside one subtree. |
| Protocol-owned adapters | Nest vendor or transport adapters inside the protocol they implement (`acp/codex/`, `mcp/http/`), never as top-level vendor silos. | Adapter imports point inward to its owning protocol. |
| Uniform module layout | Pick one module layout per tree (`<dir>/mod.rs` or `<dir>/index.ts`); never mix `<name>.rs` + `<name>/` twins in one parent folder. | Zero sibling file-and-folder name pairs across `src/`. |
| Balanced depth | Aim for 3–8 cohesive files per folder; flatten single-file pass-through wrappers and split folders whose files diverge in dependencies or invariants. | Every folder owns a distinct invariant or stage. |
| No `utils`/`common` catch-alls | Keep helpers private in their caller until `>= 2` domains share identical semantics and invariants; then place them in a named lower layer (`wire/`, `sandbox/`). | Every shared module has a domain name and downward rank. |

## File granularity and ownership

- **One reason to change:** Give each file one cohesive responsibility and invariant owner. Split when dependency sets (UI vs headless, sync vs async, pure vs I/O), lifetimes, or failure modes diverge — never by slicing mid-algorithm solely to hit a line count.
- **Colocate private mechanics:** Keep private types, state machines, and unit tests beside the logic they serve; keep integration, protocol, and cross-module contract tests in an explicit `tests/` owner.
- **Standalone engine crates:** Separate headless engines (`tiny-agent`, core libraries) into UI-free packages/crates so tests and CLIs compile and run without GUI, browser, or framework dependencies (`cargo tree` / package graph check).

## Separation of concerns

| Boundary | Keep inside core policy | Push to outer shell / adapter |
|---|---|---|
| Pure vs effectful | Deterministic decisions, state transitions, invariants, planning, scoring | Filesystem, network, subprocesses, clocks, random seeds, UI rendering (`egui`, React, DOM) |
| Ingress trust (`parse, don't validate`) | Typed domain structs with enforced invariants (`NonEmpty`, `CanonicalPath`, `PermissionScope`) | Raw JSON/YAML/CLI parsing, schema validation, auth/header extraction, wire error codes |
| State vs presentation | Canonical domain state, revisions, receipts, structured outcomes | Formatting, layout, spinners, notifications, clipboard, view scroll/selection |
| Configuration & secrets | Explicit configuration structs and secret handles (`Zeroizing`) passed at construction | Env-var lookup, keychain/file loading, `.env` discovery at the composition root |

## Archetype layouts

| Workload | Directory shape | Rule to verify |
|---|---|---|
| Modular monolith / service | `modules/<domain>/{domain,ports,adapters}/`, shared `wire/` | Cross-module calls cross public barrels only; no shared mutable tables across owners. |
| Layered engine / agent / compiler | `wire/` (`L0`) → `sandbox/` (`L1`) → `workspace/` (`L2`) → `mcp/` (`L3`) → `agent/` (`L4`) → `cli/` (`L5`) | Strict downward DAG (`to_rank <= from_rank`); enforced by an automated import test. |
| Desktop / UI + headless core | `crates/<core>` (zero UI deps) + `crates/<app>` (`ui/`, `bridge/` implementing core ports) | Core crate dependency tree contains zero UI/windowing packages. |

Verify declared layout against observed imports (`graphQuery` `path`/`issues` with `detectors: ["boundary-violation","dir-cycle"]` and `lspSearch`); a folder name without an enforced import rule remains `inferred`.
