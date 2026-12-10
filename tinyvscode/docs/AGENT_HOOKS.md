# Wasm hooks for Tiny Agent

Use a personal API profile to run pure WebAssembly checks before or after Tiny Agent tool calls. A before-hook can block a call. An after-hook reports a check alongside the tool outcome; it cannot undo a write or turn a completed operation into a refusal.

## Add a hook in Settings

1. Open **File → Settings → API Providers & Models** and edit a Tiny Agent API profile.
2. Expand **Tiny Agent hooks** and choose **Add hook**.
3. Choose **Before tool** (can block) or **After tool** (report only).
4. For a distributed hook, select **Installed plugin module**, enter its plugin ID and module path. For development, leave it unchecked and enter a workspace-relative `.wasm` path.
5. Keep the default `write`/`edit` filters or edit the exact tool names. Removing every filter applies the hook to all tools.
6. Save the profile and reconnect. Use **Remove hook**, save and reconnect to disable it.

These controls appear only for Tiny Agent API profiles. Installed CLI, ACP and Codex app-server profiles retain their own hook systems. A linked Pi model must first be imported into an editable personal profile. Adding a hook does not run its code during Settings editing.

**Recommended:** install a small signed hook package for reuse across workspaces; explicitly enable it per profile. Use a workspace file while authoring/testing. Both sources execute with the same pure ABI and limits. See [execution isolation](isolation.md).

## Configure a profile in TOML

Prerequisites: a Tiny Agent API profile, a matching trusted workspace connector (an editor window or the headless workspace host), and a zero-import `.wasm` module inside that workspace. Installed CLI agents, Codex app-server profiles and external ACP agents do not use these hooks.

Add entries to your existing profile in `~/.tinyeditor/config.toml` (or the active `TINYEDITOR_HOME`):

```toml
[[agent.profiles.local.hooks]]
event = "before-tool"
wasm_path = "hooks/deny-write.wasm"
tools = ["write", "edit"]

# Optional second module that checks tool outcomes:
# [[agent.profiles.local.hooks]]
# event = "after-tool"
# wasm_path = "hooks/check-result.wasm"
# tools = ["write", "edit"]
```

Reconnect the profile after editing it. Configuration changes invalidate the existing profile binding; they do not silently change an active turn. The JSON form accepted by `tinyeditor --agents save-profile ID` has a `hooks` array with these same fields. The Settings hook form edits these same fields. Remove the entries to disable them.

`wasm_path` must be relative to the workspace, or to the installed package when `plugin` is set, end in `.wasm`, and contain no parent traversal. The host confines the path to its selected source. Hooks are registered in personal settings, not automatically discovered from repository files. Workspace module bytes are loaded on each invocation: protect their files with your normal path permissions if they implement a policy. This is configurable checking, not an immutable security boundary against an agent or person allowed to replace the module.

`tools` matches exact **routed** names: for example, a facade edit/write action reaches `edit` or `write`; external tool calls reach `mcp`, with server/tool details in the arguments. Omit `tools` or use `[]` for all dispatched model tools. Matching hooks run in configuration order. Keep filters narrow to avoid evaluating modules on unrelated reads.

## Input and output contract

Hooks use the existing pure evaluator ABI, not the plugin `tiny_event` ABI:

| Export | Contract |
|---|---|
| `memory` | Exported linear memory |
| `alloc(len: i32) -> i32` | Return a writable region for the UTF-8 input bytes |
| `eval(ptr: i32, len: i32) -> i64` | Return `(output_pointer << 32) \| output_length`; output is UTF-8 JSON |

There are no imports, including WASI, filesystem, network, environment or `tiny.call`. Each evaluation gets a fresh instance. Do not use process startup as a hook entrypoint.

Before-tool input:

```json
{
  "version": 1,
  "event": "before-tool",
  "tool": {
    "id": "call-1",
    "name": "write",
    "arguments": {"path": "src/example.rs", "content": "replacement"}
  }
}
```

After-tool input includes the same tool fields and an `outcome` containing either `{"result": <tool result>}` or `{"error": "error details"}`. MCP tool failures can be successful transport results with `isError: true`; inspect that flag as well as `outcome.error`. Arguments use the routed representation; worktree swarm paths are normalized relative to the sandbox. Modules are evaluated by the parent workspace host, including for worktree workers.

Return one JSON object:

