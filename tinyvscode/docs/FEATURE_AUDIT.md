# Feature audit and ratings

Audit date: **2026-12-10**, local macOS workspace. Scope: the feature families documented in [Features](FEATURES.md), [Coding agents](AGENTS.md), [Plugins](PLUGINS.md), and the README. This is an implementation and validation review, not a claim that every interaction on every platform has been exercised.

**Assessment: strong local core, incomplete integration coverage.** An earlier full workspace run passed **1,039 tests**. The final refresh ran **1,057 tests: 1,056 passed, one ACP fixture failed, and 13 were skipped**. The fixture omitted required compaction-receipt fields. It was corrected, duplicate receipt display was fixed, and both focused compaction tests now pass. A freshly rebuilt release launched through `start.sh`, rendered a GUI frame, and completed an ACP prompt and shell lifecycle against a local provider fixture. Concurrent sessions continued editing this shared tree; these results describe the tested snapshots, not every later edit. The subsequent debugger refactor has separate live checks: bundled JS, compiled TypeScript source maps, Rust through system LLDB and user-installed CodeLLDB, and Tiny Agent ACP controls with five approvals. The full-suite counts above predate that refactor.

The [behavioral-testing follow-up](TESTING.md#validation-snapshot-10-december-2026) records added input/disk/debugger tests, native execution measurements and the latest shared-tree validation limits.

## Debugger follow-up: large repository

The [debugger validation report](DEBUGGER_VALIDATION.md) supersedes the debugger-specific coverage above: a complete 36,719-file Next.js source archive, three real imported-TypeScript launch cycles, attach/detach, nested inspection, all implemented step controls, output and cleanup. The final release also passed separate JS, TS and Rust checks through `start.sh`. The latest affected-crate run passed 543 tests with 14 ignored; the two live JS/TS adapter tests were run separately and passed. Strict workspace clippy and structure checks passed. The report distinguishes these checks from full framework/browser coverage and records the remaining feature gaps.

## Rating rubric

Scores are engineering judgments on a five-point scale, with the missing evidence named per row:

- **5:** implementation, automated failure-path tests, and representative live integration across the claimed environments are verified.
- **4:** implementation and meaningful local automated tests are verified; wider integration or platform coverage remains.
- **3:** implemented and partially validated, with important product limitations or external integration gaps.
- **2:** an integration hook or partial feature exists, but end-to-end quality is not established.
- **1:** absent or not usable in the audited state.

No feature receives 5 solely because unit tests pass. Platform limitations are not averaged away into a single product score.

## Feature ratings from code

| Feature family and included behavior | Rating | Owning code / test evidence | Remaining limit |
|---|---:|---|---|
| Text editing: selections, undo/redo, indentation, comments, line operations, paired quotes/brackets | 4 | [Edit operations](../crates/tiny-app/src/editor/edit_ops/mod.rs), [widget-path tests](../crates/tiny-app/src/editor/edit_ops/tests.rs), [buffer history](../crates/tiny-core/src/buffer/history.rs) | Large buffers use a bounded undo policy; not unlimited history |
| Large-file editing and read-only viewing | 4 | [Opening and size limits](../crates/tiny-app/src/editor/files/mod.rs), [windowed editing tests](../crates/tiny-app/src/editor/view/windowed_edit_tests.rs), [viewer tests](../crates/tiny-app/src/editor/files/viewer/tests.rs) | Editing stops at 16 MiB; viewer at 64 MiB; binary handling is format-specific |
| Saving, autosave and Save As | 3 | [Save implementation](../crates/tiny-core/src/fs/save.rs), [failure tests](../crates/tiny-app/src/editor/files/editor/tests.rs) | Ordinary saves use staged replacement; hard-link/ownership/directory exceptions use in-place writes |
| File operations, trash, timeline and crash recovery | 4 | [File confinement](../crates/tiny-core/src/fs/mod.rs), [undo/trash tests](../crates/tiny-core/src/fs/undo/tests.rs), [crash tests](../crates/tiny-core/src/crash/tests.rs) | Crash-report fixtures do not establish durability under every filesystem or power-loss condition |
| Lexical highlighting, snippets, structural selection, brackets and folding | 4 | [Language structure](../crates/tiny-core/src/grammar/structure.rs), [selection tests](../crates/tiny-app/src/editor/selection_expand/tests.rs), [fold tests](../crates/tiny-app/src/editor/view/fold/tests.rs) | Lexical rules, not a full semantic parser; folds are bounded by the editor's small-file path |
| Workspace search, regex/case/word matching and replacement | 4 | [Search tests](../crates/tiny-search/src/folder/tests.rs), [in-memory search/replacement](../crates/tiny-search/src/text.rs) | Search pages cap results and disclose overflow; replacement walks the full scope separately, checks source snapshots, and reports per-file failures |
| Quick Open, symbols, jump history and navigation | 4 | [Overlay tests](../crates/tiny-app/src/shell/overlay/tests.rs), [workspace tests](../crates/tiny-app/src/app/workspace/tests.rs) | Semantic navigation requires an appropriate language server |
| Editable Search/Problems excerpts | 4 | [Source revision checks and undo test](../crates/tiny-app/src/app/excerpts.rs) | Writes the source buffer; Save stays in that tab; undo is disabled above the editor's undo limit |
| Multi-root workspaces, warm switching and profiles | 4 | [Workspace configuration](../crates/tiny-config/src/workspace/mod.rs), [switch/eviction tests](../crates/tiny-app/src/app/workspace/tests.rs) | Up to 16 roots; bounded warm retention, not unlimited background workspaces |
| Restricted workspaces and path confinement | 4 | [Per-root tests](../crates/tiny-app/src/app/workspace/tests.rs), [Git trust boundary](../crates/tiny-git/src/repo/mod.rs), [filesystem tests](../crates/tiny-core/src/fs/tests.rs) | Trust grants execution; it is not a general OS sandbox |
| Git status, diffs, line/hunk/file stage/unstage/discard, branch/stash/history | 4 | [Staging](../crates/tiny-git/src/repo/staging.rs), [branches](../crates/tiny-git/src/repo/branches.rs), [diff tests](../crates/tiny-app/src/scm/diff/multi_buffer_tests.rs) | Uses installed Git; a three-way merge editor is not implemented |
| Remote Git fetch/pull/push and authentication | 3 | [Sync operations](../crates/tiny-git/src/repo/branches.rs) | Real remote credentials and network failure scenarios were not exercised in this audit |
| Tasks and test-command discovery | 3 | [Task discovery and tests](../crates/tiny-app/src/app/tasks_runner.rs) | CLI commands in a terminal; not full VS Code task/problem-matcher compatibility |
| Persistent terminals, reconnect, input, resize and cleanup | 4 | [Session regressions](../crates/tiny-terminal/src/session/defect_tests.rs), [daemon regressions](../crates/tiny-terminal/src/daemon/defect_tests.rs) | macOS execution verified; Windows/Linux lifecycle requires native runs |
| Terminal colors, search, Unicode, images and escape protocols | 4 | [Session tests](../crates/tiny-terminal/src/session/tests.rs), [image/protocol tests](../crates/tiny-terminal/src/image/tests.rs), [renderer tests](../crates/tiny-app/src/terminal/view/tests.rs) | Fixture coverage does not establish compatibility with every TUI |
| LSP completion, formatting, navigation, diagnostics, signatures, hints and rename | 3 | [Feature tests](../crates/tiny-lsp/src/features/tests.rs), [inlay/snippet UI tests](../crates/tiny-app/src/lsp/inlay_hints/tests.rs), [real-server battery](../crates/tiny-lsp/tests/real_servers/main.rs) | Five explicit real-server checks passed across Rust, Go, Swift and C/C++; other servers remain unverified |
| Debug launch/attach, breakpoints, stepping, stack and variables | 4 | [Debugger assessment](DEBUGGING.md), [shared controller](../crates/tiny-lsp/src/dap/controller/mod.rs) | Capability negotiation, verified breakpoints, retained output and nested variables implemented; live JS/TS/Rust/Python checks; no watch/evaluate or Windows/Linux live validation |
| Markdown, Mermaid, tables and code rendering | 4 | [Markdown tests](../crates/tiny-app/src/markdown/view/tests.rs), [diagram tests](../crates/tiny-app/src/markdown/view/diagram_tests.rs) | Automated rendering tests are complemented by the UI audit; not every document shape is tested |
| HTML/SVG/image/PDF preview and browser tabs | 3 | [Platform implementation](../crates/tiny-app/src/shell/web/mod.rs), [URL/preview tests](../crates/tiny-app/src/shell/web/tests.rs) | Embedded web views are macOS/Windows only; other platforms offer external opening |
| Settings, credentials, Pi import and keyboard customization | 4 | [Configuration tests](../crates/tiny-config/src/tests.rs), [settings tests](../crates/tiny-app/src/app/settings/editor/tests.rs), [key-binding tests](../crates/tiny-app/src/app/settings/editor/keys/tests.rs) | OS keychain/vendor authentication needs live account coverage |
| Themes, design controls, focus, reduced motion and notifications | 3 | [Theme tests](../crates/tiny-ui/src/theme/tests.rs), [notification tests](../crates/tiny-app/src/shell/notify_view/tests.rs), [UI audit runner](../scripts/ui-audit.py) | Visual quality must be judged from screenshots and motion checks, not compilation |
| Screen-reader accessibility | 2 | [AccessKit feature](../crates/tiny-app/Cargo.toml) | VoiceOver, NVDA and Orca were not exercised end to end |
| Plugin manifests, signing, install/update/uninstall and consent | 4 | [Package tests](../crates/tiny-plugin/src/package/tests.rs), [signature tests](../crates/tiny-plugin/src/ed25519/tests.rs), [toolkit tests](../skills/create-plugin/scripts/tests/plugin-tool.test.mjs) | Remote registry/release delivery was not live-tested |
| Plugin Wasm execution, UI slots, events, storage and editor operations | 4 | [Runtime](../crates/tiny-plugin/src/runtime.rs), [worker tests](../crates/tiny-core/src/plugin_host/worker/tests.rs), [host tests](../crates/tiny-app/src/host/tests.rs) | Fuel/memory/queue limits are deliberate; VS Code JavaScript extensions do not run |
| Plugin networking and MCP exports | 4 | [Network policy](../crates/tiny-plugin/src/net/mod.rs), [network tests](../crates/tiny-plugin/src/tests/net.rs), [tool-index tests](../crates/tiny-core/src/plugin_host/tool_index/tests.rs) | Arbitrary production hosts and OAuth providers were not tested |
| Agent chat, queue, streaming, plans, approvals and history | 4 | [Queue tests](../crates/tiny-app/src/agent/queue/tests.rs), [queue flow](../crates/tiny-app/src/agent/queue/flow_tests.rs), [agent tests](../crates/tiny-app/src/agent/tests.rs) | External vendor behavior is separate from deterministic transport/UI tests |
| Direct model providers and Codex/ACP bridges | 3 | [Streaming tests](../crates/tiny-agent/src/agent/providers/stream/tests.rs), [Codex tests](../crates/tiny-agent/src/acp/codex/tests.rs), [ACP execution tests](../crates/tiny-agent/src/tests/exec_acp.rs) | Fresh ACP probe used a local provider fixture, not a paid external model |
| Agent permissions, revocation, cancellation and safe output | 4 | [Permissions tests](../crates/tiny-agent/src/agent/governance/permissions/tests.rs), [approval-race tests](../crates/tiny-agent/src/agent/tools/tests.rs) | Tests now explicitly guard the write path instead of relying on retired default prompts |
| Agent bash and background job lifecycle | 4 | [Terminal implementation](../crates/tiny-agent/src/agent/tools/terminal.rs), [regressions](../crates/tiny-agent/src/agent/tools/terminal/tests.rs) | Failed kill/release retains cleanup ownership; Windows shell selection is not runtime-tested here |
| Agent memory, journals, compaction and context budgets | 4 | [History tests](../crates/tiny-agent/src/agent/governance/history/tests.rs), [memory tests](../crates/tiny-agent/src/workspace/memory/tests.rs), [guardrails](../crates/tiny-agent/src/agent/tools/guardrails.rs) | Model context limits and provider cache behavior still need live provider checks |
| A2A, swarms and CoW worktrees | 3 | [A2A tests](../crates/tiny-agent/src/workspace/a2a/tests.rs), [swarm tests](../crates/tiny-agent/src/agent/tools/swarm_tests.rs), [sandbox tests](../crates/tiny-git/src/sandbox_tests.rs) | Filesystem-specific CoW and real multi-model execution were not independently measured |
| Workspace MCP and headless operation | 4 | [Headless tests](../crates/tiny-core/src/headless/tests.rs), [workspace interface](../crates/tiny-agent/src/workspace/window/mod.rs) | Fresh-process startup verified locally; external MCP-client interoperability is fixture-led |
| Tiny Agent debugger tool | 4 | [Shared debugger tool](DEBUGGING.md#use-the-tiny-agent-debug-tool) | Shared GUI/headless controller and guarded controls implemented; parked workspace must be activated |
| Packaging and platform delivery | 3 | [Release consistency gate](../scripts/check-release.sh) | Six asset names/version/script checks pass; no signed release or Windows/Linux launch tested |
| Startup, memory and idle behavior | 4 | [Budget gate](../scripts/budget.sh), measurements below | Single local budget sample, not a new comparative benchmark |

## Executed validation

| Check | Observed result |
|---|---|
| Full workspace Rust tests | Earlier run: 1,039 passed, 11 skipped. Final refresh: 1,056 passed, one malformed ACP fixture failed, 13 skipped |
| ACP compaction recheck | Both tests passed after correcting receipt fields and deduplicating the displayed acknowledgement |
| Follow-up integrity regressions | Five passed: unsaved replacement, overlapping roots, snippet literal substitution and two workspace-edit size checks |
| Real language servers | Rust, Go, Swift and C/C++ suites passed; a separate Rust type-definition, implementation and viewport-inlay test also passed |
| ACP-focused tests | 32 passed in a separate focused run |
| Terminal renderer | 3 passed |
| Plugin toolkit | 5 passed, including signing/tamper detection, schemas, all scaffold templates and data-only adapters |
| Release metadata | Workspace version 0.1.0, six platform assets and shell syntax passed |
| Fresh release through `start.sh --build` | Built successfully; an earlier terminal cache-key type mismatch was corrected |
| Fresh GUI through `start.sh` | First frame observed; separate startup smoke measured 247 ms under concurrent load |
| Fresh ACP process | Initialize, session/new, prompt, bash run/start/poll/kill, two approvals, final response and shell cleanup passed with a local model fixture |
| Release size and runtime budgets | Final sampled binary: 10,334,864 bytes. Three repeated first-frame samples: 221/145/160 ms (200 ms ceiling); two of three launches passed all budgets. Idle CPU: 0 ms; RSS: 109,104–114,064 KiB; leaked children: zero |
| Live Python debugger | All 12 DAP checks passed, including real debugpy 1.8.22 launch/step/locals and attach/detach while preserving the debuggee |
| Light/Dark UI scenes | Not independently completed in this pass; startup budget confirms rendering, not every interaction |
| Documentation and release metadata | Five documents, 122 local links and seven commands passed; six release assets and script syntax passed |
| Structure and formatting | Passed after the final edits; every Rust source stays within 400 lines |
| Strict workspace lint | Passed: entire workspace, all targets, warnings denied |

The final run skipped nine real-language-server cases, two real `debugpy` cases, a manual hot-path profiler and a quiet-machine search benchmark. Five language-server cases and both debugger cases passed explicit runs, including rust-analyzer type definition, implementation and viewport inlay hints. The other four language-server cases, profiler and quiet-machine benchmark were not run in this pass.

## Corrections and unresolved coverage

The audit corrected capped Replace All traversal and matching, protected replacement against stale buffers and changed disk contents, and added cancellation and failure reporting. Follow-up search fixes cover unsaved source overlays, multi-root filters, shared result limits and excerpt path resolution. Snippet filename substitution now preserves literal `$`, braces and escaped variables; duplicate debug adapters are rejected by both manifest validators. LSP workspace edits enforce the editor cap and report individual failures. The audit also corrected background terminal cleanup reporting, the terminal renderer's cache-key type, and approval-race test setup. Documentation now identifies the debugger and editable excerpts as implemented, qualifies save atomicity exceptions, and distinguishes AccessKit availability from tested screen-reader support.

External model credentials, real remote Git operations, screen-reader interaction, Windows/Linux desktop execution, arbitrary DAP adapters and signed installers remain unverified here. The original pasted bash/terminal report ended midway through B3, so this audit cannot assert a one-to-one resolution of the six findings omitted from that attachment.

Startup timing is not consistently green in this loaded environment: the final binary also measured 278 ms during the workspace suite, while the repeat run ranged from 145 to 221 ms. Do not claim an unconditional startup-budget pass; a quiet-machine check remains outstanding. The earlier 10,318,256-byte snapshot passed all budgets at 172 ms.

Historical numbers in the README and benchmark pages remain measurements of their named benchmark runs. The budget sample above is not a replacement for the full cross-editor methodology.

## Documentation reconciliation — 2026-12-10

This follow-up checks documentation against the current source. It does not replace the executed-test results above or turn historical measurements into current benchmarks.

| Area | Documentation correction | Owning implementation inspected |
|---|---|---|
| Configuration | Dedicated [reference](CONFIGURATION.md), all top-level keys, nested agent/MCP/plugin settings, reload failures and 17 default exclusions | `tiny-config/src/lib.rs`, `agents/`, `profiles.rs`; `tiny-app/src/app/settings.rs` |
| Agent mechanisms | Separate Tiny Agent/API/ACP/Codex profiles from external CLI login and settings; document eight independent CLI sessions and the workbench shortcut | `tiny-agent/src/cli/headless/`; `tiny-app/src/agent/cli_chat/` |
| MCP selection | Explicit enabled flag plus per-profile server selection; legacy omitted-flag behavior documented separately | `tiny-agent/src/cli/launch.rs`; `tiny-config/src/agents/mcp.rs` |
| Plugins | Document settings versus grants, lifecycle queue and interactive bisect | `tiny-app/src/app/plugins/{manage,updates,bisect}.rs` |
| Debugger | Link launch/attach setup and adapter configuration to their guide; distinguish these from personal TOML settings | `tiny-app/src/app/debugger/setup.rs`; `tiny-lsp/src/dap/controller/mod.rs` |
| Architecture | Include headless workspace and agent services; identify separate CLI harness ownership | Architecture guide and `tiny-agent` runtime surface catalog |

The feature-family matrix above remains the coverage map for editing, search, Git, LSP, terminals, tasks, menus, rendering, agent tools, swarms and integrations. Source review and valid documentation links do not establish live provider interoperability, visual quality, platform support or performance. Those still require the relevant [behavioral and native checks](TESTING.md).

Documentation checks in this follow-up: 31 Markdown files, 538 local links and 58 script references passed link, anchor and command-path validation. The configuration reference names all 27 top-level fields; its TOML example parsed, and the 17-entry default exclusion list matched source. These checks resolve script paths; they do not execute the documented install, release or benchmark commands.
