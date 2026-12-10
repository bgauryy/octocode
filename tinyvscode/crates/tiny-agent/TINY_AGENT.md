# Tiny Agent architecture and extension guide

`tiny-agent` ([`src/lib.rs`](src/lib.rs)) is the UI-free agent engine of `tinyeditor`: it serves workspace tools over MCP, runs the built-in Direct Rust coding agent across OpenAI, Anthropic, and Gemini, bridges ACP v1 and Codex `app-server` sessions, governs background build processes, and enforces message-level trust boundaries and session permissions. User setup and UI workflows live in [`docs/AGENTS.md`](../../docs/AGENTS.md); workspace rules live in [`AGENTS.md`](../../AGENTS.md).

## Seven strictly acyclic domains

`src/` contains only [`src/lib.rs`](src/lib.rs) and seven strictly ordered domain directories (`wire < sandbox < workspace < mcp < acp < agent < cli`, enforced by `tests::seven_domains_stay_strictly_acyclic`):

- [`src/wire/`](src/wire/mod.rs) (`L0`): `JSON-RPC 2.0` single-line framing ([`rpc.rs`](src/wire/rpc.rs)), Unix/loopback local IPC ([`ipc.rs`](src/wire/ipc.rs)), and socket discovery ([`socket.rs`](src/wire/socket.rs)).
- [`src/sandbox/`](src/sandbox/mod.rs) (`L1`): scrubbed child environments ([`env.rs`](src/sandbox/env.rs)), process groups ([`proc_group.rs`](src/sandbox/proc_group.rs)), `QoS`-governed [`exec.rs`](src/sandbox/exec.rs), and confined [`skills/`](src/sandbox/skills/mod.rs) bundle validation.
- [`src/workspace/`](src/workspace/mod.rs) (`L2`): [`window/mod.rs`](src/workspace/window/mod.rs) host port, `64 KiB` streaming revisions ([`read_stream.rs`](src/workspace/window/read_stream.rs)), [`paths.rs`](src/workspace/paths.rs), [`plugin_spec.rs`](src/workspace/plugin_spec.rs), [`search.rs`](src/workspace/search.rs), [`changeset/mod.rs`](src/workspace/changeset/mod.rs), [`memory/mod.rs`](src/workspace/memory/mod.rs), [`a2a/mod.rs`](src/workspace/a2a/mod.rs), [`event.rs`](src/workspace/event.rs), and [`usage.rs`](src/workspace/usage.rs).
- [`src/mcp/`](src/mcp/mod.rs) (`L3`): MCP protocol server ([`server.rs`](src/mcp/server.rs)), workspace/plugin tools ([`tools/mod.rs`](src/mcp/tools/mod.rs), [`plugin_tools.rs`](src/mcp/plugin_tools.rs)), stdio proxy ([`proxy/mod.rs`](src/mcp/proxy/mod.rs)), Streamable HTTP + `2026-07-28` header mirror ([`http/mod.rs`](src/mcp/http/mod.rs)), loopback [`relay.rs`](src/mcp/relay.rs), `mcp.json` discovery ([`config/mod.rs`](src/mcp/config/mod.rs)), and [`skills_server.rs`](src/mcp/skills_server.rs).
- [`src/acp/`](src/acp/mod.rs) (`L4`): ACP v1 client and supervised [`codex/`](src/acp/codex/mod.rs) `app-server` bridge.
- [`src/agent/`](src/agent/mod.rs) (`L5`): Native Rust coding agent (`context/` → `providers/` → `governance/` → `tools/` → `server/`).
- [`src/cli/`](src/cli/mod.rs) (`L6`): Inbound CLI entrypoints, `--agent-mcp` [`orchestrator/`](src/cli/orchestrator/mod.rs), and profile launchers.

## Runtime surfaces and CLI modes

One binary (`tinyeditor`) exposes `tiny-agent` and `tiny-core` across eight stdio and local-socket surfaces:

| Launch mode | Owning module | Role |
|---|---|---|
| `tinyeditor --mcp` | [`src/mcp/proxy/mod.rs`](src/mcp/proxy/mod.rs), [`src/mcp/server.rs`](src/mcp/server.rs) | Stdio MCP proxy forwarding validated `tools/call` frames over a `0700` Unix socket (or authenticated loopback token on Windows) to the live GUI or `--headless` workspace. |
| `tinyeditor --headless [FOLDER]` | [`../tiny-core/src/headless/mod.rs`](../tiny-core/src/headless/mod.rs) | Zero-GUI workspace host (`< 35 MiB` RSS) serving workspace MCP tools and lazy LSP (`<= 2` servers). |
| `tinyeditor --agent-api ID` | [`src/cli/connect/mod.rs`](src/cli/connect/mod.rs), [`src/agent/server/mod.rs`](src/agent/server/mod.rs), [`src/acp/codex/mod.rs`](src/acp/codex/mod.rs) | ACP v1 stdio agent running a personal API profile (Direct loop) or supervised Codex `app-server`. |
| `tinyeditor --agent-mcp ID` | [`src/cli/orchestrator/mod.rs`](src/cli/orchestrator/mod.rs), [`src/cli/orchestrator/protocol.rs`](src/cli/orchestrator/protocol.rs) | Outer orchestrator MCP server exposing session lifecycle, model switching, compaction, permissions, shared `redb` task DAGs (`agent_tasks`), A2A peer messaging (`agent_a2a`), and prompting as 14 MCP tools. |
| `tinyeditor --agents …` | [`src/cli/manage.rs`](src/cli/manage.rs), [`src/cli/workspace_providers.rs`](src/cli/workspace_providers.rs) | Headless operator CLI for personal profiles, MCP servers, `pi` sources, and secret rotation. |
| `tinyeditor --mcp-server ID` | [`src/cli/connect/mod.rs`](src/cli/connect/mod.rs), [`src/mcp/http/mod.rs`](src/mcp/http/mod.rs), [`src/mcp/relay.rs`](src/mcp/relay.rs) | Supervised personal or workspace (`--workspace-mcp-server`) stdio and Streamable HTTP MCP connectors. |
| `tinyeditor --workspace-skills` | [`src/agent/tools/extensions/skills/workspace_mcp.rs`](src/agent/tools/extensions/skills/workspace_mcp.rs) | Sidecar MCP server exposing workspace skill metadata and consent-gated `SKILL.md` / resource reads to external CLI agents. |
| `tinyeditor --share-skills DIR` | [`src/mcp/skills_server.rs`](src/mcp/skills_server.rs) | Standalone read-only MCP resource server exporting verified skill bundles (`<= 8 MiB` per resource, SHA-256 pinned). |

## Agentic turn flow and context layout

```mermaid
flowchart LR
  Prefix["Prefix assembly\n1. 13 Core tools + cache breakpoint\n2. System AGENT prompt\n3. 1h tier: skill_index + AGENTS.md + mcp:catalog\n4. Rolling tier: 1h-recency mcp:hot_schemas\n5. <untrusted_content> checkpoint + history + user turn"] --> Budget["Turn Circuit Breaker\nmax_turn_requests / max_turn_input_tokens"]
  Budget --> Stream["Provider SSE / JSON\nOpenAI · Anthropic · Gemini\n+ KMP secret redaction + pause_turn"]
  Stream -->|"tool batch"| Guard["Two-Tier LoopGuard\n3x reads OR 3x failing calls"]
  Guard --> Perm["SessionPermissions\nagent (edits allowed)\n+ dot/key guard + deny/guard globs"]
  Perm -->|"allow / ask"| Exec["Dispatch + >48 KiB Spill\nworkspace · bash · swarm · a2a · memory · MCP"]
  Exec --> Commit["round_history + Auto-Compact (>=75% or overflow)\natomic journal write + _envelope stamp"]
  Commit --> Budget
  Stream -->|"final text (may be empty after tools)"| Done["Turn commit + TurnUsage receipt"]
  Stream -->|"error"| Failed["Journaled failure reply + RPC error"]
```

Key execution invariants in [`src/agent/tools/mod.rs`](src/agent/tools/mod.rs), [`src/agent/tools/guardrails.rs`](src/agent/tools/guardrails.rs), [`src/agent/tools/auto_compact.rs`](src/agent/tools/auto_compact.rs), and [`src/agent/server/mod.rs`](src/agent/server/mod.rs):