```json
{"decision": "deny", "message": "This change needs a review."}
```

`decision` is required and accepts only `allow` or `deny`. `message` is an optional string. Unknown output fields are rejected. A before-hook's `allow` continues to the next hook and then normal argument validation and permissions. It grants no permission itself. Its message is not added to successful tool output.

## Execution and failure behavior

```mermaid
flowchart LR
  call["Routed model tool call"] --> before["Before-tool Wasm checks"]
  before -->|"allow"| permissions["Existing tool permissions and dispatch"]
  before -->|"deny or error"| blocked["Tool not run"]
  permissions --> after["After-tool Wasm checks"]
  after --> result["Tool outcome plus check reports"]
```

| Situation | Behavior |
|---|---|
| Before-hook denies, traps, has invalid output, or cannot load | Stop immediately; report that the tool was not run. Later before-hooks and after-hooks do not run. |
| Missing, restricted or mismatched workspace connector | Before-hook fails closed. After-hook records the failure alongside the original outcome. |
| Tool permission or validation refuses the call after preflight | Return the original failure and run configured after-hooks on that failed attempt. |
| After-hook denies, traps or returns invalid output | Append its report; preserve the tool outcome. No rollback, retry or permission grant. |
| Cancellation or profile/key revocation | Existing active-turn and binding checks apply to every hook evaluation. |
| Matching read in a parallel batch | Run it through serial dispatch so hooks are not bypassed. Unmatched reads retain the parallel path. |
| Swarm worker tool call | Inherit profile hooks in both research/context and isolated worktree modes. Existing read-only and sandbox restrictions still apply. |

After reports append a text block to MCP-style content, add `wasmHookReport` to object results, or wrap a scalar result with `result` and `hookReport`. Original errors retain their detail before the appended checks. Normal tool output/context limits and spilling still apply to the combined result; this does not create an unlimited output channel. Keep hook messages concise.

The current provider credential is redacted from hook inputs and returned reports. This does not remove arbitrary credentials found in a file or tool result. Hook evaluation itself does not recursively trigger hooks. Internal setup calls, raw workspace MCP calls from other clients, session/prompt events and tool-free advisors are outside this hook lifecycle. Duplicate calls rejected by the loop guard never reach it.

## Build the example

The repository includes a [static write-denial module](../examples/agent-hooks/deny-write.wat). With WABT's `wat2wasm` installed, run from `tinyvscode`:

```bash
mkdir -p hooks
wat2wasm examples/agent-hooks/deny-write.wat -o hooks/deny-write.wasm
```

Use the profile fragment above, connect Tiny Agent to this trusted workspace, and request a file edit. The before-hook refuses it with "Writes are disabled by this profile hook." Read calls remain available. The example deliberately denies every matching tool; replace it with an input-aware module for conditional checks. A Wasm hook cannot directly format a file, run tests or notify a service: it can only evaluate supplied JSON and return a decision/message.

## Cost, limits and implementation

No new runtime dependency or child process is added. Hooks reuse `wasm_eval` → `tiny-plugin::eval_pure`, with a shared 16-entry SHA-256 module cache and fresh per-call memory. The existing limits are 2 MiB module bytes, 64 MiB linear memory, 200 million fuel units, and 4 MiB input/output strings. Fuel is a compute limit, not a wall-clock deadline. Each invocation still pays for workspace trust verification, IPC, module read/hash, JSON transfer and instantiation. Installed-package sources also verify the package digest/signature against its installation receipt on each invocation. Hooks add latency; no hook-latency benchmark has been recorded.

Sources: [profile schema](../crates/tiny-config/src/agents/hooks.rs), [profile persistence](../crates/tiny-config/src/agents/settings.rs), [hook lifecycle](../crates/tiny-agent/src/agent/tools/hooks.rs), [dispatch](../crates/tiny-agent/src/agent/tools/dispatch.rs), [parallel eligibility](../crates/tiny-agent/src/agent/tools/parallel.rs), [swarm reads](../crates/tiny-agent/src/agent/tools/swarm_worker.rs), [worktree calls](../crates/tiny-agent/src/agent/tools/swarm_worktree.rs), [host evaluator](../crates/tiny-core/src/bridge/lsp_tools.rs), [sandbox and example test](../crates/tiny-plugin/src/eval_pure.rs).

