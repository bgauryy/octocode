# Execution isolation in tinyeditor

Use **pure Wasm** when a run only needs supplied JSON: Tiny Agent hooks and Wasm codemods share this boundary. Use a normal plugin when code needs explicitly granted editor or network operations. Python/Node codemods, shell tools and external agents have different boundaries; they do not become Wasm-isolated because Tiny Agent launched them.

## Where each run executes

| Run | Boundary and permitted access | Lifecycle and limits |
|---|---|---|
| Tiny Agent before/after tool hook | `wasm_eval` → `tiny-plugin::eval_pure`. Zero imports: no filesystem, network, environment, WASI or plugin host calls. Input JSON and output JSON only. | Fresh instance per invocation; compiled-module cache shared. Before failures block the matching call; after checks report on its outcome. |
| `codemod(runtime="wasm")` | Same pure evaluator. Module comes from workspace `wasmPath` or `wasmBase64`; host supplies `inputJson`. | No workspace changes from the guest. Apply a proposed transformation through a separate permission-checked `edit` with revision checks. |
| Raw MCP `wasm_eval` | Same evaluator. Optional `pluginId` makes `wasmPath` relative to an installed package. | This is compute, not a hook registration. Calling it does not enable hooks for an external agent. |
| Normal Wasm plugin | Separate plugin ABI (`tiny_alloc`, `tiny_view`, `tiny_event`, `tiny.call`). Imports are checked against declared/granted permissions. Host calls can read workspace data, edit buffers or use allowed network destinations. | Per-plugin runtime/worker can retain guest state. Fuel resets per call; module compilation is cached. This is capability-based execution, not zero-import compute. |
| Hook module distributed inside a plugin | Installer and package integrity checks distribute the asset; execution still uses the **pure evaluator**. No plugin host permissions are inherited. | Profile explicitly selects plugin ID and asset path. Installation does not activate hooks. Missing, changed or uninstalled packages fail evaluation. |
| Python/Node codemod | Native subprocess sandbox: macOS Seatbelt, Linux bubblewrap when available, otherwise Docker on non-macOS. | JSON stdin/stdout; 30-second execution deadline, 64 KiB captured output limit, cancellation terminates the process group. Details below. |
| Worktree swarm | Copy-on-write/git worktree plus restricted tool executor and path confinement. | Isolates edits from the parent checkout and returns patches. A worktree is not a kernel sandbox. Its model tools inherit Tiny Agent hooks. |
| Shell, LSP, debug adapter, MCP server, external CLI agent | Native processes, with their own tool permissions, process supervision and environment handling. | No general Wasm or container boundary. A permission prompt authorizes an action; it is not memory or OS isolation. |

Sources: [hook lifecycle](../crates/tiny-agent/src/agent/tools/hooks.rs), [codemod dispatch](../crates/tiny-agent/src/agent/tools/codemod/mod.rs), [pure evaluator](../crates/tiny-plugin/src/eval_pure.rs), [plugin runtime](../crates/tiny-plugin/src/runtime.rs), [plugin workers](../crates/tiny-core/src/plugin_host/worker/mod.rs), [worktree executor](../crates/tiny-agent/src/agent/tools/swarm_worktree.rs).

## The pure Wasm boundary

```mermaid
flowchart LR
  hook["Tiny Agent hook"] --> bridge["Workspace connector · connection thread"]
  codemod["Wasm codemod"] --> bridge
  bridge --> load["Confined workspace module or verified installed asset"]
  load --> cache["SHA-256 compiled-module cache"]
  cache --> instance["Fresh wasmi instance · zero imports"]
  instance --> json["UTF-8 result"]
  json --> decision["Hook decision/report or codemod output"]
```

The [pure evaluator](../crates/tiny-plugin/src/eval_pure.rs) rejects every import before execution. A guest exports `memory`, `alloc(i32) -> i32`, and `eval(i32, i32) -> i64`; the last return value packs an output pointer and length. The host checks allocation/output bounds and UTF-8. Hook output additionally passes a strict decision schema.

| Resource | Current bound |
|---|---|
| Module bytes | 2 MiB |
| Guest linear memory | 64 MiB, one memory |
| Instances / tables per store | One instance / two tables |
| Fuel | 200 million units per evaluation, including startup/alloc/eval |
| Input / output strings | 4 MiB each |
| Compiled module cache | 16 entries, SHA-256 keyed |

These are distinct bounds, not a total process RSS budget. Host input copies, JSON parsing, compiled modules and caches occupy additional memory. Fuel bounds guest computation; it is not an elapsed-time deadline for disk reads, package verification or IPC. Cancellation checks prevent new work, but the pure evaluator runs synchronously until it returns or exhausts fuel. Neither cached compilation nor fresh instances proves a particular latency; hook latency has not been benchmarked.

