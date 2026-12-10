# Interaction and accessibility follow-up

Review date: 2026-12-10. This follows the [component audit](UX_COMPONENT_AUDIT.md). The checks cover rendered chat states, reading and keyboard flows, native macOS accessibility, core agent behavior and release execution timings. They do not establish that every provider, platform or assistive technology works.

## Changes

| Trigger | Observed defect | Correction and evidence |
|---|---|---|
| Read CLI status through accessibility APIs | The visible phase was absent; only generic progress was available. | Expose Thinking, Working with the step name, Responding and Stopping as polite status updates without moving focus. Regression failed before the change. |
| Name the CLI input before and after typing | The input had no accessible name. | Keep **Message the CLI** independent of the placeholder and draft. Confirmed through the native macOS accessibility tree and event-driven tests. |
| Inspect thinking, tools and request/output disclosures | Custom disclosures appeared as selected checkboxes; tool names omitted their outcome. | Use expanded/collapsed semantics and include the tool state in its accessible name. Clear selection/toggle metadata while retaining visual styling. |
| Audit a phrase or shell prompt | Sparse OCR assigned one word the entire line's bounds. | Independently re-read the local line. Clear a warning only with separate exact-token reads, or a uniquely recovered neighbor and a measured background gap between its ink and the other word. Struck-through words use the latter check; ambiguous evidence retains the warning. |
| Audit a menu edge | Shadows and antialiased focus strokes looked like duplicate borders. | Require two distinct strokes separated by background, with flat surrounding pixels. Genuine double-border fixtures still fail. |
| Footer controls touch the window edge | Full-height targets left no outer inset. | Use a 22-point control row in a 30-point footer, with 4-point vertical and 8-point horizontal padding. |
| Open AI panel or resize window | Toasts shifted left with the panel width. | Anchor to the window bottom-right above the footer; constrain width to the viewport. The resize regression failed before the change. |
| Deleted filename | Font metrics determine the built-in strike position, rather than visible letters. | Shared glyph-mesh strike centers the line on filename ink, excludes prefix/folder and handles elision without a second text layout. |

## Behavior covered

| Area | Checks |
|---|---|
| Message list and rendering | Compact/wide layouts, Markdown, tables, Mermaid, images, long output disclosures, preserved reading position and Follow latest. |
| Thinking and tools | Collapse/reopen, state persistence through completion, tool request/output identity, running/failed/denied/interrupted outcomes, reduced motion and accessible expansion. |
| Plans and tasks | Snapshot replacement, session identity, restored step identities, completed versus unfinished steps, stopped/failed outcomes and inspection of finished plans. |
| Agent execution and instructions | Typed tool envelopes, instruction payloads, guarded edits, questions without duplicate approval, native tools, plan tool and parallel swarm/session isolation. These are local protocol and execution tests, not fresh commercial-provider certification. |
| Keyboard and approvals | Cmd+L, typing, Tab/Shift+Tab, Enter/Space activation, IME ownership, send chords and no approval during focus traversal. |
| Native accessibility | AX roles, names, values and focus in the actual macOS app. Expanded state is verified in AccessKit unit tests; the macOS snapshot did not expose AXExpanded for these buttons. Spoken VoiceOver output is not evaluated. |

## Results

The layout pass passed **552 app tests and 46 shared-UI tests**, with one manual profiler test ignored. Earlier in this follow-up, **337 agent tests, 128 core tests and one core integration test** passed. Strict app/UI clippy and structure checks passed. The final focused resize/footer tests also passed (10 tests); viewport widths include 320, 640, 1280 and 1600 points. The earlier 20 captures were re-analyzed with the corrected detector: **20/20 pass**, without changing their pixels or suppressing scene-specific warnings. Original evidence remains intact.

Native evidence is split by build so earlier screenshots are not presented as final-layout captures:

| Native pass | Result |
|---|---|
| Chat/accessibility baseline, 102 scene/theme cases | 93 passed initially. Re-analysis of unchanged pixels resolved four detector warnings, leaving 97 passes, four capture deadlines and one terminal OCR warning. |
| Final layout build, 18 scene/theme cases | 15 automatic passes, two terminal-prompt OCR warnings and one Light model-menu capture deadline. Notifications, footer and deleted-file rendering were inspected in the actual Light/Dark captures. Both prompt warnings were visually reviewed: the leading ring and path are separate. Raw detector warnings remain in the report. |
| Final native accessibility captures | Both scenes passed. Tool/reasoning/request/output headers expose AXButton roles and descriptive names. |
| Native keyboard | Cmd+L focuses the named CLI composer; typing retains its accessible name; Tab reaches provider choice and Shift+Tab returns to the draft. |

The final layout run also recovered the earlier thinking, editor-top, Dark gallery-motion and Dark model-menu captures. It does not erase the unsuccessful attempts. Screenshot timing is supporting evidence, not a substitute for the dedicated profiler.

