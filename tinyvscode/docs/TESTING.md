# Validate behavior and measure native execution

Run these commands from `tinyvscode`. Use Python 3 for the native runner and a visible desktop for GUI checks. Rust commands in this checkout use the shared build queue:

```bash
slot() { OCTOCODE_LANE=tiny-behavior node ../packages/octocode-native/scripts/build-slot.cjs -- "$@"; }
slot cargo test --workspace --no-fail-fast
slot cargo clippy --workspace --all-targets -- -D warnings
```

A passing helper test is not native E2E coverage. The [feature audit](FEATURE_AUDIT.md) lists every reviewed feature family and its remaining integration limits. Use the following layers together.

## Run user-event and disk workflows

```bash
slot cargo test -p tiny-app app::behavior
slot cargo test -p tiny-lsp --test debugger_behavior
slot cargo build --release -p tiny-app --features scripted
python3 scripts/behavior-e2e.py target/release/tinyeditor --runs 3
```

The [app behavior suite](../crates/tiny-app/src/app/behavior/mod.rs) dispatches real actions, receives worker messages and checks actual saved files. It covers Unicode and line endings, undo/redo, save/reopen, duplicate/delete/restore, and Replace All over dirty buffers and closed files with exclusions. Restricted replacement must leave both disk and editor unchanged.

Its widget tests deliver text, Enter, pointer presses/releases and trackpad events to egui. Replace All is located through its accessible label. Scrolling must reveal different rows, preserve selection and allow selecting a newly visible row. The test waits for row geometry to settle rather than sleeping for a guessed duration. Dialog and menu event tests remain in their owning modules.

The [native runner](../scripts/behavior-e2e.py) launches a real process for each scenario with an isolated home and explicit workspace file. It requests foreground focus by default; keep that window visible. Pass `--isolated` to deliver scripted input without taking keyboard or pointer focus from another application. It verifies final state and disk contents after typing/save, undo/redo/save, cancelling a dirty close, discarding a dirty close, opening/closing settings and dismissing a menu. Menu/settings flows also verify the intermediate open state. Scroll and typing-under-load scenarios capture application timing output. Every successful run requires a rendered PNG and final application state. Missing focus/frames, process errors, missing workload evidence and deadline expiry fail the run.

Use `--only type-save,cancel-close` to focus a check. `--timeout` is a deadlock limit, not a performance ceiling. Each invocation writes `report.json`, logs, screenshots and fixture files under `.octocode/tmp/tiny-behavior/native/` in the parent checkout. The report records the binary hash and checks that it did not change during execution. Run sequentially with other GUI audits to avoid focus contention.

## Coverage by workflow

All source paths below are exercised by the workspace suite unless explicitly marked as a separate run. These are coverage entry points, not a claim of exhaustive combinations.

