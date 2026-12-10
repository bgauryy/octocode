# Rendering system: architecture, evidence, and improvements

This guide explains how `tinyeditor` renders its desktop UI, where work is avoided, and where performance or correctness still needs improvement. Read it before changing editor layout, text caches, plugin views, repaint scheduling, or their benchmarks.

**Assessment, 10 December 2026:** the native rendering architecture has useful, tested optimizations. It does not make every frame or keystroke independent of document size. The strongest next investments are consistent cache invalidation, wrapped/long-line correctness, and precise measurement boundaries. A Leptos speed advantage has not been measured.

This review follows the local working tree, which has concurrent edits. Source findings describe the inspected implementations; test results describe the snapshots compiled during this review. It is not an immutable release certification.

## Architecture and ownership

The main UI is native Rust using egui/eframe 0.38 with the `glow` backend. WebAssembly runs extension logic in `wasmi`; it is not the main UI renderer. Tiny Agent also uses the pure evaluator for [before/after tool hooks](AGENT_HOOKS.md), which run in the agent/workspace host path and do not draw UI frames. AccessKit is enabled. Optional web tabs use native WebViews, so the application can use a browser engine outside its main renderer. See [application dependencies](../crates/tiny-app/Cargo.toml), [native startup](../crates/tiny-app/src/main.rs), and [WebView integration](../crates/tiny-app/src/shell/web/native.rs).

```mermaid
flowchart TD
  input["OS input / worker wake / scheduled timer"] --> loop["eframe event loop"]
  loop --> logic["App::logic: results, terminal state, lifecycle"]
  loop --> ui["App::ui: state, layout, input handling, shapes"]
  logic --> ui
  ui --> views["Editor / terminal / chat / plugin views"]
  views --> cache["Cached galleys, snapshots, visible content"]
  cache --> shapes["egui shapes"]
  shapes --> tess["Tessellation into clipped primitives"]
  tess --> gl["glow texture updates and GPU submission"]
  gl --> display["Buffer swap / compositor / display"]
  workers["Git / search / LSP / plugin workers"] --> messages["Messages + repaint requests"]
  messages --> loop
```

| Layer | Owns | Does not establish |
|---|---|---|
| `tiny-core` and domain crates | Buffers, workers, plugin execution, terminal model, filesystem and protocol operations | Pixel layout or presentation |
| `tiny-ui` | Shared controls, typography, colors, motion, scrolling, virtual lists and chunked text layout | Application state or plugin execution |
| `tiny-app` | View state, input routing, cache ownership, message application, egui shapes | GPU completion or optical display timing |
| egui/eframe + glow | UI integration, text layout primitives, tessellation, texture updates, native presentation | Application-specific large-file or plugin scheduling policy |

The UI is immediate mode with retained application caches: requested frames execute view code again, while expensive derived results can survive between frames. It does not require a continuous redraw loop. Conversely, a cached galley does not mean that all traversal, allocation, input handling, tessellation, or GPU work disappears.

The frame entry points are [app/frame.rs](../crates/tiny-app/src/app/frame.rs). `logic` continues processing work when the window is not drawn; `ui` handles the visible workbench. Both call the result scheduler and pump terminals. That supports hidden-window progress, but their budgets must be understood per invocation, not as one global frame budget.

## Editor: three different costs

### Whole-document text widget

At up to 2,000 lines and up to 1 MiB, the editor uses the whole-document `TextEdit`. Above 800 lines, syntax coloring is windowed, but the widget/layout still represents the whole document. **Windowed syntax coloring is not viewport-only text layout.** See [editor routing and caches](../crates/tiny-app/src/editor/view/mod.rs) and [text widget](../crates/tiny-app/src/editor/view/text_area.rs).

The cache key includes text hash, wrap width, font, colors, language identity, bracket-colorization preference, syntax window and folds. Checking whether the existing galley contains the same source still compares text bytes. Reuse avoids rebuilding the layout, not necessarily a linear comparison.

