# Shared native design system

Use `tiny-ui::design` for native components; keep application state and actions in `tiny-app`. The gallery renders the same controls as the app and is excluded from production builds.

| Concern | Shared owner | Composition rule |
|---|---|---|
| Spacing and type | `design/mod.rs` | Use `UNIT` (4 points), `PAD` (8 points), row, tab and type tokens. Footer controls have a full row target plus outer padding. |
| Container surfaces | `design/surface.rs`, `design/paint.rs` | Use cards, wells, overlay frames and padded content. Preserve edge-to-edge list hit targets; inset their text and icons. Avoid stacking frames that duplicate borders. |
| Headers and actions | `design/panel.rs`, `design/toolbar.rs` | Reserve action space before truncating titles. Use shared icon buttons, focus rings and accessible labels. |
| Scrolling and list keys | `tiny-ui/src/scroll.rs`, `tiny-ui/src/list/navigation.rs` | Share wheel ownership, visible overflow thumbs, reserved gutters and bounded arrow navigation. Query fields keep caret Home/End; focused lists can own them. |
| Status and motion | `design/status.rs`, `design/loader.rs`, `design/motion.rs` | Animate active work only; respect reduced motion. Disclosures expose expansion rather than checkbox selection. |
| Deleted text | `design/strike.rs` | Paint one horizontal line through the cached visible glyph bounds of the filename range. Do not strike folder details or leading icons. |
| Notifications | `tiny-app/src/shell/notify_view` | Anchor to the current viewport bottom-right, above `STATUS_HEIGHT`; cap width to the viewport. Keep suppression for modal/overlay interactions. |
| Colors and fonts | `tiny-ui/src/theme`, `tiny-ui/src/fonts` | Resolve theme colors and shared typography. Avoid per-view palette or font copies. |

Layout responds to the available rectangle each frame. Reuse cached galleys and glyph meshes for decoration; do not measure text again to add a strike or start timers for static controls. Background workers own blocking I/O.

For a new component, add a gallery specimen and test its behavior at narrow and wide sizes, keyboard focus, activation, accessible name/state and reduced motion where relevant. Native screenshots complement geometry tests; OCR warnings require visual review and must not be silently discarded. [Actual validation](UX_FOLLOWUP_VALIDATION.md) records coverage and remaining limits, rather than claiming every view is certified.

## Scrolling behavior

Overflowing views keep a subtle visible thumb in a reserved gutter; holding the pointer over it widens and strengthens it without covering text. Wheel smoothing and touch inertia remain owned by egui, with no rubber-band overshoot. Custom terminal history uses that same scrollbar through a virtual content extent, so track clicks and dragging work without allocating widgets for historical rows. Alternate-screen terminal programs retain their own input behavior.

Up/Down stop at the first and last result across the file tree, side lists, command/recent/path pickers, agent suggestions and LSP completions. Repeated presses are applied in event order. A parked pointer cannot steal arrows from the last-clicked sidebar list. Keyboard reveal moves only as far as needed, preserves nearby rows, and honors reduced motion. Text selection, IME and modified arrow keys remain with their existing owners.
