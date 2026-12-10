# Workspace, UI and memory validation

Validation date: 10 December 2026. This report separates observed results from unchecked scope. The optimized retention profiler passed. All 15 corrected native executions and final strict lint passed. The four- and eight-workspace native benchmarks also passed. The first profiler build failed when its temporary directory disappeared during linking; its retry completed and supplies the measurements below.

Evidence is retained under `.octocode/tmp/workspace-resume/` in the parent checkout. Native reports include a frozen binary SHA-256. Rust checks ran in a shared working tree; these are compiled snapshots, not an immutable final commit.

## Fixes and proving checks

| Issue | Change | Evidence |
|---|---|---|
| Closed workspaces retained committed dirty-buffer snapshots in the writer cache | Release the idle writer after its durable close acknowledgement; keep pending/in-flight writes | Recovery test holds a weak reference and proves the closed writer is dropped; draft and split restoration still pass |
| Toasts covered the chat editor composer | Defer toast overlays while chat owns the editor; retain notifications in history | Behavioral notification test and native Light/Dark captures |
| Tool-card edge touched the floating scrollbar | Reserve a shared-token gutter in the transcript | Twelve visual captures pass border, overlap and expected-text checks |
| Native smoke mode bypassed persistent terminals | Enable the real daemon; require owned live IDs and observed orphan reaping | Six resource cycles show one owned terminal and a reaped helper |
| Thirty-second smoke watchdog stopped progressing long flows | Pass the supervising runner's explicit deadline into the scripted app | Twelve repeated close/reopen cycles complete; native suite passes |

## Automated checks

| Check | Observed result |
|---|---|
| Initial whole-workspace suite | 1,304 passed, 2 failed, 15 ignored |
| Complete serial agent rerun | 289 passed; both initial agent fixture-startup failures resolved |
| Latest complete app suite | 526 passed, 0 failed, 1 manual profiler ignored |
| Consolidated suite accounting | 1,307 passing after replacing the original agent/app counts with their complete reruns; not one fresh all-green command |
| Workspace strict Clippy | Passed after the final changes: all targets, scripted feature, warnings denied |
| Focused CLI-provider tests | 11 passed, including retry/error classification and real child cancellation |
| Recovery regression tests | 3 passed, including writer release and draft/split recovery |
| Plugin toolkit / visual-audit helpers | 5 / 6 passed |
| Real JavaScript and TypeScript debugger adapters | 2 passed: breakpoints, locals, stepping and stopping |
| Installed language servers | 7 real-server cases exercised; two additional cases returned early because six executables were unavailable |
| Structure / release metadata | Rust file sizes and crate boundaries passed; six release assets checked |

Missing language servers: `vscode-json-language-server`, `vscode-css-language-server`, `vscode-html-language-server`, `yaml-language-server`, `bash-language-server`, and `typescript-language-server`. Installation failed because the package registry was unreachable. Early returns are not live integration passes.

## Native UI

Twelve optimized chat captures (six scenes in Light/Dark) passed expected text, overlap, clipped-edge and doubled-border checks. Whole-frame p95 ranged from 2.0 to 3.9 ms. Finished chat rendered at 2 fps with no changed regions; active thinking/output rendered around 30–31 fps. The colored-control OCR pass verifies white text on saturated approval buttons without weakening the expected-label check. These checks do not establish complete accessibility or screen-reader coverage.

The native run exercised editing, Unicode save, undo/redo, discard/cancel, settings, menu dismissal, scrolling, workspace close/cancel/reopen, keep-running, and actual window close followed by a new process restoring the dirty draft. A later foreground run stopped drawing during undo/redo and was interrupted; its log and process sample are retained. The isolated-input rerun resumed immediately when its window was brought forward. The rest of that run and its benchmarks used a macOS System Events helper to keep only the owned test window frontmost every two seconds, plus a temporary display-awake assertion. This visibility intervention is part of the benchmark conditions; no occluded wall-clock wait is interaction latency. The original run retained failures for type-save, repeated workspace retention and eight-workspace typing; the latter two reached the standalone smoke deadline. The corrected run (`native-isolated/1796896296367076000/report.json`) passed all 15 executions, including 12 consecutive dirty-workspace close/reopen cycles. It includes a separate new-process reopen check.

## Memory: zero-leak gate remains failed