Long layout jobs can use `ChunkedLayout` after 256 newline characters. It makes content-dependent chunks of 24–192 lines, hashes each chunk's text and formatting, reuses matching galleys and concatenates their rows. Unchanged chunks avoid shaping. Each call still scans the text, constructs chunk jobs, copies their text, hashes them, builds a replacement map, and traverses rows during concatenation. Therefore a one-line edit is **not** globally O(one chunk). See [long_text.rs](../crates/tiny-ui/src/design/long_text.rs).

### Viewport text widget

Above 2,000 lines **or** 1 MiB, `show_windowed_editor` extracts a line window and gives that string to `TextEdit`. The source is [windowed_edit.rs](../crates/tiny-app/src/editor/view/windowed_edit.rs).

For a viewport containing `V` logical rows:

1. Compute the top logical line from vertical offset / row height.
2. Round down to a `V`-line bucket.
3. Select from `bucket - V` to `bucket + 3V`, clamped to the document.
4. Represent omitted lines with top and bottom spacers.
5. Reuse the window galley while its key matches.

The window contains at most approximately **4V logical lines**, not exactly three viewports. The extra margin lets scrolling within one bucket reuse its layout. The galley key includes window text hash, wrap width, row height, atlas epoch, display scale, entering lexer state, font, colors, and language pointer.

Even a cache-hit frame extracts a window string, clones it for edit comparison, counts characters and hashes text. Those costs are proportional to selected bytes. A one-line multi-megabyte file selects that entire line; there is no horizontal byte window in this path. The comment claiming strictly `O(viewport_rows)` needs this qualification.

### Lexer and edit propagation

[Sparse checkpoints](../crates/tiny-app/src/editor/view/checkpoints.rs) retain entering lexer state every 256 logical lines and invalidate affected suffix checkpoints after edits. Typing inside a previously visited region can reuse the prefix. A cold jump far down a file must build the missing prefix checkpoints; editing near the top can invalidate much of that work. This is not a constant-cost random-access lexer.

[Window edit application](../crates/tiny-app/src/editor/view/windowed_edit/edit.rs) finds a UTF-8-safe changed span and applies it through `Editor::apply_byte_edit`. The [editor](../crates/tiny-app/src/editor/files/editor.rs) updates both the chunked buffer and a full `String` mirror. The [piece buffer](../crates/tiny-core/src/buffer/piece.rs) splices chunks, then [rebuilds all group summaries](../crates/tiny-core/src/buffer/piece_ops.rs). An insertion into the full string can move its suffix. These are remaining document-sized costs even when shaping is bounded.

Snapshot creation is lazy: the first whole-buffer snapshot after an edit copies text; later `Arc` clones are cheap. Describe that as amortized reuse, not universally O(1) snapshot creation. Large-file editing also skips the ordinary whole-text history snapshot above its threshold; performance comparisons must disclose this behavioral difference rather than count it as a free optimization.

## Cache correctness and cleanup

| Cache | Reuse / invalidation today | Review finding |
|---|---|---|
| Window galley | Text, wrap, row, scale, font, colors, lexer state, language pointer, shared atlas epoch | Most explicit dependency key; language identity is a raw address rather than a retained identity |
| Whole-editor galley | Text/layout/style key plus `ChunkedLayout::fresh` | Key omits explicit display scale and computed row pitch |
| Chunk galleys | Hash of `LayoutJob`, shared atlas epoch | Scale is not part of the chunk key; concatenation cannot reshape an old cached chunk |
| Terminal runs | Text hash, font size, foreground; verifies text equality | Omits font family and display scale; own atlas-fill tracker |
| Terminal snapshot | State epochs, grid size and palette | Reuses the visible grid across unrelated frames |
| Markdown layout | Content/look key, width and display scale; own atlas-fill tracker and missed-pass fallback | Better scale tracking, but conservative relayout after a missed pass |

Sources: [editor cache](../crates/tiny-app/src/editor/view/mod.rs), [window key](../crates/tiny-app/src/editor/view/windowed_edit.rs), [chunk cache](../crates/tiny-ui/src/design/long_text.rs), [terminal caches](../crates/tiny-app/src/terminal/view/mod.rs), [Markdown cache](../crates/tiny-app/src/markdown/view/mod.rs).

