---
status: Proposed
question: How should lspSearch answer the first call to a language server that is still loading a large workspace, for every language server, built-in or added in lsp-servers.json?
---

# lspSearch cold start: answer within the client's limit, reuse saved outlines, warm earlier, load fetched code light

A first `lspSearch` call to a language server that is still loading must return within the MCP client's limit, with a retryable reply that says what the server is doing; outlines and workspace symbols the server already gave for unchanged code come from disk while it loads; the server starts at the agent's first look at the project; and code Octocode fetched loads without its dependencies. Each change works for every language server, including one a user adds in `lsp-servers.json`; rust-analyzer is the measured example.

## Summary

- **F1:** a first call never outlives the call's reply budget (50 s on MCP, below the 60 s tool limit of Codex and Cursor's agent): every wait (server start, project load, request) honours the call deadline, and the reply names the server's open `$/progress` work, such as `Indexing 42%, 38 s so far`.
- **F2:** `documentSymbols` and `workspaceSymbol` answers persist on disk, keyed by the server's identity and the content they depend on; while the server is not ready, an unchanged file's outline or an unchanged workspace's symbol answer comes from disk at once, labelled.
- **F3:** prewarm `targeted` (the default) also starts a server when a reply lists a project manifest (`Cargo.toml`, `package.json`, `go.mod` and the rest of the route table), so the first look at a project (`structureSearch`) starts its server.
- **F4:** a workspace under Octocode's fetched-code area (clones, materialized trees, URL captures; reachable only with `lsp.trustFetchedCode`) starts its server with a light first load: rust-analyzer gets `cargo.noDeps`, and a custom server gets the `fetchedInitializationOptions` its `lsp-servers.json` entry declares.
- **F5:** `octocode-graph` builds keep working and gain F1's phase-named replies and F4's light load through the `lspSearch` calls they make.

## Problem and context

The sanity runs of 2026-11-27 timed out a first `lspSearch` at about 49 s three times, while the same call later in the session answered in 0.2–17 s. On a developer machine the load itself is short: rust-analyzer reached quiescence in 14–16 s on `packages/octocode-native` and 5.5 s on rust-analyzer's own repository (measurements below). The long waits come from conditions agents meet: cold disk caches, a fresh clone whose dependencies `cargo metadata` must download first (12.8 s instead of 5.5 s with an empty cargo cache), a busy machine, and slow servers (`jdtls` gets 120 s).

Three code facts make the slow case worse than it has to be:

