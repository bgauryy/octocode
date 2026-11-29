---
status: Proposed
question: What did the last production pass fix before v20 ships, which decisions remain with the owner, and in what order does the release go out?
---

# v20 release readiness: last production fixes

The tree is release quality: every gate passes, the 8 platform binaries build, and the release binary answers every tool in 7 MCP configurations and over the CLI. Shipping waits on owner steps only: publish core 21.4.2, drop the local core link, commit, settle the merge gate of [PR #476][pr476] (Q1), then publish in dependency order.

## Summary

Decision: ship v20 from the current tree after the owner steps in [Tasks and rollout](#tasks-and-rollout). The fixes below remove the defects that a new user, an upgrader and an agent hit first, and they are verified on the release binary.

- F1: a new user without a GitHub token is told how to add one, in the MCP log, in every anonymous GitHub reply, and after `octocode-mcp install`.
- F2: anonymous paging and retries work where no credential store is usable (CI, containers, a fresh home).
- F3: `octocode-mcp install` keeps the env variables a user added and reports whether a token is present.
- F4: agent-facing text the Haiku 5.5 review found ambiguous is reworded (core 21.4.2).
- F5: the graph MCP server serves the resources its tool descriptions name, and its text output lists `files` rows.
- F6: the VS Code extension's Start Server lists the local tools, and Install for All Clients includes the running editor.
- F7: a debug binary staged where a release binary belongs fails the output check.
- F8: the README's IDE install buttons turn the local tools on, so the quick-start check passes.
- F9: `install --check`, `install --dry-run` and v19 tool names in tool lists tell the user what is wrong.
- F10: 25 user pages and 18 skills corrected; 138 of the 156 static analysis alerts the PR raised are fixed in code.

## Problem and context

A sanity matrix (7 MCP configurations plus the CLI), a Claude Haiku 5.5 review of the served context, four doc reviews, a PR review and dogfooding of 20 skills ran against the v20 tree on 2026-11-27. They found:

- Without a token, nothing told the user or the agent that GitHub tools ran anonymously (60 requests an hour, public repositories, no code search); the one existing notice fired only when the credential store was unavailable ([resolver.rs][resolver]).
- In that headless case every `next` cursor and retry of an anonymous reply failed with `responseSnapshotExpired`: resuming a saved reply checked the identity in inspection mode, which reports the store failure instead of the anonymous identity the request used ([call.rs][call]).
- `octocode-mcp install --force`, which the install output itself suggests, rebuilt the entry's `env` and deleted a token the user had added ([apply.rs][apply]).
- The README's one-click buttons and `octocode-mcp` README installed a 7-tool server, then asked the agent to read a file with `localFetch`, which that server does not list.
- `$DEV gates` runs `build:dev`, which copies the 264 MB debug binary over the staged darwin-arm64 release binary; `check-outputs --all` still reported "Build outputs verified".

## Prerequisites

| P | What must hold | Check | Owner |
|---|---|---|---|
| P1 | `@octocodeai/octocode-core` 21.4.2 is on npm | `npm view @octocodeai/octocode-core@21.4.2 version` prints 21.4.2 | repository owner |
| P2 | npm publish rights for every package, and a settled merge path for PR #476 (Q1) | `npm whoami`; Q1 answered | repository owner |

## Features

| F | Consumer | Before → after | Example | Accepted by |
|---|---|---|---|---|
| F1 | New MCP user, their agent | No signal → stderr notice after start; a warning in each anonymous GitHub reply; install next steps | `octocode-mcp mcp` with no token logs `[octocode-mcp] No GitHub token found: …` | V1 |
| F2 | Agent in CI or a container | Every anonymous cursor expired at once → cursors and retries resume | `{"cursor":"…"}` after an anonymous `ghSearchRepo` returns the next page | V2 |
| F3 | User reinstalling | `--force` deleted the entry's `GITHUB_TOKEN` → it is kept; `--json` carries `githubToken` | `install --ide cursor --force` keeps `env.GITHUB_TOKEN` | V3 |
| F4 | Agent | Contradictory or terse sentences → reworded | lspSearch's `policy` refusal reads as a reroute | V4 |
| F5 | Graph MCP client | Text `files` rows printed "undefined rows" → rows list `path:line` (resource pass-through, added the same day, left with F11) | `query_graph` `files` rows cite `path:line` | V5 |
| F6 | VS Code user | Start Server without local tools; bulk install skipped the editor → both fixed | Install for All Clients writes the editor's own `mcp.json` | V6 |
| F7 | Release owner | A debug binary passed `check-outputs` → it fails | `check-outputs --all` after `build:dev` exits non-zero | V7 |
| F8 | README reader | IDE buttons installed 7 tools → local tools on | The Cursor button's entry carries `OCTOCODE_ENABLE_LOCAL=true` | V8 |
| F9 | User with a broken setup | Silent or misleading → named fix | `install --check` without `npx` on PATH warns; `TOOLS_TO_RUN=ghSearch` names ghSearchCode, ghSearchRepo and ghStructure | V9 |
| F10 | Every reader, static analysis | Stale or wrong docs, skill defects, 156 PR alerts → corrected; 18 alerts left as false positives | `docs/AUTHENTICATION.md` states the token order the code applies | V10 |
| F11 | Graph MCP client, agent | Two ways to build a graph: the saved-graph tools beside the engine's `graphBuild` and `graphQuery` passed through from `octocode-mcp __graph mcp`, which hung `tools/list` when an off switch made the engine refuse → the graph package's MCP server lists only its six saved-graph tools and starts no engine; the engine's graph selector has no `mcp`; `graphBuild` and `graphQuery` stay graph CLI commands | `npx -y @octocodeai/octocode-graph mcp` lists `build_graph` … `link_graph`; `octocode-mcp __graph mcp` exits 2 | V12 |
| F12 | Chrome DevTools user | `dev-check --url …` without `/cli` printed the MCP usage; Node 25 warned `EBADENGINE`; the code changed after 0.4.1 → the word runs the command; Node 24.15 or later; version 0.4.2 | `npx -y @octocodeai/octocode-chrome-devtools dev-check --help` | V13 |
| F13 | Every installer, MCP client | Node floors differed (`>=22` for `octocode-mcp`, `^24.15.0` for most workspaces, none for the plugins) → every Node package and the desktop manifest say `>=24.15.0`; the installer warning and docs say Node.js 24.15 or later | `npm install -g octocode-mcp` on Node 22 warns `EBADENGINE`; on Node 26 it does not | V14 |

## Proposed design

- **Token guidance (F1).** [token_notice.rs][notice] builds two notices: the server's, which shows the common `"env"` shape, and install's, which names `GITHUB_TOKEN=<token> npx -y octocode-mcp install --ide <id> --pass-env --force` so the token lands in that client's own format. The MCP server runs the token lookup after `initialize` and only for the research package; a lookup that fails prints nothing ([mcp_server.rs][mcpserver], `github_token_found` in [auth.rs][auth]). Each anonymous request raises one `github-token-missing` result note, so every anonymous reply carries one warning however many rows it sends ([resolver.rs][resolver]). The guide is [GitHub token for MCP](../CONFIGURATION.md#github-token-for-mcp); its URL is one literal in [recovery.rs][recovery].
- **Anonymous resume (F2).** `inspect_identity_with` maps `CredentialStoreUnavailable` to the anonymous identity, matching what a request selects ([resolver.rs][resolver]).
- **Install (F3).** `with_kept_env` adds each env variable of the replaced entry that the new entry does not set; `entry_has_token` counts a token already in the entry ([apply.rs][apply]).
- **Agent text (F4), owned by core.** lspSearch: the `policy` refusal is "a reroute, not a stop", and the absence rule is a sentence. The redacting searches say `maskedSpans` leaves counts exact. ghSearchCode names `data.commitSha`. clasify says the evidence and `mainGoal` go to TypeSafe. The shell route reads "the host's shell, if any". The local `commitSha` field says the lines are the work tree's. Pinned by core tests; surface ceilings 45,300 / 55,700 / 69,200 bytes with a dated entry in core's `docs/MCP_SURFACE_BUDGET.md`; longest instructions 4,085 of 4,096 characters.
- **Graph (F5, F11), VS Code (F6).** Graph tools are CLI commands: the graph launcher's MCP server serves only its saved-graph tools and starts no engine ([mcp-server.ts][graphmcp]), and the engine's graph selector has no `mcp`; `isGroupRow` stops `files` rows reading as `--group` rows ([query-group.ts][querygroup]). The extension spawns with `defaultLocalTools` and installs through one `targets()` list ([mcpProcess.ts][mcpprocess], [mcpInstaller.ts][mcpinstaller]).
- **Release guard (F7).** A debug build carries the `unsafe precondition(s) violated` panic text that release builds compile out; `check-outputs --all` and the release pack reject a staged binary that has it, and `build:dev` warns when it replaces a release binary.
- **Install buttons (F8), install checks (F9).** The IDE buttons' configs carry `OCTOCODE_ENABLE_LOCAL=true`. `install --check` accepts the native `octocode-mcp` entry (bare or with `mcp`) and warns when an entry's launcher is not on PATH; `--dry-run` reports `needsForce`; a v19 tool name in `TOOLS_TO_RUN` or `DISABLE_TOOLS` names its v20 tools.

## Decisions and reasoning

**D1: tell the agent in each anonymous reply, not in the instructions or once per runtime.** Evidence: an instructions block shown only without a token made the longest composition 4,460 characters against the 4,096 cut; MCP calls can run in the warm server, whose runtime several sessions share. Reasoning: a per-call note survives both, and the guidance costs one short warning only while the user has no token. Rejected: instructions (over the cut); once per runtime (a second session is never told). Reverses if: anonymous use becomes common enough that the repeated note costs more than it helps.

**D2: install merges the user's env into the entry it writes.** Evidence: `--force` deleted `GITHUB_TOKEN` while the next steps told the user to run it. Reasoning: what install sets still wins, and nothing a user added disappears. Rejected: refusing `--force` when env differs (blocks the documented upgrade path). Reverses if: a user needs install to remove a variable; then add an explicit flag.

**D3: `ghStructure` keeps `readOnlyHint: true`.** Evidence: `materialize` writes only into Octocode's own cache directory, as response caching does; the annotation describes effects on the user's environment. Rejected: `false`, which can make clients ask before every tree or refs call. Reverses if: a client relies on the hint for sandboxing writes. `ghCloneRepo` stays `false`: a checkout is a large artifact the user then works in.

**D4: the local `commitSha` is explained, not withheld.** Evidence: Octocode never runs git and reads `.git` files only ([checkout.rs][checkout]); telling an uncommitted file apart needs the index. Reasoning: the description now says the lines are the work tree's, cited as `path:line` on that HEAD. Reverses if: agents keep citing uncommitted lines as commit content.

**D5: IDE install buttons turn the local tools on; LM Studio, Goose and the desktop extension do not.** Evidence: the VS Code extension and both plugins already set `OCTOCODE_ENABLE_LOCAL=true`; an IDE opens a workspace, a chat app does not. Reverses if: users report the IDE default exposes files they did not expect.

## Risks and mitigations

- The repository links the sibling core until core 21.4.2 is on npm; `$DEV prepublish` refuses to publish in that state (T11). Mitigation: T11 resets the link and regenerates before any publish.
- Running `$DEV gates` or `build:dev` after the final build stages a debug darwin-arm64 binary. Mitigation: F7's guard; until it lands, rebuild with `yarn workspace @octocodeai/octocode-native build:target darwin-arm64`.
- The first `lspSearch` on a large Rust workspace can time out after about 49 s while rust-analyzer loads; a retry continues the load (Q3).

## Tasks and rollout

| T | What | Where | Serves | Depends on | Done when | State |
|---|---|---|---|---|---|---|
| T1 | Token notices, per-call warning, guide literal | cli `token_notice.rs`, `mcp_server.rs`; runtime-base resolver, `recovery.rs`; runtime `auth.rs` | F1 | — | V1 | done |
| T2 | Anonymous resume identity | runtime-base `resolver.rs`, `resolver/tests/call.rs` | F2 | — | V2 | done |
| T3 | Kept env, entry token, `githubToken` | cli `mcp_install/apply.rs`, `cli.rs` | F3 | T1 | V3 | done |
| T4 | Core wording, budgets, version 21.4.2 | `../octocode-mcp-host/packages/octocode-core` | F4 | — | V4 | done |
| T5 | `files` text rows (the resource pass-through was removed by T16) | `packages/octocode-graph/src/runtime` | F5 | — | V5 | done |
| T6 | Extension spawn env, bulk install targets | `packages/octocode-vscode/src` | F6 | — | V6 | done |
| T7 | Debug-binary guard in `check-outputs --all` and the release pack; a warning when `build:dev` overwrites a release binary | `packages/octocode-native/scripts`, `skills-dev/octocode-dev/scripts` | F7 | — | V7 | done |
| T8 | IDE deeplinks with local tools (Cursor, VS Code, VS Code Insiders, Kiro, Windsurf) | `README.md` | F8 | — | V8 | done |
| T9 | `install --check` launcher warning and native entry, dry-run `needsForce`, v19 names | cli `mcp_install`, runtime-base `config/resolver.rs` | F9 | T3 | V9 | done |
| T10 | Docs, skills, static analysis code fixes | `docs/`, package READMEs, `skills/` | F10 | — | V10 | done |
| T11 | Publish core 21.4.2; `$DEV setup --reset --install`; `$DEV contracts:regen` (no diff); `$DEV prepublish` passes | npm; root `package.json` | P1 | T4 | `npm view @octocodeai/octocode-core version` prints 21.4.2 and prepublish exits 0 | todo |
| T12 | Final build, gates, sanity rerun | `$DEV build:publish` | F1, F2, F3 | T7, T8, T9, T11 | V11 | todo |
| T13 | Commit and push both repos | git | P2 | T12 | `git status` clean, branch level with origin | todo |
| T14 | Merge PR #476 | GitHub | P2 | T13 | Q1 settled, PR merged | todo |
| T15 | Publish the 8 platform packages, then `octocode-mcp`, then `@octocodeai/octocode-graph` and both plugins; `@octocodeai/octocode-chrome-devtools` 0.4.2 has no Octocode dependency and can go at any point | npm | P2 | T14 | `npm view octocode-mcp version` prints 20.2.0; `npm view @octocodeai/octocode-chrome-devtools version` prints 0.4.2 | todo |
| T16 | Remove the graph launcher's engine MCP child, its tool and resource pass-through; drop `mcp` from the engine's graph selector and the package branch from its MCP server; list `mcp` in the graph CLI's own help; qualify the e2e script's `runQuery` and read its README anchor from the README | `packages/octocode-graph/src/runtime/mcp-server.ts`, `src/cli.ts`, `tests/chat.test.mjs`, `scripts/e2e.mjs`; cli `parse.rs`, `mcp_server.rs`, `mcp_server/{handler,listing}.rs`, `tests/mcp_server/graph_tools.rs`; docs | F11 | — | V12 | done |
| T17 | Route a first-argument word to the CLI; engines `>=24.15.0`; version 0.4.2 | `packages/octocode-chrome-devtools/bin`, `tests/unit/bin-routing.test.mjs`, `package.json`, `README.md` | F12 | — | V13 | done |
| T18 | the `engines` Node range `>=24.15.0` in 11 `package.json` files and `manifest.json`; installer warning, READMEs, guides and the upgrade note (v19 also ran on Node 22) | root and `packages/*/package.json`, `packages/octocode-mcp/manifest.json`, cli `mcp_install/apply.rs`, the v20 upgrade guide | F13 | — | V14 | done |

Critical path: T1 → T3 → T9 → T12 → T13 → T14 → T15; T11 (core on npm) joins at T12.

```mermaid
flowchart LR
  T1["done: T1 token notices"] ==> T3["done: T3 install env"]
  T3 ==> T9["done: T9 install checks, v19 names"]
  T4["done: T4 core text"] --> T11["T11 core 21.4.2 on npm, link reset"]
  T7["done: T7 debug-binary guard"] --> T12["T12 final build and checks"]
  T8["done: T8 IDE deeplinks"] --> T12
  T9 ==> T12
  T11 --> T12
  T12 ==> T13["T13 commit and push"]
  T13 ==> T14["T14 merge PR #476"]
  T14 ==> T15["T15 publish packages"]
```

Rollback: before T15 nothing reaches users. After it, move `latest` back to 19.1.0 for `octocode-mcp`, deprecate 20.2.0 and fix forward as 20.2.1: a published version is never reused.

## Validation and success

| V | Feature | Given | When | Then | Result |
|---|---|---|---|---|---|
| V1 | F1 | an empty home, no token | `octocode-mcp mcp` starts and GitHub tools run | the log holds the 4-line notice; each anonymous reply carries one warning | 7 of 7 anonymous replies warned; notice logged |
| V2 | F2 | the same headless home | a reply's `next` cursor is sent | the next page returns | 4 of 4 flows ok (were 0 of 6) |
| V3 | F3 | an entry with `GITHUB_TOKEN` | `install --force` runs | the token stays; `--json` has `githubToken` | cli tests pass |
| V4 | F4 | core and the served context | core tests and a Haiku 5.5 rerun of 9 tasks | tests pass; answers correct | 2,036 tests; 9 of 9 correct, $0.06 |
| V5 | F5 | the graph launcher | a text `files` query | `path:line` rows | 380 tests pass |
| V6 | F6 | the extension | Start Server; Install for All Clients | local tools listed; the editor's `mcp.json` written | 161 tests pass |
| V7 | F7 | a debug binary staged | `check-outputs --all` | exit non-zero naming the binary | fixture tests pass; real tree verified |
| V8 | F8 | the README | its IDE button configs are decoded | each carries `OCTOCODE_ENABLE_LOCAL=true`; docs:verify passes | 5 of 5 decoded; docs:verify passes |
| V9 | F9 | no `npx` on PATH; `TOOLS_TO_RUN=ghSearch` | `install --check`; server start | a launcher warning; the v20 successors named | cli 540 tests and runtime-base tests pass |
| V10 | F10 | the docs, skills and PR alerts | docs:verify, skills:check, static analysis on the pushed head | all pass; 18 open alerts, each a written false positive | passed; 156 → 18 |
| V11 | F1, F2, F3 | the final release binaries | gates, the sanity matrix and the 24-step workflow chains | all pass | 2026-11-27 release binaries: check-outputs --all passes; 138 sanity calls and flows, 131 ok, the rest a stale test path (since fixed, 55 of 55 on rerun) and anonymous ghSearchCode needing a token; 24 of 24 workflow steps |
| V12 | F11 | the release engine, any settings | the launcher's `tools/list`; `octocode-mcp __graph mcp`; `octocode-mcp` with `OCTOCODE_BETA=true` | 6 saved-graph tools (12 in channel mode), no engine started; exit 2; no graph tool listed or callable | graph tests, e2e and 550 cli tests pass |
| V13 | F12 | the packed 0.4.2 installed into an empty prefix | `--help`, MCP `tools/list`, `dev-check` on a page with a console error and a 404 in real Chrome | 10 tools; the error at line 2, both 404s and a screenshot reported; `cleanup` leaves no browser | 3 routing tests; full verify after the library rename |
| V14 | F13 | every `package.json` | read the `engines` Node range; build and test | one value, `>=24.15.0`; the platform packages (native binaries) carry none | `octocode-mcp` 75, cli 550, agents-communication 567 tests; check, skills:check, docs:verify pass |

## Open questions

- **Blocking (Q1):** `main` requires the check "PR Validation Complete", which no workflow has defined since [55c50d816][c431] (#431), and this branch removed every workflow; PRs #465 to #472 merged by admin bypass. Restore a minimal CI workflow whose aggregator job carries that name, or merge by admin again. Settles T14. Owner: repository owner.
- **Non-blocking (Q2):** 18 static analysis alerts are false positives (user-supplied regexes of local CLIs, a deliberately vulnerable graph fixture, the signed-in login printed by `auth status`, an HTTPS check static analysis cannot see, random-filled key buffers, and the removed `release.yml`). Dismiss them with their written reasons, or leave them open. Owner: repository owner.
- **Non-blocking (Q3):** the first `lspSearch` on a large Rust workspace can time out while rust-analyzer loads. A longer first-call budget or an earlier warm-up is the candidate fix; measure it on several workspaces before choosing. Owner: native maintainers.

## Sources

- [PR #476][pr476], [PR #472][pr472], [commit 55c50d816 (#431)][c431]
- [token_notice.rs][notice], [mcp_server.rs][mcpserver], [auth.rs][auth], [resolver.rs][resolver], [call.rs][call], [recovery.rs][recovery], [apply.rs][apply], [checkout.rs][checkout]
- [mcp-server.ts][graphmcp], [query-group.ts][querygroup], [mcpProcess.ts][mcpprocess], [mcpInstaller.ts][mcpinstaller]
- [GitHub token for MCP](../CONFIGURATION.md#github-token-for-mcp)

[pr476]: https://github.com/bgauryy/octocode/pull/476
[pr472]: https://github.com/bgauryy/octocode/pull/472
[c431]: https://github.com/bgauryy/octocode/commit/55c50d816
[notice]: ../../packages/octocode-native/crates/cli/src/cli/token_notice.rs
[mcpserver]: ../../packages/octocode-native/crates/cli/src/cli/mcp_server.rs
[auth]: ../../packages/octocode-native/crates/runtime/src/runtime/auth.rs
[resolver]: ../../packages/octocode-native/crates/runtime-base/src/providers/github/auth/resolver.rs
[call]: ../../packages/octocode-native/crates/runtime-base/src/providers/github/auth/resolver/call.rs
[recovery]: ../../packages/octocode-native/crates/runtime-base/src/response/rows/recovery.rs
[apply]: ../../packages/octocode-native/crates/cli/src/cli/mcp_install/apply.rs
[checkout]: ../../packages/octocode-native/crates/runtime-base/src/response/checkout.rs
[graphmcp]: ../../packages/octocode-graph/src/runtime/mcp-server.ts
[querygroup]: ../../packages/octocode-graph/src/runtime/query-group.ts
[mcpprocess]: ../../packages/octocode-vscode/src/mcpProcess.ts
[mcpinstaller]: ../../packages/octocode-vscode/src/mcpInstaller.ts