**Confirmed mechanism, unverified visual failure:** atlas invalidation is inferred from a decreasing fill ratio. A fill ratio is not a generation identifier; a reset followed by repopulation is not guaranteed to leave a smaller sampled value. There are separate implementations in shared text, terminal and Markdown. The shared test simulates a decrease; it does not force a real atlas rollover across all cache owners. Mixed-DPI moves, font replacement and hidden-view resume need explicit regression coverage.

Cleanup already exists:

- Parking an editor clears its primary galley, chunks, line index and window galley. Some derived state remains, including sparse lexer checkpoints and other view fields; this is a warm-workspace policy, not complete memory release.
- Parking a terminal clears snapshot, text-run and inline-image texture caches. Emoji textures and Find state remain retained. Measure them across the full warm-workspace pool before changing policy.
- Terminal text-run and emoji caches clear all entries at their respective count caps. This bounds entry count but can produce recurring cache misses; it is not an LRU or byte budget.
- Closing/evicting editor state removes text-edit and scroll state. Plugin retirement and drop request worker stop. Module caching deliberately outlives individual plugins.

See [workspace parking](../crates/tiny-app/src/app/workspace/switch.rs), [editor cleanup](../crates/tiny-app/src/editor/view/mod.rs), [terminal cleanup](../crates/tiny-app/src/terminal/view/mod.rs), and [plugin retirement](../crates/tiny-app/src/app/plugins/mod.rs). No code is declared unused or safe to delete by this review.

## Plugins: execution is separate, rendering still has a cost

```mermaid
sequenceDiagram
  participant UI as UI thread
  participant W as Plugin worker
  participant G as wasmi guest
  UI->>W: Command or coalesced refresh
  W->>G: Fuel-limited guest call
  G-->>W: Serialized view data
  W-->>UI: Parsed nodes + instance generation
  UI->>UI: Reject retired generation; store current nodes
  UI->>UI: Draw stored nodes on requested frames
```

Verified properties:

- Each plugin has a dedicated worker. Discrete jobs use a 64-slot queue and refuse overflow. Snapshot events and view refreshes use replaceable maps/sets and coalesce repeated keys.
- Wasm calls reset fuel per invocation. Linear memory is limited to 64 MiB, one memory and one instance; transferred strings are limited to 4 MiB. These are separate limits, not a 64 MiB total host-process budget.
- Module preparation uses shared engine/linker state, lazy translation and a 16-entry module cache. Typed exports are resolved ahead of repeated calls.
- UI replies carry plugin generations. Replies from retired instances are rejected before applying them.

Sources: [worker](../crates/tiny-core/src/plugin_host/worker/mod.rs), [Wasm calls](../crates/tiny-plugin/src/runtime.rs), [limits](../crates/tiny-plugin/src/running.rs), [module cache](../crates/tiny-plugin/src/linker.rs), [reply handling](../crates/tiny-app/src/app/plugins/ui_ops/views.rs).

Important boundaries:

- Native UI work is still required for the stored nodes. [Plugin widgets](../crates/tiny-app/src/shell/panels/plugin_widgets.rs) traverse all supplied nodes and build labels/jobs; retaining `ViewNode` data is not retaining its complete rendered layout.
- The [parser](../crates/tiny-plugin/src/view.rs) truncates structured views to 1,000 nodes without adding an omitted-content node. This limits output but can silently hide content. Virtualization plus explicit overflow/pagination can improve both usability and scalability.
- Queue capacity bounds discrete jobs, not the bytes in each job, all distinct replaceable keys, all reply channels or the number of active plugins.
- `stop()` is cooperative. It does not preempt the current guest/host call or join the worker. Generation checks protect visible state while retiring work finishes. Fuel limits Wasm execution, not elapsed time spent in a host operation.

## Repaints, background work, and idle efficiency

The accurate claim is **no unconditional continuous render loop**, not "the entire application performs no idle work."

