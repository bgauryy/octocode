Load when designing or auditing module connections, dependency direction, ports and adapters, barrel exports, or inter-package, IPC, and RPC protocol contracts.

# Boundaries, connections and protocol contracts

## Acyclic dependency direction

- **Strict downward DAG:** Assign explicit layer ranks (`L0` wire/primitives → `L1` sandbox/infra → `L2` domain/ports → `L3` protocols → `L4` engines → `L5` CLI/UI composition roots). Every production import satisfies `to_rank <= from_rank`.
- **Executable enforcement:** Encode the layer rule in CI (`cargo deny` / `cargo metadata`, `dependency-cruiser`, ESLint `no-restricted-imports`, or a unit test scanning module imports). A prose-only boundary rule stays `inferred`.
- **Break cycles at the weakest edge:** Separate runtime cycles from type-only edges (`typesOnly` / `runtime: false`). Break real cycles by extracting shared value types downward (`L0`/`L2`) or inverting control through a core-owned port — never by duplicating state.

## Ports, adapters and barrels

| Mechanism | Rule | Verification |
|---|---|---|
| Driving / driven port | Core defines narrow traits/interfaces (`Window`, `FsAccess`, `Repository`) using domain value types (`TrackedPath`), never UI, ORM, or transport types. | AST/signature check on core traits shows zero outer-framework imports. |
| Primary / secondary adapter | Outer layer implements or calls core ports (`cli/`, `http/`, `ui/bridge`); holds transport mapping only, zero business policy. | Policy unit tests pass in memory using a lightweight fake port. |
| Anti-corruption layer (ACL) | Translate foreign or legacy schemas/models into domain types at the boundary before core code sees them. | Foreign wire fields and error codes stop at the adapter file. |
| Intentional barrel | Re-export only the module's public contract (`mod.rs`, `index.ts`, `package.json#exports`) with narrow visibility (`pub(crate)`, `pub(in crate::<domain>)`). | No consumer reaches past a barrel into private sibling files (`via` check). |
| Composition root | Assemble concrete adapters, credentials, pools, and semaphores in `main.*` or server bootstrap; inject through constructors or method parameters. | No service locator, hidden singleton reset in tests, or module-scope I/O. |

## Protocol and contract rules between packages, processes and services

- **Single contract owner:** Define wire schemas, limits, and error codes once (core crate, JSON Schema, Protobuf, OpenAPI) and generate or import consumers; never hand-write duplicate wire structs or copied allowlists across packages.
- **Four-part boundary contract:**
  1. **Schema & version:** Explicit capability/version negotiation (`initialize` / `discover`), additive evolution (expand–migrate–contract), hard frame/payload byte caps, and `parse, don't validate` at ingress.
  2. **State, concurrency & authority:** Derive identity/permissions at the executing boundary; guard mutations with CAS (`expectedRevision`) or idempotency keys; propagate cooperative `CancelToken` and per-phase timeouts.
  3. **Completeness & pagination:** Return whole items plus executable cursors (`nextOffset` / `nextCursor`) and explicit `unread` / `truncated` disclosures — never silently drop data to fit a size cap.
  4. **Actionable error taxonomy:** Distinguish invalid input, denied permission, retryable transient overload, cancellation, and **unknown-outcome disconnect** (never blindly retry non-idempotent writes after an `EOF` / dropped pipe without checking state).

## Choosing connection transports

| Scope | Preferred connection | Failure & delivery check |
|---|---|---|
| Same process / cross-crate | Typed function or port trait call | Ownership, borrowing, cancellation token, and panic/error boundary. |
| Local child / peer process | Framed `stdio` (`JSON-RPC` lines), `0700` Unix domain socket, or constant-time token loopback TCP | Frame byte cap, `EOF` vs `EPIPE` handling, process-group termination on cancel/drop, contract test across both ends. |
| Synchronous cross-service | HTTP / REST, gRPC, or Streamable HTTP + SSE | Per-phase timeouts, bounded connection pools, retry only idempotent or key-deduped calls. |
| Asynchronous / decoupled | Queue, log, or pub/sub with transactional outbox + idempotent/inbox consumer | At-least-once duplicates handled; DLQ, backpressure, and partition-scoped ordering. |