| Workflow | Behavioral evidence | Additional execution needed |
|---|---|---|
| Editing, history, selections, indentation, pairs, comments and line commands | `tiny-app/editor/edit_ops`, `editor/view`, new `app::behavior::files` | Native `type-save`, `undo-redo-save`; large-file frame profile |
| Save, autosave, Save As, file operations, trash and recovery | `tiny-core/fs`, `crash`, `timeline`; `tiny-app/app/file_ops`; new disk flows | Native dirty-close scenarios; crash/restart at OS level |
| Large files, viewers, folds, excerpts and split tabs | `tiny-app/editor/files`, `editor/view`, `app/excerpts` | `ui-audit.py` scenes and frame profile |
| Search, filters, regular expressions, replace, stale results and unsaved buffers | `tiny-search`; `tiny-app/shell/search_view`; new replacement flows | Native search scene; large workspace benchmark |
| Multi-root, trust, warm switching and window handoff | `tiny-config/workspace`; `tiny-app/app/workspace` | Multiple real desktop windows |
| Git staging, hunks, history, branches and worktrees | `tiny-git`; `tiny-app/scm`, menu target tests | Remote authentication and destructive operations require separate fixtures |
| Terminal input, paste, mouse selection, scrollback, resize and reconnect | `tiny-terminal`; `tiny-app/terminal/view` | Native terminal scenes and scroll profile |
| Tasks, tests, problems, commands, menus and keymaps | `tiny-app/app/tasks_runner`, `shell/commands`, `shell/menu/tests`, `shell/panels/tests` | Native menu/overlay scenes |
| Settings, profiles, provider/MCP forms and persistence | `tiny-config`; `tiny-app/app/settings/editor` | Native settings scene; real credential providers remain separate |
| Themes, controls, focus, dialogs, motion and accessibility | `tiny-ui`; widget event tests; semantic settings bounds | Light/Dark OCR audit; VoiceOver/NVDA/Orca are not covered by AccessKit node tests |
| LSP completion, navigation, diagnostics, rename, snippets and inlays | `tiny-lsp`; `tiny-app/lsp` | `real_servers` ignored suite with installed servers |
| Debug launch/attach, breakpoints, inspection, step and failure recovery | [Debugger subprocess flows](../crates/tiny-lsp/tests/debugger_behavior.rs) | Fixture adapter uses real pipes; live Python/JS/native adapters are separate checks |
| Agent chat, queue, cancel, resume, file references and approvals | `tiny-app/agent/queue/flow_tests`, composer interaction tests | Real ACP child fixture; external vendor credentials are not exercised |
| Direct agent, streaming, retries, permissions and tool execution | `tiny-agent/agent/tests`, provider stream/transport tests | Local HTTP fixtures; live provider compatibility is separate |
| ACP/Codex sessions, terminal execution and trust | `tiny-agent/tests/acp`, `exec_acp`, `acp/codex/tests` | Real subprocess fixtures, not paid model calls |
| MCP, headless, A2A, swarm, memory, journals and compaction | `tiny-agent/tests`, `workspace`, `agent/server`; `tiny-core/headless` | Real clients and multi-model execution remain separate |
| Plugin package/signature, Wasm, events, UI, networking and MCP exports | `tiny-plugin`; `tiny-core/plugin_host`; `tiny-app/host` | Toolkit tests and native plugin scenes |
| Packaging, startup, RSS, idle CPU and cleanup | `scripts/check-release.sh`, `scripts/budget.sh` | Default release binary and each supported OS |

## Inspect the shared design system

Build with `--features scripted`, then open **Help → Design System**. The panel includes
Foundations, Shared components, Panel previews and Chat scenarios. It renders the shared
`tiny-ui` controls and the real chat transcript/composer with local fixtures. Preview actions
never execute shell commands or change workspace files.

Use Light, Dark, Compact and Reduced motion to check each composition. Panel previews cover
Files, Search, Source Control, Terminal, Problems, Settings and Debugger. Chat scenarios cover
empty, thinking, running/completed/failed/denied tools, queued messages, approval, questions,
streaming, stopped, errors, notices, finished, history, diff review, commands and terminal output.
**Run sample turn** advances through thinking, tools, streaming and completion.

```bash
slot cargo build -p tiny-app --features scripted
TINYEDITOR_DESIGN_SYSTEM=foundations target/debug/tinyeditor
TINYEDITOR_DESIGN_SYSTEM=chat:history TINYEDITOR_DESIGN_SYSTEM_WIDTH=compact target/debug/tinyeditor
python3 scripts/test-ui-audit.py
python3 scripts/ui-audit.py --list
python3 scripts/ui-audit.py target/debug/tinyeditor --scenes design-foundations,design-components,chat-lab-flow --themes Light,Dark
python3 scripts/ui-audit.py target/debug/tinyeditor
slot cargo test -p tiny-ui -p tiny-app
```

The audit writes screenshots, OCR text, contact sheets and a per-case `report.json` under
`.octocode/tmp/ui-audit/` in the parent checkout. `AUDIT_TMP` changes that output directory.
A failed scripted action fails its capture even if the expected words happen to be visible.
Mock panel flows validate composition and interaction; protocol-backed chat tests in
`agent/connections/tests/chat_input` exercise Send, queue/edit/remove, stop/resume, retry,
approval, model/profile selection and session navigation against a local ACP child process.
They do not establish compatibility with live Claude, Gemini, Cursor or Google accounts.

Shared ownership: typography and spacing use `tiny-ui/src/design/mod.rs`; colors use `Theme`;
provider glyphs and icons use `tiny-ui/src/icons`; panel headers and rows use `design::panel`;
dock composition uses `design::toolbar`; animation uses `design::motion`. Add specimens at
these owners rather than copying a second implementation into the preview.

## Measure performance without hiding failures

`behavior-e2e.py` records real application measurements separately from total process duration. Total duration includes the smoke driver's deliberate pacing and must not be called interaction latency. Scroll timing covers frame construction, tessellation and GPU submission. Typing latency is the application's observed input-to-update timing; it is not an optical display-latency measurement.

The typing fixture contains 4,000 searchable lines and requires nonzero search runs, search results and terminal output. It does not claim an active language server: inspect the logged `lsp_servers` field. Reports preserve samples and machine load rather than asserting unstable speed thresholds during ordinary tests.