Wasm executes in the host process. Zero imports prevent guest code from requesting ambient capabilities through the ABI; they do not provide process separation or protection against a defect in the host/runtime. Evaluation runs on a workspace connection thread, outside UI painting. See [bridge execution](../crates/tiny-core/src/bridge/lsp_tools.rs) and [rendering](RENDERING.md).

## Hook package integrity and user control

The recommended user flow is **install a hook plugin package, then enable its asset in Settings → API Providers & Models → profile → Tiny Agent hooks**. Select the event, plugin ID, module path, and exact tools. Save and reconnect. External CLI, ACP and Codex app-server profiles do not display these controls and cannot carry Tiny Agent hooks.

A hook-only package is a normal v1 plugin containing `plugin.toml` and, for example, `hooks/check.wasm`. It can omit `plugin.wasm` and request no permissions. The hook module uses the pure ABI even if its package also contains a normal plugin module. Signed distribution uses the existing plugin signing/installation flow. Unsigned local-development packages remain supported; the UI does not assert that every installed package has a trusted publisher.

At evaluation, the [asset loader](../crates/tiny-plugin/src/hook_module.rs) requires an installation receipt, checks package identity, recomputes the package digest, verifies any signature and its recorded signer, requires the asset to be inside the signature-covered file set (not excluded build/source directories), confines it to its package, and reads at most the evaluator's module limit. Package edits require reinstalling; uninstalling leaves the configured hook visible and makes it fail. The profile is not automatically rewritten or silently disabled. Verification happens per invocation and therefore has package-size-dependent cost.

A workspace module is convenient during development but can be replaced by anyone permitted to edit its path. Installed packages keep hook code outside the workspace, but personal configuration, receipts and package files remain under the local user's control. These checks do not make policy immutable against that user. See [setup, examples and failure behavior](AGENT_HOOKS.md).

## Script sandboxes

The current [script sandbox implementation](../crates/tiny-agent/src/agent/tools/codemod/sandbox.rs) selects:

- **macOS:** `/usr/bin/sandbox-exec` denies network and filesystem writes except its scratch directory and `/dev/null`. It explicitly denies reads in selected home directories (`.ssh`, `.aws`, `.gnupg`, `.tinyeditor`). The policy otherwise allows reads: this is **not filesystem confidentiality equivalent to zero-import Wasm**. It does not apply the Docker memory/CPU limits.
- **Linux with bubblewrap:** `--unshare-all`, selected read-only runtime mounts, an isolated temporary filesystem, and the supplied script. It does not mount the workspace. `TINYEDITOR_CODEMOD_DOCKER` selects the Docker branch instead. Bubblewrap availability alone does not guarantee the host allows its namespaces; startup errors are reported.
- **Other non-macOS cases / Docker branch:** read-only container, networking disabled, dropped capabilities, no-new-privileges, unprivileged user, 32-PID limit, 128 MiB memory/swap settings and one CPU. Runtime images and Docker must be available. Workspace files are not mounted.

Prefer Wasm for deterministic policy checks and portable JSON transformations. Choose scripts when their interpreter ecosystem is needed and accept the actual platform boundary. The existing native script implementation still creates temporary data through the OS temporary directory; moving it under the repository's task scratch convention is an outstanding `temp-data` cleanup, not a property implemented by this change.

## What hooks do not enforce

Before-hooks see a routed model tool call; an `allow` result still goes through normal tool validation and permissions. They do not intercept every filesystem write or subprocess action system-wide. After-hooks cannot undo side effects. Internal setup operations, tools issued by other MCP clients, and external CLI agents' own loops are outside this lifecycle. A pure hook cannot run a formatter, execute tests or call a service itself.

ACP permission RPCs are a separate boundary between agent and editor. They are not a universal hook execution format. Tiny Agent supports its own two-event Wasm contract; vendor hook scripts and settings are not imported. See [vendor specifications and compatibility](AGENT_HOOKS.md#vendor-specifications-and-compatibility).

## Verification

[Hook tests](../crates/tiny-agent/src/agent/tools/hooks/tests.rs) cover denial, malformed replies, trust, ordering, credential redaction, permission refusal, result preservation and plugin-source forwarding. [Package tests](../crates/tiny-plugin/src/hook_module.rs) install a real package, execute its module, reject traversal/tampering, and reject it after uninstall. [UI tests](../crates/tiny-app/src/app/settings/editor/hooks/tests.rs) exercise adding/removing hooks and persistence while excluding external profiles. [Pure evaluator tests](../crates/tiny-plugin/src/eval_pure.rs) cover imports, fuel exhaustion, invalid memory and oversized input.

These tests establish the covered boundaries. They do not certify third-party policy logic, benchmark hook overhead, or establish identical script isolation across operating systems. Commands live in [Testing](TESTING.md).
