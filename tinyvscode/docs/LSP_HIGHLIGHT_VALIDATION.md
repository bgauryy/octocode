# LSP and highlighting validation

Validated on macOS on 2026-12-10. Language servers add asynchronous intelligence; typing, undo, scrolling and immediate local coloring remain independent of server availability.

## Implemented behavior

| Area | Behavior | Limits |
|---|---|---|
| Notifications | Server warnings/errors enter the notification center; logs enter history without a toast. | The event inbox coalesces wakes and bounds queued events and bytes. Oversized/flooded events report loss; dropped requests receive refusal. |
| Interactive actions | Offered action buttons return the original action object exactly once. Dismissal, shutdown and obsolete server generations refuse pending requests. | The UI never waits on the reader thread. Pending interactions use the notification history capacity. |
| Progress | Begin/report/end replace one entry keyed by server generation and token. Cancel sends the original token. | Cancellation requests server cooperation; it does not force-kill a server. |
| Workspace edits | An explicit click applies trusted, confined text edits through checked writes and existing undo. Changed buffers and mismatched document versions are rejected. | Resource creation, rename and deletion are refused. Multiple files are not an atomic transaction; partial failures are returned. |
| Navigation | An explicit click opens a trusted workspace document and reveals its requested line. Success follows the asynchronous read result. | External URIs are refused. Column/range selection is not yet applied. |
| Semantic colors | Negotiates UTF-16 relative tokens and the server legend. Prefers viewport range requests, otherwise requests full tokens. Valid spans overlay local colors. | Delta responses and token modifiers are not advertised. Unsupported types retain local colors. |
| Stale results | Text revisions, request sequences, viewport buckets and server generations invalidate obsolete results. Refresh requests schedule new tokens. | Server failure or malformed tokens leave the local scanner active. |
| Rendering | Overlay preserves source text, folded geometry and existing backgrounds. Full token lists use a binary search to find visible lines; token kinds share legend strings. | The fallback scanner remains lexical, not a complete Rust parser; nested comments/raw-string delimiters remain follow-up work. |

The inbox permits 256 queued events and 64 MiB aggregate serialized parameters; a single UI event is limited to 256 KiB. These UI limits are separate from the transport frame limit. Interactive overflow is refused rather than silently left waiting.

## Executed checks

The final app run passed 540 tests, including the missing-file navigation regression; one opt-in test was excluded. Core and LSP passed 126 and 113 unit tests respectively; the feature catalog, debugger behavior and stdio-event integrations added five passing cases. Two opt-in LSP unit tests were excluded. Test evidence lives in the parent checkout under `.octocode/tmp/wasm-efficiency/flows-*.log`; native screenshots, wire transcripts and binary hashes live under `.octocode/tmp/lsp-flows/native/`.

- Strict Clippy passed for `tiny-lsp`, `tiny-core` and `tiny-app`, all targets, with warnings denied. Structure and changed-document link checks passed.
- All nine opt-in real-server cases executed and passed, with no ignored cases. Coverage includes rust-analyzer semantic tokens and navigation, gopls, sourcekit-lsp, clangd, pylsp, Ruff, TypeScript/JavaScript/TSX, JSON, CSS, HTML, YAML and shell.
- Behavioral tests cover Unicode-safe spans, malformed-token fallback, stale answers, actual egui pointer clicks on server actions, wheel scrolling a 4,000-line editor, pending-request cleanup, progress cancellation and bounded event floods.
- A real stdio fixture drives the native renderer through Cancel, an action button, Open file, Apply edits and wheel scrolling. Wire transcripts verify the selected action, cancellation token, edit response and shifted semantic viewport range; saved bytes verify the edit.
- Native Dark and Light runs both completed every action and saved the requested edit. On the 4,000-line fixture, whole-frame scroll p95 was 4.09 ms (Dark) and 4.31 ms (Light). These timings describe a debug build on this machine, not a release performance guarantee. Correctness tests assert text, cache reuse and state transitions instead of fixed millisecond thresholds.

These checks do not prove universal server compatibility or zero memory leaks. The prior macOS allocation audit retained the same AppIntents allocation in baseline and stress runs; no zero-leak claim is made here.

## Design and follow-up

Keep the [local scanner](../crates/tiny-core/src/grammar/tokenize.rs) available before server startup and after failure. The [semantic overlay](../crates/tiny-app/src/lsp/semantic.rs) only changes validated color spans. The [event router](../crates/tiny-app/src/app/server_events.rs) reuses the existing notification and edit mechanisms.

Full/range requests deliberately avoid a delta cache. Add deltas only with measured benefit and recovery tests for missing result IDs and out-of-order edits. Completing navigation selection and Rust lexical edge cases remains separate work. Moving native tokenization or transport into Wasm has no demonstrated benefit; see the [Wasm review](WASM_EFFICIENCY.md) for measured plugin costs and read bounds.
