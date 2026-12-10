# Debugger validation — 2026-12-10

## Scope

Tested on macOS ARM64 with Node 26.13.0. The large source tree is [vercel/next.js at 1546eac68f797b059c51cb3f5cef80d9289a40d0](https://github.com/vercel/next.js/tree/1546eac68f797b059c51cb3f5cef80d9289a40d0): 36,719 files and 165,572,875 source bytes, obtained from the immutable source archive. No Next.js source was edited and no framework dependencies were installed.

The test compiles the actual `add-path-prefix.ts` and `parse-path.ts` router utilities with source maps, then calls them from a disposable Node harness. This exercises real imported TypeScript in the complete source tree; it does **not** establish debugging coverage for a running Next.js development server, browser React components, bundler transforms, hot reload, or every package in the monorepo. The archive has no Git history. GUI runs bound Git discovery at the archive's parent so they opened Next.js rather than the surrounding Octocode repository.

[View the captured native debugger](../README.md#debugger).

## Features exercised

| Feature | Evidence |
|---|---|
| Bundled adapter and child targets | Three fresh launch/stop cycles through `start.sh` and the workspace debug tool |
| Original TypeScript breakpoints | Verified breakpoint in `add-path-prefix.ts` before its first execution; pre-launch and post-entry updates |
| Continue and all three step controls | Step into `parsePath`, inspect `hashIndex`, step out, continue to caller |
| Stack and frame selection | Select caller, inspect its `prefix`, return to top frame |
| Nested variables and pagination | Inspect `inputs[0].meta.count`; walk every one-row continuation without duplicates |
| Stale-state protection | A control using the prior frame generation is refused |
| Output and clearing breakpoints | Retained JSON stdout contains the real router result; empty breakpoint list clears the source |
| Launch termination | Stop closes every target in the session group |
| Attach and detach | Attach to separately started Node, hit the original TS breakpoint, detach while preserving that process |
| Native UI | Light and Dark captures show the real paused source, locals, stack, verification, execution marker and docked console |
| JS, TS and Rust small programs | Separate real-adapter workflow through `start.sh`; Rust uses symbols and system LLDB |
| Python | Separate opt-in real debugpy launch and TCP attach tests |
| Tiny Agent | Actual configured Anthropic ACP review: source read, breakpoint, locals 41 → 42, stdout and group stop; deterministic provider test also checks the approval route |
| Optional downloads | CodeLLDB pinned download/hash verified; registering a custom recipe downloads nothing until explicit install |
| Protocol failures and limits | Deterministic tests cover capabilities, rejected controls, stale responses, breakpoint updates, bounded output and trust checks |

## Defects found and repaired

1. Imported TS breakpoints became verified after execution passed them. The standalone Microsoft adapter lacked workspace context, and forced source-map instrumentation bypassed Node's normal prediction path. Supply workspace context and use Node's default prediction mode. The live TS regression now imports its mapped module rather than only debugging the entry file.
2. Attach mode omitted the configuration's `request` field, allowing the standalone adapter to choose launch defaults. Derive it from the selected mode; the real attach/detach case now passes.
3. Large project paths clipped breakpoint status/actions. Show a compact filename with the full path in a tooltip. Keep the selected call-stack frame independent of the execution frame.
4. Pending and unverified breakpoints looked active. Use hollow markers until verified, and expose the adapter's pause reason in status.

## Reproduce

After building with `tinyvscode/start.sh --build --help`, run from the Octocode root:

```sh
python3 tinyvscode/scripts/check-debugger-repo.py /absolute/disposable/next.js
```

The path must contain the Next.js source tree. The script creates `tinyeditor-debug-audit/` inside it and uses the existing workspace TypeScript compiler; use a disposable archive extraction. `--dev` selects the development binary. Timings include JSON-RPC, asynchronous adapter acknowledgement and status polling at 20 ms intervals. They are wall time, not adapter CPU time.

## Release measurements

Measured with the default release launched through `start.sh`, then a frozen copy for native window timing. The machine reported load averages 43.49 / 37.00 / 33.90 during validation; these are loaded-desktop samples, not a controlled performance comparison. A cold OS cache was not enforced.

| Operation | Samples | Median | Range |
|---|---:|---:|---:|
| headless workspace ready | 1 | 79.92 ms | 79.92–79.92 ms |
| launch to entry | 3 | 539.24 ms | 535.50–753.22 ms |
| continue to source breakpoint | 3 | 118.56 ms | 108.27–120.75 ms |
| step into | 3 | 110.82 ms | 105.67–112.10 ms |
| select frame | 3 | 51.72 ms | 44.09–54.54 ms |
| step over | 3 | 108.68 ms | 100.30–113.77 ms |
| step out | 3 | 113.30 ms | 107.48–116.86 ms |
| continue to caller | 3 | 96.37 ms | 95.88–100.20 ms |
| step to output | 3 | 116.67 ms | 110.00–117.15 ms |
| stop group | 3 | 83.69 ms | 82.24–110.72 ms |
| attach to first pause | 1 | 353.75 ms | 353.75–353.75 ms |
| attach to source breakpoint | 1 | 104.94 ms | 104.94–104.94 ms |
| detach group | 1 | 26.04 ms | 26.04–26.04 ms |

Release: **10,914,096 bytes (10.41 MiB)**; gzip level 9: **6,262,971 bytes (5.97 MiB)**. SHA-256: `583d01030c090d1bc3cea311107bb00848cb982eedab5879691f04391802e7bf`. This includes the 437,868-byte compressed JS/TS adapter payload. Node and optional heavy debuggers are excluded. That earlier build was below the 11,010,048-byte binary budget; see the later recheck below.

### Native window budget

All three launches of the complete Next.js source tree passed every existing budget, with no ceiling changes:

| Check | Observed | Limit |
|---|---|---|
| First frame | 140 / 117 / 139 ms | 200 ms |
| CPU over six idle seconds | 20 / 20 / 20 ms | 50 ms |
| Resident memory with shell | 123,376 / 122,832 / 118,288 KiB | 153,600 KiB |
| Leaked child processes | 0 / 0 / 0 | 0 |

Run `scripts/budget.sh` with `BUDGET_WORKSPACE` pointing to the archive, `BUDGET_RUNS=3`, `BUDGET_INPUT=isolated` and a `BUDGET_TMP` below `.octocode/tmp`. For an archive inside another repository, set `GIT_CEILING_DIRECTORIES` to its parent. These measurements open the native editor and shell; the separate debug-operation timings above measure the active debugger workflow.

### Actual Tiny Agent review

The final release completed a second post-fix review through the configured Anthropic ACP provider, with nine debugger approvals. The model directly observed verified breakpoint and step pause reasons, locals 41 → 42, stdout `42`, and every target inactive after stop. The deterministic ACP provider check also passed with five approvals. The review suggested waiting for asynchronous completion and defaulting omitted IDs; explicit IDs remain required to prevent stale-session controls. Earlier review feedback already produced clearer pending-command wording, pause reasons, missing-ID errors and adapter stderr retention. The model still omitted IDs on one output request and recovered from the explicit error; this is retained as usability evidence, not hidden as a clean first attempt.

## Cleanup and efficiency recheck

A later 2026-12-10 rebuild of the shared tree found a release-size regression: **15,419,472 bytes (14.71 MiB)**, including 54,448 Mach-O symbols. Restoring explicit `strip = "symbols"` on the application package returned the symbol count to 388. The resulting build is **11,080,544 bytes (10.57 MiB)**, or **6,364,536 bytes (6.07 MiB)** with gzip level 9. Its SHA-256 is `10d76323b2d44623627786117fc2a51b35f8ad70d0687a0c6a21eb6d7402865e`.

**The size gate still fails:** this snapshot exceeds the unchanged 11,010,048-byte budget by **70,496 bytes (68.8 KiB)**. The earlier 10.41 MiB result above describes an older build. Concurrent application changes mean the difference is not attributable solely to debugger work.

The cleanup removed duplicate stack-frame navigation and stopped constructing a discarded default debugger when drawing the console. A new regression test reproduced pending breakpoints appearing filled; missing or partial verification now keeps those markers hollow. Both gutter tests, focused strict clippy, structure checks and release metadata checks passed. No runtime dependency or capability was removed.

The same 36,719-file Next.js source tree passed three complete launch/inspection/step/stop cycles plus attach/detach on the rebuilt release. Native window measurements:

| Check | Three observed samples | Result |
|---|---|---|
| first frame | 148 / 113 / 126 ms | Pass |
| idle CPU in 6 s | 0 / 10 / 10 ms | Pass |
| memory with a shell | 125,504 / 122,240 / 122,464 KiB | Pass |
| leaked child procs | 0 / 0 / 0 processes | Pass |

All runtime limits passed on all three launches; the combined budget gate reports **0/3** because binary size fails each time. CPU counters have roughly 10 ms resolution; a zero sample does not establish literally zero CPU usage. The machine load averages were 6.75 / 8.67 / 6.60, so these remain loaded-desktop observations rather than a controlled comparison.

| Debug operation | Median wall time |
|---|---:|
| launch to entry | 514.38 ms |
| step into | 94.28 ms |
| step over | 98.89 ms |
| step out | 96.96 ms |
| select frame | 47.11 ms |
| stop group | 98.16 ms |
| attach to first pause | 365.06 ms |
| detach group | 26.02 ms |

These measurements do not cover sustained console flooding, large variable trees, many simultaneous child targets or Windows/Linux. Output retention remains bounded per target to 1,024 entries and normally 1 MiB; a single oversized entry stays whole.

## Remaining limits

The implemented workflow is rated **4/5**, not full VS Code parity. Watches/evaluate, variable mutation, conditional/function breakpoint editing, pause-on-demand, restart, multi-thread selection, reverse `runInTerminal`, and adapter-side variable paging are not exposed. Java bootstrap and browser React debugging were not validated. Node is required separately; only the JS/TS adapter is bundled. Other adapters download only by explicit opt-in. Windows/Linux and screen-reader interaction still need live validation.

A subsequent architecture review fixed a persistence ordering defect behind the earlier parked-terminal failure: parked terminal-list saves now use the active workspace’s serialized writer. Four new regression tests cover partial-state coalescing, an update behind an in-flight active save, updates during synchronous flush, and retention of a queue still held by a caller. The app suite passed (469 passed, 1 ignored), including the parked-terminal integration test; the final writer suite passed all seven tests. Strict Clippy and structure checks passed. This review did not rebuild or remeasure the release binary; the size and runtime measurements above describe the earlier frozen snapshot. Scrollback writes remain separate from terminal-list commits.

## Core optimization follow-up

The follow-up implements completed-child retirement with retained output origin, changed-file breakpoint propagation, cached console byte accounting, incremental buffer summaries, bounded parallel symbol-walk validation with corrected recency, Unix history projection caching, and tracked asynchronous parked-workspace persistence.

Affected-crate runs passed 974 tests (3 ignored): tiny-app 484, tiny-core 119, tiny-lsp 94, tiny-agent 277. Real JavaScript, compiled TypeScript source maps and Rust passed through `start.sh`; Tiny Agent ACP with the local fixture provider passed the real JS workflow under the current automatic workspace-UI permission policy (zero prompts). The earlier approval counts above describe historical runs, not today's policy.

These checks establish correctness and reduced repeated work, not a quiet-machine latency comparison. Symbol metadata validation remains in place for freshness; non-Unix history reads remain authoritative. The final build/lint/size evidence is recorded in the core-optimization report.

The final snapshot is **11,113,872 bytes (10.60 MiB)**, gzip **6,389,894 bytes**, exceeding the unchanged size ceiling by **103,824 bytes (101.4 KiB)**. A frozen-binary native run opening tinyvscode passed the four runtime bounds: first frame **126 ms**, idle CPU **20 ms / 6 s**, RSS **114,656 KiB**, leaked children **0**. These are a different workload and build from the earlier Next.js runs. Strict Clippy for the four affected crates, all targets with `--no-deps`, passed. [Full evidence and limitations](../../.octocode/reports/tiny-core-optimizations-2026-12-10/report.md).