- The readiness wait runs on its own clock and ignores the call deadline: `wait_for_project_readiness` waits up to `readiness_timeout` (60 s for Rust, 120 s for Java) ([status.rs][status], [pool.rs][pool]), and a pooled server's `initialize` is unbounded while the server reports progress ([lifecycle.rs][lifecycle]). The MCP reply budget is 50 s ([limits.rs][limits]); Codex stops a tool call at 60 s and drops progress notifications ([Codex MCP docs][codexmcp], [codex#28003][codexprogress]); Cursor's agent fails at about 60 s ([Cursor forum][cursor60]). A reply that arrives after the client gave up teaches the agent nothing.
- The timeout reply cannot say what the server is doing: the progress tracker keeps only token counts, not titles, messages or percentages ([progress.rs][progress], [tasks.rs][tasks]).
- Answering early is not a fix. Before the workspace loads, rust-analyzer answers with an empty default result ([dispatch.rs][radispatch], [PR #17850][ra17850]); measured, a definition and a references request sent right after opening the file came back empty in 0.04 s, while the same requests after quiescence returned 1 and 2 locations. Sending once the crate graph is built gained 0.1–2 s and once came back `ContentModified`. `lspSearch` already waits for the real load; that stays.

Other agent tools: Serena starts its servers on project activation and offers `serena project index`, which "pre-caches symbol information provided by the language server(s)" and updates it when files change ([Serena workflow][serena]); `mcp-language-server` waits a fixed one second ([client.go][mcpls]); opencode starts on file open behind a fixed 45 s initialize timeout that breaks rust-analyzer on large repositories ([opencode#25635][opencode]). rust-analyzer persists nothing across restarts: serialization "is planned but not done yet. You can have your own cache" ([rust-analyzer discussion #21682][ra21682]).

## Goals and scope

- Goal: on MCP, every first `lspSearch` call returns within the call's reply budget, for every language server, with a reply that names the server's current work when it is not ready.
- Goal: a document outline or workspace-symbol answer for unchanged code is available while its server loads, across restarts, without the server's help.
- Goal: the server of a project starts at the agent's first look at it, not at its first `lspSearch`.
- Goal: a fetched checkout loads without downloading its dependencies, where the server supports that.
- Constraint: no change to the tool contract (core 21.4.2 is published): no new partial reason, no new input field, no description change. New wording goes in `warnings` and existing reasons (`languageServerIndexing`).
- Constraint: the CLI keeps its unbounded wait (no reply budget applies there).
- Out of scope: caching definitions, references or call hierarchy (they depend on files other than the one asked about); changing rust-analyzer's own indexing.

## Features

| F | Consumer | Before → after | Example | Accepted by |
|---|---|---|---|---|
| F1 | MCP agent | A first call to a loading server could wait 60–120 s and be cut off by the client → it returns by the reply budget with `languageServerIndexing`, a retry, and the server's open work | `lspSearch definition` on a cold Java project returns at about 49 s: `jdtls is still working: Importing Maven project (40%); 47 s so far` | V1, V2 |
| F2 | Agent, after a restart | An outline on a cold server waited for the whole load → an unchanged file's outline answers at once from disk, labelled; a changed file waits as before | `lspSearch documentSymbols src/lib.rs` right after a restart answers in under a second with the saved outline | V3, V4 |
| F3 | Agent | The server started on the first search hit or the first lspSearch → it starts when a reply names a project manifest | `structureSearch` listing `Cargo.toml` starts rust-analyzer in the background | V5 |
| F4 | User who trusts fetched code | A clone loaded with all its dependencies (network, minutes) → rust-analyzer loads it with `cargo.noDeps`; a custom server applies its `fetchedInitializationOptions` | A clone of rust-analyzer loads in 4.2 s instead of 12.8 s; answers carry a warning that dependencies were not loaded | V6 |
| F5 | octocode-graph user | Graph builds with `lsp` keep their behavior → they gain F1 and F4 | `octocode-graph build . --lsp smart` on a trusted clone uses the light load | V7 |

## Proposed design

**F1: the call deadline bounds every wait.** `open_leased` already derives `load_deadline()` from the call's deadline minus a one-second reserve. The same deadline caps the pooled `initialize` wait (the supervisor keeps the server starting; the caller stops waiting) and `wait_for_project_readiness` (its budget becomes the smaller of the language budget and the time left). When a wait ends at the deadline with work open, the reply is today's `still_indexing` row (status `empty`, `languageServerIndexing`, `related` rerun), with one warning built from the tracker's snapshot: `<server> is still working: Indexing (42%: 340/812), Roots Scanned; 38 s so far. The work continues in the background; retry this call.` A server that reports no progress gets `<server> has not reported its work yet; 38 s so far.` The CLI has no deadline and keeps the full budgets.

The tracker keeps, per open token, the `begin` title, the latest `report` message and percentage, and the begin time, bounded by the existing 512-token cap. `experimental/serverStatus` stays a synthetic token, shown as `<server> reports it is not quiescent` with its `message` when present.

**F2: a saved answer for unchanged code.** A new persistent store, `cache/lsp-symbols-v1` under the Octocode home (persistent storage only, pruned by the existing maintenance), keeps raw LSP answers:

- `documentSymbols`: key = server identity + workspace root + file path + SHA-256 of the file's bytes.
- `workspaceSymbol`: key = server identity + workspace root + query + a workspace fingerprint: SHA-256 over (relative path, size, modification time) of the files with the server's extensions under the root, using the same ignore rules as the scope walk, bounded to 20,000 files and 500 ms (past the bound, no caching).
- Server identity = the resolved command path, its size and modification time, its arguments and its initialization options: a new binary or option set misses.

On a call: when the pool has no ready client for that server and the key hits, the reply renders the saved answer through the same rendering path as a live one, adds the warning `Answered from the outline saved for this unchanged file; the language server is still loading.` (or the workspace equivalent), and warms the server in the background. A ready server always answers live; a complete live answer overwrites the entry. Any server works: the key never names a language.

**F3: manifests start servers.** In `targeted` mode, a local reply row (any local tool, `structureSearch` included) whose file is a project manifest warms that project's server once: the manifest names come from the route table's root markers (built-in) and `rootMarkers` of `lsp-servers.json` entries; the warmed file is the first source file of that server's extensions under the manifest's directory, found by the bounded walk prewarm already uses. The existing limits hold: at most 3 servers starting, one per server, a 30 s cooldown.

**F4: light first load for fetched code.** Fetched-code roots are known even when `lsp.trustFetchedCode` lets servers open them (today the list empties when trusted). A server whose workspace root lies under one starts with its light options: built-in rust-analyzer adds `{"cargo":{"noDeps":true}}`; a `lsp-servers.json` entry may declare `fetchedInitializationOptions`, merged over its `initializationOptions`. Each answer from such a server carries the warning `This fetched checkout was loaded without its dependencies; names defined in other packages may have no location.`

**F5: graph.** Graph builds call `lspSearch` `callers`/`callees` through the engine CLI, so they get F4's light load and F1's phase wording without graph changes (the CLI has no deadline, so F1's cap does not apply there).

Compatibility: no tool contract change; one config contract change (the `lsp.prewarm` description); one `lsp-servers.json` field added (optional). Security: the cache holds outlines and symbol names of local files under the Octocode home, owner-only like the other caches; memory storage writes nothing.

## Decisions and reasoning

**D1: bound waits by the call deadline, not by a new setting.** Evidence: the MCP reply budget (50 s) already exists and sits under the clients' 60 s limits; the readiness wait is the only part that ignores it. Reasoning: one budget for the whole call keeps the rule simple and the CLI unchanged. Rejected: an `lsp` setting for the first call's wait (the config contract has no numeric type; an enum adds surface no measurement asked for). Reverses if: a client with no limit (Claude Code) shows agents that do better waiting past 50 s than retrying.

**D2: keep waiting for the real load; do not answer early.** Evidence: empty default answers before the workspace loads ([dispatch.rs][radispatch]); measured early answers empty; answering after the crate graph gained 0.1–2 s and once returned `ContentModified`. Rejected: phase-aware early answering.

**D3: cache only answers whose inputs the key can name.** Evidence: an outline depends on one file; a workspace-symbol answer on the workspace's files and the query. Rejected: caching definitions, references and call hierarchy (their inputs span files the key cannot bound cheaply). Reverses if: a workspace fingerprint proves cheap and exact enough for location queries too.

**D4: manifests, not every file in a tree listing.** Evidence: a tree lists files of many languages; starting servers for each costs 1–4 GB apiece (2.0–3.9 GB measured for rust-analyzer). Rejected: warming on every `structureSearch` row (`all` keeps that).

**D5: light load only for fetched code.** Evidence: `cargo.noDeps` loaded rust-analyzer's repository in 4.2 s against 12.8 s with an empty cargo cache, and 0.8 GB against 2.0 GB, with the same in-workspace answers; dependency names lose their location. Rejected: light load for the user's own workspace (they expect dependency navigation).

## Risks and mitigations

- A saved outline from a different server build: the identity includes the binary's size and modification time and the options; any change misses.
- A stale workspace-symbol answer: the fingerprint covers every file with the server's extensions; past the bound the cache is off for that workspace.
- Prewarm costs memory: unchanged caps (3 starting, cooldown); manifests dedupe to one start per server.
- `noDeps` answers missing dependency locations: every such answer carries a warning; only fetched code, only when trusted.

## Tasks and rollout

| T | What | Where | Serves | Depends on | Done when | State |
|---|---|---|---|---|---|---|
| T1 | Progress tracker keeps title, message, percentage and begin time per open token; `snapshot()` | `engine/src/lsp/transport/progress.rs`, `connection/tasks.rs` | F1 | — | V1 tracker tests pass | done |
| T2 | Call deadline caps the `initialize` wait and `wait_for_project_readiness` | `engine/src/lsp/client/status.rs`, `engine/src/lsp/pool.rs`, `tool-lsp/src/lsp_search/session.rs` | F1 | — | V2 | done |
| T3 | `still_indexing` and timeout replies name the open work | `tool-lsp/src/lsp_search/failure/rows.rs`, `failure.rs` | F1 | T1, T2 | V1 | done |
| T4 | `cache/lsp-symbols-v1` store, identity and fingerprint; read before the session waits, write after complete live answers | `runtime-base/src/cache.rs`, `tool-lsp/src/lsp_search/symbol_cache.rs`, `page.rs`, `runtime/src/runtime/engine/construction.rs` | F2 | — | V3, V4 | done |
| T5 | Manifest rows warm their project's server in `targeted` | `tool-lsp/src/lsp_search/prewarm.rs`, `runtime/src/runtime/domain_dispatch.rs`, config contract description | F3 | — | V5 | done |
| T6 | Fetched-code roots known when trusted; rust-analyzer `noDeps`; `fetchedInitializationOptions`; answer warning | `engine/src/lsp/config/*`, `runtime/src/runtime/engine/construction.rs`, `tool-lsp` rows | F4 | — | V6 | done |
| T7 | User docs and architecture notes | `docs/CONFIGURATION.md`, `docs/OCTOCODE_TOOLS.md`, `packages/octocode-native` architecture docs | F1–F5 | T1–T6 | `docs:verify` passes | done |
| T8 | Release build of every platform and the live checks below | `$DEV build:publish` | F1–F5 | T1–T7 | V1–V7 on the release binary | todo |

Rollout ships with the next release. Rollback: revert; the cache directory is versioned (`-v1`) and pruned by maintenance, so an old binary ignores it.

## Validation and success

| V | Feature | Given | When | Then |
|---|---|---|---|---|
| V1 | F1 | a server whose project load never ends, reporting `$/progress` with a title and percentage | an MCP-budgeted `lspSearch` call | it returns before the deadline with `languageServerIndexing` and a warning naming the title and percentage |
| V2 | F1 | a server whose `initialize` or load outlasts the deadline (fake server; real `jdtls` on a Maven project) | the first MCP call | the call returns by the reply budget; a retry after the load answers |
| V3 | F2 | an outline answered live, then a fresh pool whose server takes 10 s to start | `documentSymbols` of the unchanged file | it answers in under a second from disk, with the saved-outline warning, identical rows |
| V4 | F2 | the same file edited | `documentSymbols` | no saved answer is used; the live answer replaces the entry |
| V5 | F3 | `targeted` prewarm | a `structureSearch` reply lists `Cargo.toml` (or a custom server's root marker) | the matching server starts once in the background |
| V6 | F4 | `lsp.trustFetchedCode=true`, a clone under `<home>/clones` | rust-analyzer starts for it | its options include `cargo.noDeps:true`, a custom server's `fetchedInitializationOptions` are merged, answers carry the warning |
| V7 | F5 | the graph package | `octocode-graph build` with `lsp smart` on a workspace | the build completes as before (e2e 35/35) |

## Open questions

- Non-blocking (Q1): Claude Code has no per-call timer over stdio; whether its agents do better with a longer first wait than with a retry is unmeasured. Settles it: the same cold task on Claude Code with the cap and without. Owner: native maintainers.
- Non-blocking (Q2): whether to extend the saved answers to definitions with a per-file dependency fingerprint. Settles it: a measurement of fingerprint cost on large workspaces. Owner: native maintainers.

## Sources

- [status.rs][status], [pool.rs][pool], [lifecycle.rs][lifecycle], [progress.rs][progress], [tasks.rs][tasks], [limits.rs][limits]: Octocode native engine at the `octocode-20.0.0` working tree.
- [rust-analyzer dispatch.rs][radispatch], [rust-analyzer PR #17850][ra17850], [rust-analyzer discussion #21682][ra21682]
- [Codex MCP docs][codexmcp], [openai/codex#28003][codexprogress], [Cursor forum: 60 s agent tool timeout][cursor60]
- [Serena project workflow][serena], [mcp-language-server client.go][mcpls], [anomalyco/opencode#25635][opencode]
- Measurements (2026-11-28, Apple M-series): `ra_probe.py` against rust-analyzer 1.99 with Octocode's headless options on `packages/octocode-native` (quiescent 14.3–15.9 s, peak 3.7–3.9 GB) and a shallow clone of rust-lang/rust-analyzer at efc6ca7 (5.5–5.7 s, 1.9–2.1 GB; empty `CARGO_HOME` 12.8 s; `cargo.noDeps` 4.2 s, 0.8 GB).

[status]: ../../packages/octocode-native/crates/engine/src/lsp/client/status.rs
[pool]: ../../packages/octocode-native/crates/engine/src/lsp/pool.rs
[lifecycle]: ../../packages/octocode-native/crates/engine/src/lsp/client/lifecycle.rs
[progress]: ../../packages/octocode-native/crates/engine/src/lsp/transport/progress.rs
[tasks]: ../../packages/octocode-native/crates/engine/src/lsp/transport/connection/tasks.rs
[limits]: ../../packages/octocode-native/crates/runtime-base/src/execution/limits.rs
[radispatch]: https://github.com/rust-lang/rust-analyzer/blob/efc6ca74690b36e0b13961537ce043db912363f9/crates/rust-analyzer/src/handlers/dispatch.rs
[ra17850]: https://github.com/rust-lang/rust-analyzer/pull/17850
[ra21682]: https://github.com/rust-lang/rust-analyzer/discussions/21682
[codexmcp]: https://developers.openai.com/codex/mcp
[codexprogress]: https://github.com/openai/codex/issues/28003
[cursor60]: https://forum.cursor.com/t/agent-acp-mcp-tools-call-times-out-at-60s-with-no-way-to-configure-it/163925
[serena]: https://oraios.github.io/serena/02-usage/040_workflow.html
[mcpls]: https://github.com/isaacphi/mcp-language-server/blob/main/internal/lsp/client.go
[opencode]: https://github.com/anomalyco/opencode/issues/25635