- [Motion](../crates/tiny-ui/src/design/motion.rs) schedules ambient frames at 33 ms while needed and stops that path for reduced motion or an explicitly invisible viewport. Active controls also have reveal/flash/caret or progress timers.
- The [repository watcher](../crates/tiny-app/src/shell/watch.rs) polls while focused with an adaptive delay, compares results and wakes only for changed results or explicit requests. It blocks on a channel when unfocused after its initial report. Polling can consume CPU without producing a frame.
- [Terminal output](../crates/tiny-terminal/src/session/feed.rs) wakes visible terminals and suppresses repeated unread notifications for hidden terminals. Synchronized terminal output has a separate [defer-and-watchdog mechanism](../crates/tiny-terminal/src/session/sync_gate.rs).
- The [message scheduler](../crates/tiny-app/src/app/receive.rs) rotates between active and parked workspaces with a 64-message cap, 16-message slices and a 3 ms elapsed-time target per call. It checks time after at least eight messages and cannot preempt a slow handler. CLI-chat polling and trailing chat/terminal maintenance are outside that measured loop. Both `logic` and `ui` call it.

The scheduler is a fairness mechanism and soft budget, not a hard 3 ms frame guarantee. Instrument handler duration and queue age before choosing tighter limits. Do not remove the hidden-window processing path to achieve a lower idle number; that breaks agent/lifecycle progress.

## Visual and interaction quality

| Mechanism | What it helps prove | Remaining boundary |
|---|---|---|
| Shared controls and tokens | Consistent spacing, focus treatment, surfaces and typography | Exceptions and custom painters still require review |
| Theme contrast adjustment | Selected token pairs are lifted toward configured contrast floors | Not every composited pixel, syntax state or custom terminal color |
| UTF-8-safe edit spans and lexer oracle tests | Text integrity and checkpoint equivalence in covered cases | Not every input method or selection across viewport boundaries |
| Cached geometry and visible painting | Avoids redundant layout/painting in covered paths | Does not guarantee wrap, DPI or font-change correctness |
| AccessKit and widget event tests | Semantic/widget support is present | Real VoiceOver/NVDA/Orca behavior remains separate |
| OCR and motion audit | Expected words, overlaps, window-edge clipping, doubled borders, centering and motion heuristics | Contrast and frame p95 are reported but do not fail the audit |

Sources: [design system](../crates/tiny-ui/src/design/mod.rs), [theme legibility](../crates/tiny-ui/src/theme/legible.rs), [visual audit](../scripts/ui-audit.py), [testing boundaries](TESTING.md).

The visual audit allows a configured small number of frames in "still" scenes; a pass is not proof of literal 0 Hz. Its clipping heuristic checks OCR boxes against the window edge, so clipping inside a pane can escape detection. Use semantic bounds tests and direct visual review alongside OCR.

### Wrapped large files need a dedicated correctness check

The windowed editor accepts word wrap and lays out wrapped galleys, but chooses its window/spacers/reveal offset from `logical_line * fixed_row_height`. Its [gutter](../crates/tiny-app/src/editor/view/windowed_edit/gutter.rs) also places one number per fixed row. Wrapped logical lines can occupy multiple visual rows.

**Likely defect, not reproduced in a native window during this audit:** scrolling, gutter alignment and go-to-line can disagree with wrapped text geometry. The current focused tests establish fixed-row window coverage and row-height invalidation. Add a narrow viewport with repeated long lines, jump to a distant line, and verify visible text, gutter, caret and breakpoint hit-testing together. Preserve wrapping semantics while introducing a visual-height index or another correct mapping.

## What the measurements establish

The [benchmark report](../benchmark/README.md) records Apple M4 Pro runs. These are historical reported values, not fresh measurements from this audit or a Leptos comparison.

| Reported metric | Historical value | What the current instrumentation means |
|---|---:|---|
| Scroll frame average | 0.68–0.93 ms | CPU-side frame/render work, excluding display wait |
| Scroll frame p95 | 1.00–1.56 ms | Same boundary; no GPU completion/scanout measurement |
| Typing under load median | 4.71–5.14 ms | Synthetic event timestamp to observed changed text length during the UI pass |
| "First rendered frame" | 105–148 ms | The `first frame after` marker runs at entry to the first UI pass |
| Desktop physical footprint, one shell | 141.61 MiB | Reported process-tree footprint; distinct from parent-process RSS |

