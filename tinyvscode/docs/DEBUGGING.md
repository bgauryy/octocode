# Debug a workspace

Tinyeditor bundles its debugger UI, Tiny Agent debug tool and the Microsoft JS/TS Debug Adapter Protocol (DAP) runtime. Node.js is a separate prerequisite. Other adapters run as external programs and download only by explicit user choice. The editor, Tiny Agent and headless workspace use the same UI-free controller.

[View the debugger in the README](../README.md#debugger) for a real paused Next.js session.

## Start and inspect

1. Trust the workspace. For JavaScript/TypeScript, install Node.js on PATH; the adapter itself is already bundled. For Rust, use system `lldb-dap` or choose **Download CodeLLDB (optional)**. Python users can choose **Install debugpy (Python)** or use their existing environment.
2. Open **Run and Debug** from the left activity rail or press **Cmd/Ctrl+Shift+D**. Open a JavaScript file and press **F5**. Choose **Configure launch…** for another program, attach settings or adapter; **Adapter and launch JSON** exposes the complete configuration. The gear opens settings and the info button opens language tips and explicit optional downloads.
3. Click the editor margin beside an executable line, or place the cursor there and press **F9**, to toggle its breakpoint. For an existing Python debug server, configure Attach and `tcp://127.0.0.1:5678`; this connects to the existing adapter.
4. Check **BREAKPOINTS** for **Verified** or **Unverified** and the adapter message. The row shows the requested line; the debug tool exposes the adapter-reported location. Hollow gutter markers indicate unverified points; filled markers indicate verified points. Requested lines alone do not prove a breakpoint is active.
5. The sidebar keeps **VARIABLES**, **CALL STACK** and **BREAKPOINTS** beside the source. A pause reveals the source location with a yellow execution-line highlight; select a stack frame to inspect its scopes and expand nested values. **F5** continues, **F10** steps over, **F11** steps into and **Shift+F11** steps out. Recent output appears in the bottom **Debug Console**.
6. **Stop** / **Shift+F5** requests disconnect and waits for acknowledgement. Launch requests termination; attach requests detachment. Node child processes appear as selectable targets, and Stop closes the session group. A rejected control keeps the paused values and displays the adapter error.

The layout follows [VS Code's Run and Debug flow](https://code.visualstudio.com/docs/debugtest/debugging): persistent sidebar, docked controls and a separate Debug Console. Launch settings and help stay inside the sidebar instead of covering the editor.

Adapter commands are parsed into executable arguments without shell evaluation. Restricted workspaces refuse startup. The [transport](../crates/tiny-lsp/src/dap/mod.rs) runs process I/O off the UI thread; the [controller](../crates/tiny-lsp/src/dap/controller/mod.rs) owns lifecycle and inspection state.

## Capabilities and output

Initialization records adapter capabilities; later capability events update them. `configurationDone` is sent only when supported. Exception configuration uses the adapter's default filters. Breakpoint responses and subsequent breakpoint events update verification independently of the selected frame.

Output has its own scrollable history and does not overwrite execution status. It retains at most 1,024 recent entries and normally at most 1 MiB. A single oversized protocol entry stays whole. The UI and tool disclose the number of discarded entries; this history is not a complete execution transcript. Adapter transport message limits still apply.

Scopes and child values are cached for the selected inspection generation. Frame changes, resume and termination invalidate old references. Late responses cannot repopulate a newer paused state. Variable types and recursive references are displayed; arbitrary expression evaluation is unavailable.

## Use the Tiny Agent debug tool

The `debug` tool is advertised when Tiny Agent has an attached workspace socket. It is also available to workspace MCP clients and `--headless` workspaces. An inactive parked workspace must be activated before debugging.

| Action | Arguments and result |
|---|---|
| `status` | Read active state, `sessionId`, `generation`, pending commands, `pauseReason`, capabilities, breakpoint results and selectable `targets`. |
| `start` | `adapter`, object `arguments`, optional `attach`; launches one workspace-owned session group; child targets have separate IDs. |
| `breakpoints` | `path`, positive 1-based `lines`; replaces all breakpoints for that confined workspace file. An empty list clears it. |
| `stack`, `scopes` | Page cached inspection rows using `offset`, `limit`. |
| `frame` | Select a current `frameId`; requests that frame's scopes and changes the inspection generation. |
| `variables` | Expand a known `reference`; page its cached children after the request completes. |
| `continue`, `next`, `stepIn`, `stepOut` | Resume or step the paused thread. |
| `output` | Page retained output. Offsets count from the beginning of the session; discarded entries are disclosed. |
| `stop` | Request termination for launch or detachment for attach. |

Every action except `status` and `start` requires the current `sessionId` and `generation` from `status`. Execution commands enqueue work; their immediate result is not a success acknowledgement from the adapter. The `completion` field explicitly distinguishes pending work from an idle request queue; idle alone does not mean the program is paused. Poll `status` until the relevant pending command completes, then inspect the resulting status. Follow returned `next` arguments to retrieve remaining rows; a changed generation requires a fresh query.

```json
{"action":"status"}
```

```json
{"action":"start","adapter":"/absolute/venv/bin/python -m debugpy.adapter","arguments":{"program":"/absolute/workspace/main.py","console":"internalConsole"}}
```

Tiny Agent routes debugger controls and variable requests through the workspace UI permission policy. The current agent policy allows those operations automatically; read-only workers and explicit denials still block them. Cached status/output/stack/scopes reads do not request approval. Cancellation is checked before dispatch and again by the workspace owner; stale session/state IDs are rejected. MCP clients own their client-side approval policy, while workspace trust and stale-state checks remain enforced by Tinyeditor. Debuggee values and adapter output are untrusted data and can contain application secrets.

## Quality and limits

**Provisional rating: 4/5 for the implemented workflow.** See the [large-repository validation](DEBUGGER_VALIDATION.md) for tested features, measurements and scope. The [feature audit](FEATURE_AUDIT.md) distinguishes fixture coverage, live adapter evidence and untested environments.

| Check | Evidence |
|---|---|
| Launch, breakpoint, locals, step | Real debugpy integration test plus deterministic adapter tests |
| Attach and detach | Real debugpy TCP attach test reaches a verified breakpoint; disconnect leaves the attached process alive |
| Capability negotiation | Adapter fixture refuses unsupported `configurationDone`; startup still reaches paused state |
| Breakpoint verification | Tests cover unverified response, relocated line and later verification event |
| Control and inspection races | Rejected step, stale response, newer stop, frame changes and nested-parent retention tests |
| Output | Separate history, eviction disclosure and executable paging continuation tests |
| Agent route | Actual headless socket → workspace bridge → adapter test; stale controls rejected |
| Authorization | Restricted startup and cancelled-approval tests |

Run real adapter tests explicitly with `TINYEDITOR_TEST_DEBUGPY` pointing to an isolated Python interpreter containing debugpy. Ordinary workspace tests skip external-adapter checks.

Remaining limits: no watches/evaluate, conditional or function breakpoint editor, variable mutation, arbitrary DAP passthrough, reverse `runInTerminal`, adapter-side variable paging, or multi-thread selection UI. Disconnect depends on the adapter responding; a broken adapter can remain in Disconnecting until workspace teardown. Output is bounded recent history. Windows/Linux behavior and accessibility with screen readers require separate live validation. These are not covered by a "perfect" claim.

## JavaScript and TypeScript

Select **JavaScript / TypeScript** (`javascript` for the tool). Start a JavaScript file with:

```json
{"type":"pwa-node","program":"/absolute/workspace/main.js","cwd":"/absolute/workspace","console":"internalConsole","sourceMaps":true}
```

For TypeScript, enable `sourceMap: true` in `tsconfig.json` and compile first. Set `program` to the emitted JavaScript file and `outFiles` to the output glob, for example `["/absolute/workspace/out/**/*.js"]`. Keep breakpoints in the original `.ts` file. Source maps must match the current build. For Node attach, start Node with `--inspect`, enable Attach, and provide `{"type":"pwa-node","port":9229}`.

Minimal JS launches accept `{"program":"main.js"}`: the controller resolves relative paths against the workspace (or supplied `cwd`) and supplies `type: pwa-node`, `console: internalConsole` and `sourceMaps: true`. Explicit values are preserved except workspace context and request mode, which come from the owning workspace and selected launch/attach mode.

The shared controller supplies the workspace context required by the standalone adapter and uses Node's normal source-map prediction (`pauseForSourceMap: false`). Forcing instrumentation caused imported CommonJS TypeScript modules to run past their breakpoints on the tested Node version. Keep `outFiles` narrow to the compiled output. An explicit `pauseForSourceMap` override is preserved. Launch versus attach is derived from the selected mode, so the adapter cannot silently choose launch defaults for an attach request. The live `javascript_debugger` tests cover child sessions, original TypeScript source locations, verified breakpoints, locals, stepping and stopping the session group; run `cargo test -p tiny-lsp --test javascript_debugger -- --ignored` through the repository build-slot wrapper with Node.js on PATH.

The adapter creates child sessions for Node targets. Tinyeditor connects these only to the already-approved parent endpoint; reverse requests cannot choose a new executable or host. Select a paused target above the controls to inspect its stack and values.

## Optional adapters and other languages

Run these commands from the `tinyvscode` directory:

```sh
./start.sh --debuggers list
./start.sh --debuggers install codelldb
./start.sh --debuggers add /absolute/path/recipe.json
./start.sh --debuggers install NAME
```

`add` validates and stores recipe data; it does not download or run it. `install` is the explicit opt-in action. Release recipes require a pinned SHA-256 and contained paths. Installation reuses the language-server installer, including its supported package-manager recipes. Review the publisher and recipe before installation; package-manager recipes can run package install scripts. Unsupported platforms fail explicitly. Downloads and installed commands live under the base `<home>/debuggers/`, shared by editor profiles and outside the shipped editor.

A recipe uses the existing [catalog schema](../crates/tiny-lsp/src/catalog/recipe.rs) and a unique `name`, `languages`, `command`, `runtime` and nonempty `install` array. The pinned [CodeLLDB recipe](../crates/tiny-lsp/assets/codelldb.json) is a complete release example. For your own adapter, change the name, upstream release, platform assets, executable path and hashes to its published values. After installation, enter `package:NAME` in the debugger's adapter field or declare it as a plugin adapter:

```toml
[[adapter]]
name = "My language debugger"
languages = ["my-language"]
command = "package:my-debugger"
```

The [plugin manifest](PLUGINS.md) adds that selection to the adapter menu. Registration and selection never trigger a download automatically. Language runtimes and adapter-specific services remain prerequisites: Java's JDT LS bootstrap is not supplied by merely registering a DAP package.

## Rust

Build with debug symbols (`cargo build`, or `rustc -g`). Set `program` to the compiled executable. Use **Rust / native · system LLDB** (`xcrun lldb-dap` on macOS, `lldb-dap` elsewhere), or explicitly install and select CodeLLDB. The Rust source must match the executable.

The macOS system LLDB adapter can emit a later `verified: false` breakpoint event even after initially verifying and actually hitting that breakpoint. Tinyeditor retains the adapter's reported state; it does not invent a successful verification. Source stack and locals still establish whether the target stopped at the intended line.

## Bundle and download sizes

| Component | Delivery | Compressed payload |
|---|---|---|
| Debugger UI and Tiny Agent tool | Built into the editor | Included in release binary |
| JS/TS adapter v1.140.1 | Embedded in binary; extracted locally on first launch, no download | 437,868 bytes on macOS/Linux |
| Windows JS native helper | Embedded for matching architecture | +138,790 bytes x64; +86,378 bytes ARM64 |
| Node.js | Existing installation required | Not bundled |
| CodeLLDB v1.12.3 | Explicit optional download | 45,390,048 bytes macOS ARM64; 47,735,596 macOS x64; 54,544,514 Linux ARM64; 55,571,094 Linux x64 |
| Java and other heavy adapters | User-added optional recipes; adapter-specific setup still required | Depends on selected package; no automatic download |

The bundled JS runtime excludes upstream artwork and unrelated platform helpers but retains the runtime and license. Its upstream archive is 1,249,566 bytes. See [vendoring provenance](../crates/tiny-lsp/assets/README.md) and [regeneration script](../scripts/vendor-js-debug.py).

Live checks: [workspace launch / JS / compiled TS / Rust](../scripts/check-debuggers.py) and [Tiny Agent ACP with a local fixture provider and real JS adapter](../scripts/check-debugger-agent.py). Run from the monorepo root after building; `--dev` selects the debug binary. The fixture provider proves the agent tool and current permission route, not external model quality. Earlier review records below used the former per-control approval policy. A separate configured Tiny Agent ACP review using the real Anthropic profile completed breakpoint verification, locals 41 → 42, stepping, retained stdout `42`, and group termination. Its initial minimal-launch failure drove shared JS defaults, clearer session IDs, adapter stderr retention and pending-command wording. Output rows include telemetry alongside stdout/stderr; inspect `category`. Real debugpy tests remain separately opt-in.

Sources: [JS adapter release](https://github.com/microsoft/vscode-js-debug/releases/tag/v1.140.1), [child-session implementation](https://github.com/microsoft/vscode-js-debug/blob/v1.140.1/src/dapDebugServer.ts), [TypeScript source maps](https://code.visualstudio.com/docs/typescript/typescript-debugging), [CodeLLDB](https://github.com/vadimcn/codelldb), [Java debug setup](https://github.com/microsoft/java-debug).

See [Configuration](CONFIGURATION.md) for personal settings, stack profiles, agent connections, MCP grants and plugin settings.