For the broader performance and visual matrix:

```bash
PROFILE_TMP=../.octocode/tmp/tiny-behavior/profile sh scripts/frame-profile.sh target/release/tinyeditor
AUDIT_TMP=../.octocode/tmp/tiny-behavior/visual python3 scripts/ui-audit.py target/release/tinyeditor
```

The frame profiler requires a quiet machine by default. The visual audit additionally needs Pillow, NumPy and Tesseract. Run the default release build separately for [release budgets](../AGENTS.md#commands-and-release-gates); a scripted binary is not the shipping-size measurement.

## Keep tests about observable contracts

Preserve safety limits, protocol ordering, file contents and refusal-path assertions. Prefer accessible labels, emitted actions, disk changes and state transitions to private vector layouts or exact wording. Layout checks must preserve minimum target sizes, non-overlap and reachable controls across window sizes; settings tests no longer demand one exact decorative gap. Async tests must wait for completion messages, with a diagnostic deadlock bound. Never treat skipped adapters, missing screenshots or absent measurements as passing coverage.

## Validation snapshot: 10 December 2026

See [workspace, UI and memory validation](WORKSPACE_VALIDATION.md) for the current measured results, retained failures and integration limits. Reports identify the frozen native binary by SHA-256; shared-tree Rust runs are separate snapshots.

The native runner enables the real persistent-terminal daemon. Resource cycles require a live owned terminal, observed orphan reaping, and zero settled search workers/open LSP documents. A successful screenshot alone cannot satisfy those assertions. The runner passes its explicit deadline to the scripted app, so long multi-workspace flows are not silently cut off by the standalone smoke timeout.

```bash
python3 scripts/behavior-e2e.py target/release/tinyeditor --only resource-cycles,workspace-retention --timeout 180
python3 scripts/behavior-e2e.py target/release/tinyeditor --only scroll-editor,typing-under-load --workspaces 4 --timeout 180
python3 scripts/behavior-e2e.py target/release/tinyeditor --only scroll-editor,typing-under-load --workspaces 8 --timeout 180
python3 scripts/behavior-e2e.py target/release/tinyeditor --only resource-cycles --leaks --timeout 180
```

`--leaks` requires macOS and runs `/usr/bin/leaks --atExit`. Any reported leak fails the check, including framework allocations; inspect allocation stacks before assigning ownership. Its instrumentation changes memory and latency, so use ordinary runs for performance comparisons. Peak RSS is sampled for the UI process; it excludes daemon and shell RSS. RSS growth alone does not prove an unreachable allocation, and a finite zero-leak result does not establish leak freedom for every flow.

A native saved-file assertion verifies Unicode bytes; it does not establish complete font-glyph rendering coverage. External model accounts, all installed language/debug servers, screen readers and Windows/Linux desktops remain separate from these local fixture runs.

## Wasm hook checks

From `tinyvscode`, run the hook lifecycle/configuration tests and the actual sandbox fixture through the shared build queue:

```bash
OCTOCODE_LANE=wasm-hooks node ../packages/octocode-native/scripts/build-slot.cjs -- cargo test -p tiny-agent -p tiny-config --lib hooks
OCTOCODE_LANE=wasm-hooks node ../packages/octocode-native/scripts/build-slot.cjs -- cargo test -p tiny-plugin --lib eval_pure
```

The lifecycle tests use a local connector fixture to check preflight denial, malformed output, trust, execution order, non-recursive evaluation, credential redaction, unchanged postflight results and permission refusal. Configuration tests cover persistence/removal, event/path validation and exact filters. The plugin test compiles the checked-in WAT example and executes it in the real pure sandbox. The existing sandbox tests cover fuel exhaustion, imports, oversized input and invalid output memory. These tests do not measure end-to-end hook latency or prove every hook policy correct; see [the hook guide](AGENT_HOOKS.md).

For the hook Settings UI, source routing, installation and package integrity checks, run:

```bash
OCTOCODE_LANE=wasm-hooks-ui node ../packages/octocode-native/scripts/build-slot.cjs -- cargo test -p tiny-app -p tiny-agent -p tiny-config -p tiny-plugin hook
```

The UI test clicks Add/Remove and the package-source control, then saves/reloads the profile. External-agent forms are checked for absent hook controls. The package test stages/installs a real asset, evaluates it, then checks traversal, tampering and uninstall failures. See [isolation](isolation.md) for what these checks do and do not establish.