The [typing benchmark](../crates/tiny-app/src/app/scripted/bench.rs) injects an egui text event and records completion when document length changes. It does not wait for GPU submission or presentation. Search/LSP requests attempted are not proof that a language server was active; retain actual workload counters.

[FrameStats](../crates/tiny-app/src/app/frame_stats.rs) consumes the previous frame's `eframe::IntegrationInfo::cpu_usage`. At the pinned dependency version this includes UI and rendering except vsync wait. The [scroll benchmark](../crates/tiny-app/src/app/scripted/scroll_bench.rs) resets/prints inside the UI pass, so sample alignment around start/end deserves an explicit frame-ID check before treating very short captures as exact scene boundaries.

[Startup markers](../crates/tiny-app/src/app/frame.rs) distinguish UI entry, UI-pass completion, a subsequent-pass presentation proxy, explorer load and workspace readiness. The [budget script](../scripts/budget.sh) selects UI entry. Neither that nor the subsequent-pass proxy is an optical first-pixel timestamp.

The budget script samples CPU and RSS for the parent application PID. Its leak check examines sampled direct non-daemon children; this is not a complete descendant/process-tree leak audit. Its ordinary completion path attempts daemon cleanup. The EXIT trap removes the scratch directory but does not itself terminate recorded processes on every early-failure path.

The [frame profiler](../scripts/frame-profile.sh) can swallow process failure with `|| true` and print missing timing rows. It removes scratch logs on exit and defaults outside the repository unless `PROFILE_TMP` is set. The visual and budget scripts also require explicit temporary-root variables for repository policy. Treat these as cleanup and evidence-retention improvements, not evidence that a measured run leaked.

The existing [behavioral runner](../scripts/behavior-e2e.py) is the stronger example for preserving binary identity, workload evidence and failed runs; see [TESTING.md](TESTING.md). Headless debug tests are correctness checks, not fresh release-performance evidence. Being below an 8.33 ms frame budget does not prove input-to-photon latency or "9× faster than a 120 Hz display."

## Prioritized improvements and proving checks

Priorities express review judgment. No speculative performance gain is assigned a percentage.

| Priority | Change | Why | Acceptance evidence |
|---|---|---|---|
| P1 | Unify text-cache invalidation with an explicit generation and dependency key | Scale/font/atlas rules differ across editor, chunks, terminal and Markdown | Same text at multiple scales/font families; real atlas reset; hide/resume; expected reshaping and correct glyphs |
| P1 | Correct and test wrapped window geometry | Logical-line spacers and wrapped visual rows can diverge | Narrow long-line fixture; scroll, reveal, caret, gutter and breakpoint hit regions agree |
| P1 | Name timing stages precisely and retain raw evidence | Current startup/typing labels overstate presentation boundaries | Timestamped event/update/submit stages; binary hash, samples, load and workload counters; missing data fails |
| P2 | Reduce duplicate document storage and update summaries incrementally | Full `String` suffix moves and summary rebuilds remain on edit paths | Beginning/middle/end edits at 1, 4 and 16 MiB; Unicode/LSP/history parity; allocation and CPU profiles |
| P2 | Add a long-line rendering strategy | A viewport with one huge line still copies/hashes/shapes that line | Minified single-line fixtures with wrap on/off; preserve navigation, selection and complete accessible content |
| P2 | Virtualize/cache plugin view layout and disclose omitted nodes | Wasm isolation does not bound native node-layout work; truncation hides data | Large node/text fixtures; bounded visible layout; explicit route to remaining content |
| P2 | Account for all message/maintenance work in frame telemetry | Scheduler's per-call target excludes some work and allows expensive handlers | Flood active/parked queues; observe input p95/p99, oldest-job age and per-handler time |
| P2 | Make profiler/budget failure and process cleanup explicit | Missing measurements can look successful; interrupted runs need cleanup | Forced child failure, missing timing, SIGINT; nonzero result, retained logs, no owned processes left |
| P3 | Measure before replacing terminal clear-all caches with byte-aware eviction | Count caps do not express retained bytes and can cause miss bursts | Alternating large run sets; cache hit rate, allocation bytes, memory plateau |
| P3 | Consolidate rendering policy without deleting distinct view paths blindly | Shared atlas logic is duplicated; whole-file and windowed editors have different semantics | One invalidation owner, preserved fold/edit/selection behavior and focused parity tests |
| P3 | Measure long-chat traversal and missed-pass Markdown relayout | Cached/culled painting still traverses entries and can rebuild after absence | Long transcript with streaming tail; width/theme changes, stable selection and bounded visible work |