macOS `leaks --atExit` reported **288 allocations / 18,816 bytes** in both a minimal type/save run and a six-cycle resource stress run. Both reports group every reported allocation under the same three `NSXPCConnection` root cycles originating in Apple's `AppIntents` / `LinkServices` connection setup. This is evidence of a framework-associated baseline, not permission to suppress the failure or claim zero leaks. No additional allocation group was reported in the stress run.

The stress run finished every cycle with zero open tabs, closed histories, live search workers and open LSP documents. One persistent daemon terminal remained owned; the deliberately detached helper was reaped. Instrumented settled UI RSS rose from 150,464 to 158,976 KiB across six cycles. Allocator/GPU caches and scanner instrumentation affect RSS, so this short run does not prove a long-run plateau.

The scanner runs are `leaks/1796895690631391000` and `leaks-baseline/1796895723052280000`. Both intentionally remain failed in their JSON reports. The automated weak-reference test separately proves the application-owned closed-writer retention fix.

## Native multi-workspace measurements

All runs used frozen binary SHA-256 `5d9c7cf1698f44f0fafa8590ed016c0c73a1d1a380fb26057a2144306b392317`. Each parked workspace opened a real daemon-backed shell and produced 20,000 lines during setup. The typing phase drove 50 inputs, five searches over 4,000 matches, and live foreground terminal output. This measures warm workspaces with retained terminal output plus foreground load; it does not demonstrate eight simultaneously streaming model agents. No LSP server was active in this fixture.

| Warm/active workspaces | Scroll frame p95 | Typing p95 / worst | Peak UI RSS during typing |
|---:|---:|---:|---:|
| 1 | 0.92 ms | 14.20 / 14.34 ms | 156,592 KiB |
| 4 | 0.95 ms | 14.00 / 14.78 ms | 305,472 KiB |
| 8 | 1.04 ms | 14.41 / 17.77 ms | 416,592 KiB |

One-minute machine load at report completion was 10.50 / 9.71 / 8.47. Reports: `native-isolated/1796896296367076000`, `daemon-bench-4/1796896576578538000`, and `daemon-bench-8/1796896606410473000`. These observations are not a quiet-machine release gate or a comparison against a pre-change binary. Multi-workspace peak RSS includes warm terminal scrollback and is not the single-workspace idle-memory budget.

The corrected, uninstrumented six-cycle resource run settled at 128,352 → 132,704 KiB. All cycles had zero closed histories, open tabs, search workers and LSP documents; the persistent terminal ID stayed stable and the helper ID remained reaped.

## Optimized retention and hot paths

The release profiler completed 30 workspace switch/eviction cycles. Exactly nine `TextEditState` objects remained, matching the warm-pool allowance plus the active editor. Settled RSS was 108,736 / 110,272 / 111,072 / 111,248 KiB at cycles 1 / 10 / 20 / 30: +2,512 KiB overall and +176 KiB over the last ten cycles. This is a short bounded-retention observation, not an unlimited soak guarantee. Evidence: `profile-memory-retry.log`.

| Measured operation | Release result |
|---|---:|
| Quick Open over 200,000 paths, median | 17.328 ms |
| Piece-buffer position near end of 16 MiB, median | 9.375 µs |
| Full-string position scan on the same text, median | 14.158 ms |
| Shared text snapshot clone, median | 708 ns |
| File tree with 3,000 entries | 82 µs, 32 emitted shapes |
| Persist 64 terminal snapshots, 8 MiB raw | 655.69 ms; 319,488-byte database |
| Trust lookup through 12 path levels, median | 44 µs |
| Tokenize 100,000 lines | 125.65 ms |
| Cached terminal view, 200 runs | 14 µs |

These are in-process release profiles, not native end-to-end interaction timings. Persistence and other bulk work must remain off the UI thread. The 200,000-path Quick Open result still exceeds one 60 Hz frame; these measurements do not establish the absence of all inefficiencies.

## Limits

Performance samples were taken under shared machine load, not the quiet-machine release gate. Peak RSS samples cover the UI process, not the daemon plus shells. Native UI events run through the real application renderer and its scripted event driver; they are not human-operated accessibility tests. Live paid provider accounts, all operating systems, arbitrary plugin combinations and unlimited-duration sessions are not certified by this pass.