The user requested that other jobs keep running. The profiler's normal-load gate remains unchanged at a one-minute load average below 2. Any forced run on this shared machine is explicitly labeled shared-load evidence and cannot support a normal-load performance claim.

Artifacts are under `.octocode/tmp/ux-followup/` in the parent checkout. They include failing-before tests, accessibility snapshots, native keyboard events, raw OCR cross-checks and timing logs.

## Shared-load performance and resources

Measured on 2026-12-10 before the subsequent scrolling pass, while other jobs continued; load average rose from 5.40 to 14.26. The normal-load gate refused this environment. The forced profiler produced 34 of 39 timing samples; five missing samples remain incomplete.

| Check | Actual result | Limit / interpretation |
|---|---|---|
| Frame p95 at rest | 0.84–4.42 ms across 9 valid samples | 3 missing samples; includes startup/settling frames. |
| Frame p95 while scrolling | 0.56–2.50 ms across 16 valid samples | 2 missing samples. |
| Keystroke-to-frame p95 under terminal flood and search | 12.28–15.13 ms, all 9 samples | 50 keystrokes per sample, 800/1900/4000-line files. |
| First UI entry, three production launches | 126–132 ms | 200 ms ceiling; not an optical first-pixel measure. |
| Idle CPU over six seconds | 0 ms measured in all three launches | 50 ms ceiling; limited by the process-counter resolution. |
| RSS with a shell | 106,464–114,400 KiB | 153,600 KiB ceiling. |
| Surviving child processes | 0 in all three launches | Separate from heap leak detection. |
| Production binary | 11,347,136 bytes | **Fails** the 11,272,192-byte ceiling by 74,944 bytes (0.66%). |
| macOS live heap snapshot | **287 reported leaks, 14,320 bytes** | Detector reported a restricted/non-debuggable process. Visible root cycles involve NSXPCConnection/AppIntents; attribution and growth are not established. No leak-free claim. |

A sampled stalled run had its main thread waiting in the macOS event loop, rather than actively rendering. This does not establish why frames stopped. The binary size budget, missing timing samples, native AXExpanded exposure and restricted-process heap findings remain open. Fresh commercial-provider runs and large streaming-output profiling are outside this completed measurement set.

## Unified scrolling follow-up

The follow-up uses one egui scroll policy for standard views and terminal history: visible overflow thumbs, stable reserved gutters, bounded wheel movement and shared dragging. Terminal history is represented by a virtual extent, so dragging does not create a widget for every historical row. Keyboard reveal moves to the nearest required edge.

A shared list navigator now applies Up/Down in event order, stops at either end and preserves modified keys and releases. It is used by Explorer, sidebar lists, command/recent/path pickers, agent suggestions and LSP completion. Query text retains Home/End. The most recently clicked sidebar owns arrows even when the pointer rests over another panel.

Validation: **555 app tests and 49 shared-UI tests passed**, one manual profiler test ignored; strict app/UI clippy, structure and documentation checks passed. The new terminal test starts a real child that produces 3,000 lines, clicks and drags the scrollbar, verifies history moved and verifies no text selection was created. Existing fractional-wheel/selection tests still pass. The initial 20 native scene/theme cases produced 14 automatic passes, four terminal checks obscured by the startup notification, one capture deadline and one gallery OCR warning. The editor/search wheels, picker arrows and chat reading/image flows passed in both themes. A coordinate-based notification dismissal proved brittle after the fixture gained TOML; the durable scene now targets the named Dismiss control. Native accessibility-button dismissal on the frozen tested binary let both terminal track-click and wheel scenes pass in Light and Dark (4/4). The screenshots show older numbered output, a positioned scrollbar thumb and the Bottom control. Gallery symbol/prompt OCR warnings remain recorded.

Fresh single-run scrolling measurements on that binary, at load average 7.06: 4,000-line editor **1.15 ms** frame p95; 1,500-file tree **0.60 ms**; split diff **0.81 ms**; terminal scrollback **0.72 ms**. The 800- and 1,900-line runs produced no timing sample. These four samples demonstrate execution under shared load, not a normal-load certification.

### Current-tree integration check

The scrolling suite and its strict lint passed before concurrent agent/config edits. A subsequent retry is **not green**: strict lint reports a private-interface mismatch in `worker_capabilities.rs`, implicit default type in `warm_follow.rs`, and a single-variant wildcard in `swarm_worker.rs`. The structure check reports `warm_follow.rs` at 404 lines against the 400-line limit. These files are being edited independently; their work was preserved.

Three CLI authentication tests passed after a borrow-order correction that preserves credential policy. A new Responses refusal regression initially failed, then passed on the latest source retry. The earlier full Responses subset had 16 passes and one failure; only that failing case was rerun.

Native scrolling measurements use the frozen tested binary. The later named-notification-dismissal audit hook has not been exercised in a freshly built binary because the current-tree lint gate failed. Actual native AX dismissal followed by track-click/wheel input passed all four terminal cases. Documentation checks and `git diff --check` passed. This is a verified scrolling change with outstanding integration checks, not an all-features certification.