For cleanup work, start with shared cache lifetime rules and benchmark process ownership. Avoid broad renderer rewrites, guessed truncation limits, or removing "duplicate" editor paths without tracing callers and feature parity.

## Validation performed for this review

Commands run from `tinyvscode` through the machine-wide build wrapper:

```bash
slot() { OCTOCODE_LANE=render-audit node ../packages/octocode-native/scripts/build-slot.cjs -- "$@"; }
slot cargo test -p tiny-ui --lib
slot cargo test -p tiny-app --bin tinyeditor editor::view
slot cargo test -p tiny-app --bin tinyeditor terminal::view
slot cargo test -p tiny-core --lib plugin_host::worker
slot cargo test -p tiny-app --bin tinyeditor app::plugins
slot cargo test -p tiny-app --bin tinyeditor app::receive::tests
```

| Check | Result |
|---|---|
| UI controls, virtual list, theme, motion and chunked layouts | 41 passed |
| Editor view, checkpoint, window and geometry tests | 23 passed |
| Terminal view/input/cache tests | 9 passed |
| Plugin worker queue/coalescing/cancellation/fault tests | 7 passed |
| Application plugin lifecycle tests | 13 passed |
| Message-scheduler fairness test | 1 passed |

All 94 selected tests passed. An initial app test command used `--lib`; Cargo correctly rejected it because `tiny-app` is a binary target. The corrected binary-target command above passed. Some existing test fixtures still use OS temporary-directory defaults; include their migration in the `temp-data` cleanup work. No native GUI profile, release-size/RSS run, screen-reader session or Leptos benchmark was executed for this review. No rendering implementation was changed.

Documentation verification passed, including 71 local links and four script-command references across this page and the documentation index. The broader `dev skills:check` validated skill structure and passed 360 JavaScript tests, then failed because the workspace package `@octocodeai/octocode-agentic-simulator` is missing from the Yarn lockfile. That repository-wide check is not green; no dependency installation or lockfile change was made for this document.

## Reproduce the remaining native checks

Use an otherwise quiet machine and a visible desktop; run GUI scenarios sequentially. The scripted binary and shipping binary serve different measurements. From `tinyvscode`:

```bash
mkdir -p ../.octocode/tmp/rendering-review/profile ../.octocode/tmp/rendering-review/visual ../.octocode/tmp/rendering-review/budget
slot cargo build --release -p tiny-app --features scripted
PROFILE_TMP=../.octocode/tmp/rendering-review/profile sh scripts/frame-profile.sh target/release/tinyeditor
AUDIT_TMP=../.octocode/tmp/rendering-review/visual python3 scripts/ui-audit.py target/release/tinyeditor
slot cargo build --release -p tiny-app
BUDGET_TMP=../.octocode/tmp/rendering-review/budget BUDGET_INPUT=isolated sh scripts/budget.sh target/release/tinyeditor
```

The visual audit requires Pillow, NumPy and Tesseract. Until the harness changes above land, retain console output, inspect missing rows/errors, and verify process cleanup explicitly. Add the scale, wrapping, long-line, queue-flood and plugin-view scenarios before claiming coverage of those risks. A fair Leptos comparison additionally requires the same content, features, virtualization, viewport, hardware and measurement boundary on both implementations.

See [execution isolation](isolation.md) for the separate pure Wasm, plugin-capability and native script boundaries, and [hook setup](AGENT_HOOKS.md) for per-profile controls and installed-package assets.