See [behavioral testing](TESTING.md) for verification commands, [coding agents](AGENTS.md) for profile setup, and [rendering](RENDERING.md) for the separate native UI path.

## Distribute a hook as a plugin

A pure hook can be a data asset in a standard plugin package. Do not name it `plugin.wasm`: that filename belongs to the normal plugin ABI. No new manifest event or automatic hook discovery is involved. The package's normal plugin permissions are not passed into the hook evaluator.

The [example package manifest](../examples/agent-hooks/package/plugin.toml) requests no permissions. With WABT installed, build its module from `tinyvscode`:

```bash
mkdir -p examples/agent-hooks/package/hooks
wat2wasm examples/agent-hooks/deny-write.wat -o examples/agent-hooks/package/hooks/deny-write.wasm
tinyeditor --plugin install ./examples/agent-hooks/package
```

This local development package is unsigned. For distribution, sign the completed package using the [plugin signing toolkit](../skills/create-plugin/README.md) before sharing/installing it. Installing a package alone never registers a Tiny Agent hook.

In the Settings form, select **Installed plugin module**, enter plugin ID `agent-hook-example`, module `hooks/deny-write.wasm`, event **Before tool**, and filters `write` and `edit`. Equivalent configuration:

```toml
[[agent.profiles.local.hooks]]
event = "before-tool"
plugin = "agent-hook-example"
wasm_path = "hooks/deny-write.wasm"
tools = ["write", "edit"]
```

Connect the profile to a trusted workspace and request a file edit. The tool is refused with the example's explanation; reads are unaffected. Remove the hook and reconnect to restore editing. A missing asset, changed package or uninstalled package produces a hook failure; it does not silently allow the write. Plugin packages are resolved from the connected workspace host's active home (`<home>/plugins`), so install into that same home. The form validates configuration syntax; actual module availability and ABI are checked when invoked.

## Vendor specifications and compatibility

Reviewed against the supplied references on 2026-12-10. These are distinct harness contracts, not one portable hooks standard. Tiny Agent does not execute their command hooks or read their settings files.

| Reference | Relationship to Tiny Agent |
|---|---|
| [Claude Code hooks](https://code.claude.com/docs/en/hooks), [settings precedence](https://code.claude.com/docs/en/settings), [guide](https://code.claude.com/docs/en/hooks-guide) | Pre/post tool events are comparable concepts. Claude's event schemas, handler types, matchers, output decisions and settings scopes differ from Tiny Agent's two-event pure Wasm contract. Plugin packaging does not imply wire compatibility. |
| [Cursor hooks](https://cursor.com/docs/hooks), [Markdown reference](https://cursor.com/docs/hooks.md) | The supplied URLs redirected to the Grok Agents Window hooks documentation when checked. That page describes JSON/stdio subprocess hooks and plugin installation. This is not Tiny Agent's Wasm ABI; no Cursor/Grok configuration import is implemented. |
| [Gemini hooks reference](https://geminicli.com/docs/hooks/reference/), [overview](https://geminicli.com/docs/hooks/), [source](https://github.com/google-gemini/gemini-cli/blob/main/docs/hooks/reference.md) | Gemini has its own lifecycle, JSON fields, command exit-code semantics and settings. Tiny Agent uses returned JSON decisions and traps, not subprocess exit codes. |
| [ACP v1 overview](https://agentclientprotocol.com/protocol/v1/overview) and [schema](https://agentclientprotocol.com/protocol/v1/schema) | Permission/elicitation RPCs coordinate agent and editor. They do not supply a portable hook package or sandbox. Tiny Agent's existing permission checks still apply after a before-hook allows. |
| [ACP v2 permission RFD](https://agentclientprotocol.com/rfds/v2/permission-requests) | A v2 preview proposal; it is not a compatibility claim for Tiny Agent's current hook implementation. |
| [IETF enforcement-points draft](https://www.ietf.org/archive/id/draft-liu-audit-enforcement-points-00.html) | Informational Internet-Draft, not a finalized interoperable hook standard. Its agent/gateway/host distinction helps describe coverage: Tiny Agent hooks intercept its own dispatched tools, not all host activity. |

Port a policy by rewriting its decision logic for supplied JSON and the zero-import ABI, then test its event/filter mapping. Scripts needing filesystem changes, network calls or subprocesses cannot be dropped into this hook sandbox unchanged.