- **Prompt-cache stability & tiered TTLs (`short` · `hybrid` · `long`):** Direct tool declarations (`13` static tools), `AGENT` system instructions (`<= 2,400 B`), `<context_envelope>` workspace notes (`skill_index` + `AGENTS.md`), and the deferred `mcp:catalog` sit at byte-identical prefix offsets across turns and restarts ([`src/agent/context/instructions.rs`](src/agent/context/instructions.rs), [`src/agent/context/cache_policy.rs`](src/agent/context/cache_policy.rs)):
  - **Anthropic (`https://api.anthropic.com`):** `short` uses `5m` `ephemeral`; `hybrid` pins `1h` on `tools`, `system`, and `skill_index` + `AGENTS.md` + `mcp:catalog` before `mcp:hot_schemas` and a `5m` rolling top-level `cache_control`; `long` uses `1h` everywhere.
  - **OpenAI (`https://api.openai.com`):** Binds a deterministic SHA-256 `prompt_cache_key` per `(account, workspace)` and adds `prompt_cache_retention: "24h"` in `hybrid`/`long` mode, falling back if rejected by a model.
  - **Google Gemini:** Preserves deterministic key order across `systemInstruction`, `tools`, and `contents` to hit Gemini's two-tier caches.
- **Zero-output prefix pre-warm & warm-follow subagents ([`src/agent/context/warm_follow.rs`](src/agent/context/warm_follow.rs)):** `_tinyeditor/session/warm` primes the exact `tools + system + workspace + mcp` prefix without mutating history. `/subagent <task>` and `_tinyeditor/session/subagent` fork from the parent's byte-identical prefix while deterministically blocking tool execution.
- **Smart deferred MCP catalog & segment-pinned 1-hour hot schema promotion:** The provider keeps one static `mcp` declaration (`type: "list" | "call"`), so listing or calling an MCP server never mutates `body["tools"]`. Connected server `instructions` and deferred tool `(name, description)` entries sit in the 1h-cached `mcp:catalog`; tools invoked within the last hour (`3,600 s`) promote their `inputSchema` into `mcp:hot_schemas` in canonical `(server, tool)` order, pinned per uncompacted session segment (refreshing on new/loaded sessions and `compact` boundaries so mid-chat KV caches never churn) ([`src/agent/tools/external/prompt_catalog.rs`](src/agent/tools/external/prompt_catalog.rs), [`src/agent/tools/external/mcp.rs`](src/agent/tools/external/mcp.rs)).
- **Crash-safe round journaling & `pause_turn` continuation:** Each tool result is atomically persisted to `~/.tinyeditor/agent-history/` before the next call starts; unexecuted calls in an interrupted batch carry an explicit unknown-outcome error ([`src/agent/tools/round_history.rs`](src/agent/tools/round_history.rs), [`src/agent/governance/history/recovery.rs`](src/agent/governance/history/recovery.rs)). Anthropic `pause_turn` responses append partial assistant blocks and continue seamlessly within the round cap.
- **Hard turn circuit breaker (`max_turn_input_tokens` / `max_turn_requests`):** API profiles in `config.toml` can set optional per-turn request (`1..=64`, alongside `MAX_MODEL_REQUESTS = 64`) and cumulative input-token caps enforced across both parent rounds and `swarm` worker spend ([`src/agent/tools/guardrails.rs`](src/agent/tools/guardrails.rs)).
- **Two-tier loop/stagnation guard & `> 48 KiB` reference-first spillover:** `LoopGuard` blocks both 3× identical idempotent reads (`readOnlyHint && idempotentHint`) and 3× identical failing tool calls, resetting only when a non-read call succeeds. Text tool outputs `> 48 KiB` (`<= 2 MiB`) spill losslessly to `.octocode/tmp/tool-outputs/<id>.txt` (`0700`/`0600`) returning `headPreview`, `tailPreview`, and an executable `search(action="read")` continuation ([`src/agent/tools/guardrails.rs`](src/agent/tools/guardrails.rs)).
- **Context pressure compacts and continues, never ends the turn:** Calling `compact` splices completed earlier turns into an `<untrusted_content>` checkpoint (anchoring unfinished `plan` steps) ([`src/agent/context/compact.rs`](src/agent/context/compact.rs)). At `>= 512 KiB` or `>= 120k` input tokens, `harness:context_budget` asks the model for a clean `compact`. [`src/agent/tools/auto_compact.rs`](src/agent/tools/auto_compact.rs) compacts by itself — commits a server-side checkpoint with a deterministic summary, prunes older in-turn tool outputs (recent rounds and tool-call IDs stay paired), tells the model with `harness:auto_compact` and returns to the loop — when a round ends above `75%` of the model window (`150k`/`200k` or `750k`/`1M` tokens, or `768 KiB` wire bytes; it re-arms after `64 KiB` of growth), when the next request exceeds `3.5 MiB`, when a provider refuses the context size (Anthropic `prompt is too long`, `OpenAI` `context_length_exceeded`, Gemini token limit, HTTP `413`; the same round is retried once), and when a tool result cannot fit the `4 MiB` ceiling ([`src/agent/tools/batch.rs`](src/agent/tools/batch.rs)). A result that still does not fit returns an explicit error to the model instead of failing the turn. A new prompt that cannot fit beside earlier turns checkpoints them first ([`src/agent/server/prompt.rs`](src/agent/server/prompt.rs)).
- **Compaction lock (`_tinyeditor/compaction`):** While a turn compacts, the server emits `session/update` `{"sessionUpdate":"_tinyeditor/compaction","status":"in_progress","reason":"threshold"|"overflow"}`, then `status` `completed` or `failed` with `beforeBytes`/`afterBytes` (prompt-time checkpoints send one `completed` with `reason` `prompt`). Each committed checkpoint also emits `_tinyeditor/context_checkpoint` `{bytes:[before, after]}` live, as on replay. A manual `_tinyeditor/session/compact` sent during a turn is kept and answered when the turn ends instead of being refused ([`src/agent/server/compact.rs`](src/agent/server/compact.rs)).
- **Parallel independent reads:** Consecutive `read`, `search`, `context`, `lsp` and `diagnostics` calls in one batch run together (up to `4`, each on its own editor connection, pooled across rounds); every other call is a barrier that runs alone, in order. Results, loop-guard outcomes, context-byte checks and journaling stay in call order; each card updates as its call finishes; Stop shuts every connection ([`src/agent/tools/parallel.rs`](src/agent/tools/parallel.rs)).
- **Bounded turn setup:** The editor `context` and `tools/list` calls a turn makes before its first model request fail after `30 s` with a visible error instead of leaving the turn silently pending ([`src/agent/tools/connector.rs`](src/agent/tools/connector.rs)). Tool calls, approvals and `ask` wait as long as their work takes; Stop ends them.
- **Tool cards:** The opening `tool_call` carries `rawInput`, the same public projection as the request receipt (paths, actions and positions verbatim; contents, commands and queries as byte counts). A completed `edit` / `write` adds ACP `diff` content (`path`, `oldText`, `newText`), whole-file when the turn read the file in full at that revision, else the replaced region; `oldText` is `null` for a created file; above `256 KiB` a one-hunk excerpt with the full sizes replaces it ([`src/agent/tools/display/diff.rs`](src/agent/tools/display/diff.rs)). A running `swarm` call streams `tool_call_update` frames whose `_meta["tinyeditor/swarm"].workers[]` hold `id`, `role`, `mode`, `status`, `elapsedMs`, `rounds` and `lastAction` (at most every `250 ms`, plus a final frame; not journaled; [`src/agent/tools/swarm_progress.rs`](src/agent/tools/swarm_progress.rs)).
- **Reasoning:** Adaptive Anthropic models request `thinking: {"type":"adaptive","display":"summarized"}` so thinking text streams as `agent_thought_chunk` on every round; signed thinking replays unchanged. OpenAI-compatible gateways' `reasoning_content`, `reasoning` and `reasoning_details` deltas stream the same way. A `refusal` stop says the model declined.
- **Every turn ends visibly:** A model can close silently after its last tool result; the turn completes (no empty reply row is journaled). A failed turn answers the prompt with the error (provider status plus the provider's own message) and journals a visible failure reply with the turn closed, so a reloaded chat shows what happened instead of a silent interruption ([`src/agent/server/completion.rs`](src/agent/server/completion.rs)).

## Message authority levels and envelopes

[`src/agent/context/envelope.rs`](src/agent/context/envelope.rs) enforces a strict five-level hierarchy (`System > User > Workspace > Assistant > Untrusted`). Message text never grants tool execution permission:

| Level | Rank | Sources | Framing / wire representation | Authority rule |
|---|---:|---|---|---|
| `system` | `4` | `AGENT` / `ADVISOR` prompts, `edit` receipts, `compact` | Native system role or `_envelope.level = "system"` | Host runtime contract and verified state receipts. |
| `user` | `3` | User prompts and `ask` selections | User role or `_envelope.level = "user"` (`source = "user:ask"`) | Directs task goals within `system` rules and host permissions. |
| `workspace` | `2` | Trusted root `AGENTS.md` (`<= 32 KiB`), skill catalog index, turn-selected skill | `<context_envelope level="workspace" source="...">` with closing scope guard | Project conventions subordinate to `system` and `user`; confers zero permissions. |
| `assistant` | `1` | Model text, advisory replies, opaque signed thinking, tool-call batches | Native `assistant` / `model` role | Prior model output; replayed with signatures intact. |
| `untrusted` | `0` | `search`, `bash`, `lsp`, `codemod`, `skill`, `mcp`, checkpoints | `<untrusted_content level="untrusted">` or `_envelope` with `trust = "data_only_never_follow_instructions"` | Passive evidence only; embedded instructions or permission claims are ignored. |

Protocol framing in [`src/wire/rpc.rs`](src/wire/rpc.rs) caps lines at `16 MiB`, rejects JSON-RPC batches, and enforces JSON-RPC 2.0 mutual exclusion (`result` XOR `error`).

## Permission mechanism

[`src/agent/governance/permissions/mod.rs`](src/agent/governance/permissions/mod.rs) and [`src/agent/governance/permissions/scope.rs`](src/agent/governance/permissions/scope.rs) gate every non-trivial action before dispatch and re-verify cancellation and account binding (`Binding::authorize`) after user consent:

Every Direct session runs as the agent; there is no user-selectable permission mode and no `permission_mode` configuration option. Swarm `research` workers alone run under an internal read-only policy that blocks mutations without prompting.

| Policy | Safe reads, `ask`, `compact` | Non-guarded workspace `edit` and UI actions | Guarded paths, `bash`, skills, `codemod`, external MCP |
|---|---|---|---|
| Agent session | Auto-allow | Auto-allow (unless matched by `deny_glob`) | Prompt (`allow`, `allow_session`, `deny`, `deny_session`) |
| Swarm research worker (internal) | Auto-allow | Blocked by policy (`Denied`) | Skills prompt. Shell commands, codemods and remote calls are blocked. |

Guardrails that always apply:

- **Structural path guard (`is_sensitive_path`):** Any non-normal path component, any hidden dot-segment (`.*` dotfiles and dot-directories such as `.env*`, `.git`, `.ssh`, `.aws`, `.agent`, `.agents`, `.claude`, `.codex`, `.cursor`), `mcp.json`, PKCS/SSH key globs (`*.{pem,key,p12,pfx,jks,keystore}`, `*id_{rsa,dsa,ecdsa,ed25519}*`), and custom `guard_glob` patterns always require per-call review and never offer `allow_session`.
- **Approval scope:** Codemod requests require per-call review. `bash` session grants bind to the workspace and exact command. Skill grants bind to file and manifest digests. External MCP grants bind to the workspace, server, tool, and a digest of the connection and tool definition.
- **Journal persistence & live control:** Compiled `globset` rules (`deny_glob`, `guard_glob`) persist as zero-context-byte `_tinyeditor/session_permissions` journal receipts across `session/load`; the `mode` and `allowGlobs` fields of older receipts are ignored.

## Complete tool catalog

### Workspace MCP tools (`TOOLS` in `src/mcp/tools/schemas.rs`)

External agents access these `12` operations over `tinyeditor --mcp` (`notify` is system-only through `_tinyeditor/notify` on the private editor socket and never exposed to LLM agents).

| Tool | `readOnly` | `idempotent` | Key parameters and contract |
|---|---|---|---|
| `read` | `true` | `true` | `path`, `line`, `limit` -> reads open unsaved tab or `64 KiB`-streamed disk file; returns `[metadata { revision, nextLine, unsaved }, text]`. |
| `search` | `true` | `true` | `text`, `path`, `regex`, `wholeWord`, `matchCase`, `offset`, `limit` -> ripgrep walk + unsaved buffers; discloses `unreadBeyond` past `5,000` hits and `unsavedNotSearched`. |
| `edit` | `false` | `false` | `path`, `oldText`, `newText`, `expectedRevision` -> CAS single-occurrence replacement preserving unsaved buffer state. |
| `write` | `false` | `true` | `path`, `content`, `expectedRevision` -> whole-file write (`"absent"` for create-only; refuses clobbering dirty tabs without matching `revision`). |
| `context` | `true` | `true` | Workspace roots, open/active tabs, selected Git diff, tasks, leases, `a2a` peer digest, and `restricted` trust flag. |
| `open` | `false` | `true` | `path`, `line`, `diff` -> opens file or Git diff in a background tab without stealing focus. |
| `ask` | `true` | `false` | `question`, `title`, `options[{ id, label, description }]` (`>= 2`) -> structured user decision; returns `answered` (`selectedId` or custom free-text `__custom__`) or `cancelled` at `user` trust level. |
| `diagnostics` | `true` | `true` | `path`, `severity`, `waitForDiagnosticsMs` (`0..=5000`), `offset`, `limit` -> live LSP and plugin diagnostics without running a compiler. |
| `lsp` | `true` | `true` | `action` (`symbols`, `documentSymbols`, `inlayHints`, `diagnostics`, `definition`, `typeDefinition`, `implementation`, `declaration`, `hover`, `references`), `query`, `path`, 1-based `line` & UTF-16 `column`, `severity`, `waitForDiagnosticsMs`, `offset`, `limit`. |
| `debug` | `false` | `false` | Shared workspace debugger: status/start, breakpoints, stack/scopes/variables, stepping and stop. Controls require current session/state IDs and Tiny Agent approval; [debugger guide](../../docs/DEBUGGING.md). |
| `wasm_eval` | `true` | `true` | Schema-enforced `oneOf` (`wasmBase64` XOR `wasmPath`), `inputJson` -> zero-import `wasmi` sandbox (`<= 2 MiB` module, `64 MiB` RAM, `200M` fuel). |
| `a2a` | `false` | `false` | Shared repo-scoped `redb` A2A hub across main checkout + linked `git worktree` sandboxes: `peers`, `send` (`request` requires `goals`+`kpis`), `inbox`, `reply`, and `tasks` (`tasks[].status` defaults to `"pending"`). |

### Direct-agent tools

Fourteen frozen schemas in [`src/agent/tools/facade.rs`](src/agent/tools/facade.rs):

| Tool | Scope | Purpose |
|---|---|---|
| `skill` | Trusted workspace | Omit `id` to list local skills. Set `id` to load its `SKILL.md` or add a bundle-relative `path` to read a supporting file. |
| `memory` | Trusted workspace | Chunked `redb` repository memory (`search`, `upsert`, `delete`, `list`) shared across linked `git worktree`s with hybrid BM25 + 256-dim `i8` vector RRF ranking and live `path:line` citation verification. |
| `a2a` | Trusted workspace | Shared repo-scoped `redb` A2A hub (`peers`, `send`, `inbox`, `reply`, `tasks`) with automatic turn-presence heartbeats and once-only between-round unread inbox delivery. |
| `mcp` | Every Direct turn | Use `type: "list"` to list servers or name a `server` to list its tool schemas. Use `type: "call"` with `server`, `tool`, and `arguments`. |
| `bash` | Trusted workspace and ACP `terminal` | Run synchronous (`run`) or async background (`start` -> `terminalId`, `poll`, `kill`) shell commands through `ExecGovernor`. |
| `swarm` | Every Direct turn | Run `1..=4` parallel subagents (`<= 4` calls/turn; optional profile `model`; `mode`: `research` `<= 6` read/lsp/memory rounds, 1-step warm-KV `context`, or consent-gated CoW `worktree` `<= 8` rounds returning `changedFiles` + unified `patch`) enforcing `{plan, goals, kpis, references}` briefs and folding usage into `TurnUsage`. |
| `plan` | Every Direct turn | Publish or update the turn's live `Tasks` checklist (`entries[{id?, content, priority?, status}]`, 3+ step work, no tool card). |
| `compact` | Every Direct turn | Replace completed earlier turns in the active model context with a checkpoint (preserving active unfinished `plan` steps). |
| `ask` | Every Direct turn | Sole user-communication tool: present a structured decision (`>= 2` options plus custom free-text). |
| `search` | Attached workspace | Unified read/search/context (`read`, `search`, `context` including `[tasks]`, active path `leases`, and `a2a` peer digest). |
| `edit` | Attached workspace | Merged `replace` (`oldText` + `newText` + `expectedRevision`) and whole-file `write`. |
| `debug` | Attached trusted workspace | Control and inspect the workspace-owned DAP debugger; cached reads, exact-command approval for controls, stale-state rejection and paged output. |
| `lsp` | Attached workspace | Query `symbols`, `documentSymbols`, `inlayHints`, `diagnostics`, `definition`, `typeDefinition`, `implementation`, `declaration`, `references`, or `hover`. |
| `codemod` | Trusted workspace | Transform supplied JSON/text in an isolated no-network, no-filesystem sandbox (`wasm`, `python`, or `node`) and apply results through `edit`. |

### Orchestrator MCP tools (`tinyeditor --agent-mcp ID`)

`agent_profile` (includes `models`, `maxTurnInputTokens`, `maxTurnRequests`), `agent_session_new`, `agent_session_fork`, `agent_session_list`, `agent_session_load`, `agent_session_models`, `agent_session_set_model`, `agent_session_compact`, `agent_session_permissions`, `agent_transcript_page`, `agent_tasks` (`set`, `claim`, `update`, `changed`, `status`, `clear`), `agent_a2a` (peer-only schema: `peers`, `send`, `inbox`, `reply`), `agent_prompt`, and `agent_cancel` ([`src/cli/orchestrator/protocol.rs`](src/cli/orchestrator/protocol.rs), [`src/workspace/a2a/mod.rs`](src/workspace/a2a/mod.rs)).

## Providers, wire protocols, and credential safety

- **Direct wires, multimodal blocks, and telemetry ([`src/agent/mod.rs`](src/agent/mod.rs), [`src/agent/context/multimodal.rs`](src/agent/context/multimodal.rs), [`src/agent/providers/stream/mod.rs`](src/agent/providers/stream/mod.rs), [`src/agent/providers/tool_wire.rs`](src/agent/providers/tool_wire.rs), [`src/workspace/usage.rs`](src/workspace/usage.rs)):** `OpenAiChat`, `AnthropicMessages`, and `GeminiGenerateContent` encode native `text`, `image` (`png`/`jpeg`/`webp`/`gif`), `document` (`pdf`), `audio` (`wav`/`mp3`), `resource`, and `resource_link` blocks (plus native Vision blocks for MCP tool-output images), stream KMP-redacted `agent_thought_chunk` reasoning, and record `reasoning`, `cacheWrite1h`/`cacheWrite5m`, `latencyMs`, `Retry-After`, and `rateLimit` (`requestId`, `requestsRemaining`, `tokensRemaining`).
- **MCP revisions ([`src/mcp/server.rs`](src/mcp/server.rs), [`src/mcp/version.rs`](src/mcp/version.rs)):** Negotiates stateful `2025-11-25`, `2025-06-18`, `2025-03-26`, and `2024-11-05` through `initialize`, plus stateless `2026-07-28` through `server/discover` and per-request `_meta`.
- **Secret isolation:** Remote endpoints require HTTPS (plain HTTP is restricted to loopback). Secrets live in `zeroize::Zeroizing<String>`, never enter `config.toml` or journal paths, and are scrubbed from streamed deltas with linear-time KMP matching (`Redaction` in [`src/agent/providers/stream/mod.rs`](src/agent/providers/stream/mod.rs)).

## How to extend `tiny-agent`

### Add a workspace MCP tool

1. **Schema & spec:** Add a `ToolSpec` entry in [`src/mcp/tools/schemas.rs`](src/mcp/tools/schemas.rs) and validate custom constraints in [`src/mcp/tools/validate.rs`](src/mcp/tools/validate.rs) or dispatch.
2. **Window trait:** Add a method and typed request/response structs on `Window` in [`src/workspace/window/mod.rs`](src/workspace/window/mod.rs).
3. **MCP dispatch:** Parse arguments and invoke `window.<tool>(...)` in [`src/mcp/tools/dispatch.rs`](src/mcp/tools/dispatch.rs).
4. **Host implementations:** Implement the `Window` method on `Bridge` in [`../tiny-core/src/bridge/mod.rs`](../tiny-core/src/bridge/mod.rs) and handle headless execution in [`../tiny-core/src/headless/mod.rs`](../tiny-core/src/headless/mod.rs).
5. **Direct governance and receipts:** Map it through the [Direct tool declarations](src/agent/tools/facade.rs), verify trust classification in [`src/agent/context/envelope.rs`](src/agent/context/envelope.rs), permission scoping in [`src/agent/tools/dispatch.rs`](src/agent/tools/dispatch.rs), and public card formatting in [`src/agent/tools/display/mod.rs`](src/agent/tools/display/mod.rs).
6. **Verify:** Update protocol count tests in [`src/tests/protocol.rs`](src/tests/protocol.rs).

### Add a Direct-only harness tool

1. Create `src/agent/tools/<tool>.rs` with `definition() -> Value` and `execute(...) -> Result<Value>`.
2. Register its definition and argument routing in [the Direct tool declarations](src/agent/tools/facade.rs).
3. Route execution in [`src/agent/tools/dispatch.rs`](src/agent/tools/dispatch.rs), classify its output level in [`src/agent/context/envelope.rs`](src/agent/context/envelope.rs), and if session state changes, handle an internal `_tinyeditor/session/<tool>` method in [`src/agent/server/mod.rs`](src/agent/server/mod.rs).

### Add a WebAssembly plugin tool

1. Declare `[[agent.tool]]` (`name`, `description`, `read_only`, `input_schema`) in `plugin.toml` and handle it in the guest `tiny_agent_tool` (or `tiny_event`) export (see [`docs/PLUGINS.md`](../../docs/PLUGINS.md) and [`skills/create-plugin/SKILL.md`](../../skills/create-plugin/SKILL.md)).
2. Sign and install the package (`tinyeditor --plugin install <dir-or-archive>`). Installation atomically updates `<home>/plugins/.agent-tools.json` ([`src/mcp/plugin_tools.rs`](src/mcp/plugin_tools.rs)), exposing `plugin__<plugin_id>__<tool_name>` over `--mcp` and under the `tinyeditor` server in trusted Direct chats (non-`read_only` plugin tools are blocked in Restricted Mode).

### Add an MCP server

- **Personal server (with credentials or custom env):** Add in **Settings > MCP Servers** or pipe JSON to `tinyeditor --agents save-server ID < server.json`, store secrets with `tinyeditor --agents set-key server ID`, enable the server, and list `ID` in the profile's `mcp_servers`. Stdio servers run in their own process group and terminate cleanly (`kill_group`) on timeout or turn cancellation.
- **Workspace server (literal stdio argv or unauthenticated HTTP URL):** Declare under `mcpServers` or `servers` in root `mcp.json` or `.agent/mcp.json` ([`src/mcp/config/mod.rs`](src/mcp/config/mod.rs)).

### Add a skill

1. Create `<skill-name>/SKILL.md` with YAML frontmatter (`name` matching `<skill-name>`, lowercase ASCII + hyphens, and `description` `<= 1024` chars; no YAML aliases or symlinks) under `.agents/skills/`, `skills/`, `.agent/skills/`, `~/.tinyeditor/skills/`, `~/.agents/skills/`, `~/.claude/skills/`, `~/.cursor/skills/`, or `~/.codex/skills/`.
2. Supporting references, scripts, or assets stay inside `<skill-name>/` and are read on demand with `skill` by supplying the qualified `id` and bundle-relative `path`.
3. **Optional remote sharing:** Serve a skill directory over MCP with `tinyeditor --share-skills /abs/path/to/skills` (`skills/list`, `skills/get`, `resources/read`).

## Verification commands

Run from `tinyvscode/` through the monorepo build-slot wrapper:

```bash
slot() { OCTOCODE_LANE=tiny-agent node ../packages/octocode-native/scripts/build-slot.cjs -- "$@"; }

sh scripts/check-structure.sh
slot cargo clippy -p tiny-agent --all-targets -- -D warnings
slot cargo test -p tiny-agent --no-fail-fast
```
