# UX component audit

Review date: 2026-12-10. The audit covers shared widgets, agent/CLI chat, keyboard input, loading states, typography, alignment and rendering. Native screenshots complement event-driven tests; neither replaces usability sessions with people or screen-reader testing.

## Design decisions from research

| Decision | Evidence | Application here |
|---|---|---|
| Keep motion purposeful and optional. | [Apple Motion](https://developer.apple.com/design/human-interface-guidelines/motion) recommends optional motion; [NN/g](https://www.nngroup.com/articles/animation-usability/) describes distracting peripheral animation. | Use the existing motion layer. Preserve static activity cues under reduced motion; avoid adding ornamental animation to content people are reading. |
| Describe actual work, without invented percentages. | [Apple Progress indicators](https://developer.apple.com/design/human-interface-guidelines/progress-indicators) distinguishes known progress from indeterminate work and recommends stable placement and cancellation. | Keep the composer and status location stable. Use a moving or static isolated band for unknown progress, a measured fill only for known progress, and expose meaning to accessibility APIs. |
| Preserve reading position during streaming. | [NN/g chatbot research](https://www.nngroup.com/articles/ai-chatbots-design-guidelines/) documents forced autoscroll preventing people from reading. | The Tiny Agent transcript pauses following when the reader scrolls back or expands a disclosure, and offers Follow latest. CLI chat now reuses that scroll container and explicit return-to-latest control. |
| Make focus and event ownership predictable. | [W3C focus guidance](https://www.w3.org/WAI/WCAG22/Understanding/focus-visible.html) requires visible keyboard focus. [Target-size guidance](https://www.w3.org/WAI/WCAG22/Understanding/target-size-minimum.html) allows sufficient spacing as well as larger targets. | Check real Tab/Enter/Escape and pointer events. Keep input-method composition ahead of send/stop commands. Dense desktop controls need spacing checks, not an unsupported claim of universal touch accessibility. |
| Preserve hierarchy instead of adding unrelated fonts. | [Apple Typography](https://developer.apple.com/design/human-interface-guidelines/typography) recommends readable sizes and few typefaces; [Layout](https://developer.apple.com/design/human-interface-guidelines/layout) connects alignment and indentation with hierarchy. | Retain Inter for interface text and Hack for code, with OS fallback. Center empty-state compositions; align prose, code and lists for reading. Test descenders and constrained layouts. |

WCAG sources guide the interaction review; this native app audit is not WCAG certification. The NN/g chatbot study concerns site assistants, so its reading-position finding is applied here as a testable design principle, not proof of developer satisfaction.

## Verified fixes

| Trigger | Before | After | Proving check |
|---|---|---|---|
| Indeterminate progress with reduced motion | The activity band disappeared, leaving only its faint track. | A stationary isolated band remains. The control exposes its progress role and label; known values carry their numeric percentage. Non-finite values use indeterminate display. | Shared-loader test compares static geometry at different frame times and inspects the accessibility tree. |
| Escape during CLI IME composition | Escape stopped the agent while the input method was active. | Composition retains Enter and Escape, including the commit frame. | Injected preedit, key and commit events; unconsumed events remain available to the text widget. |
| Cmd/Ctrl+Enter in CLI chat | Only plain Enter sent, unlike Tiny Agent chat. | Both send chords work; Shift+Enter remains a newline and unfocused keys remain untouched. | Exact modifier/focus behavioral tests. |
| Reading older CLI output | No explicit return-to-latest control. | The shared transcript container preserves position as output grows and offers Follow latest. | Wheel input, appended output and a pointer click verify preservation and reattachment. |
| Bottom status text | The Agent descender reached 798.5 in an 800-point window. | The status row grows from 22 to 24 points, preserving a shared baseline and adding bottom clearance. | Full-window glyph bounds plus per-control checks at 1×, 1.5× and 2× display scale. |

Sources: [loader](../crates/tiny-ui/src/design/loader/wave.rs), [CLI input](../crates/tiny-app/src/agent/cli_chat/composer.rs), [status layout](../crates/tiny-app/src/shell/panels/mod.rs).

## Validation and boundaries

See the [interaction and accessibility follow-up](UX_FOLLOWUP_VALIDATION.md) for the later detector fixes, native accessibility checks and release measurements.

The native baseline sweep uses a frozen scripted binary and all 106 registered scenes in Light and Dark. It covers editor/search/diff, menus, settings, notifications, terminal/debugger, the design gallery, compact layouts and chat states including connecting, thinking, tool execution, streaming, approval, stopping, errors, queues, sessions and images. It does not exercise every combination of content, scale, platform or external provider.

Evidence is retained under `.octocode/tmp/ux-components/` in the parent checkout: failing-before logs, passing regressions, strict lint output, native images, OCR boxes, per-scene checks and the binary hash. The app suite passes 545 tests (one manual profiling test ignored), and the shared-widget suite passes 45. Strict Clippy passes for both crates and all targets. Documentation checks pass. The repository-wide structure check passes. The baseline completed all 212 captures with an unchanged binary hash: 26 passed every automated check, while 186 flagged bottom-edge clearance. Additional flags overlapped those scenes: six border candidates, three OCR overlap candidates, one missed sign-in sentence and one reduced-motion frame-count warning. Visual inspection found the sign-in text present and the flagged text separated; border candidates correspond to menu and card boundaries. The final targeted run completed 20 captures (10 scenes in both themes), with an unchanged rebuilt binary hash: 14 passed every automated check. All 20 passed content and edge-clearance checks; all declared motion checks passed. Six warnings remain: two Light menu-border candidates, two gallery-label OCR overlaps, and two Dark terminal-prompt OCR overlaps. Manual inspection found separated text and expected menu boundaries; the raw warnings remain in the evidence. Reduced-motion, approval and stopped scenes rendered no changing pixels at about two frames per second; active scenes rendered at 27–29 frames per second. Empty-state center offsets stayed at 0.0–1.3 points.

| Native evidence | Result | Location under the evidence directory |
|---|---|---|
| Full baseline | 212/212 captures; 26 strict passes, 186 edge flags | `native/tinyeditor-audit.8p1vswio/audit/` |
| Rebuilt follow-up | 20/20 captures; 14 strict passes, six reviewed detector warnings | `followup/tinyeditor-audit.r0ddychk/audit/` |
| CLI entry | Cmd+L opens the CLI panel in both themes; composer remains visible | Follow-up `cli-open-light.png` and `cli-open-dark.png` |

The screenshot checker flags candidates, not diagnoses. Font antialiasing makes OCR contrast estimates unsuitable as a compliance measurement; actual theme-color tests check the intended contrast floors. Menu shadows can look like doubled borders to a pixel detector. Motion frame counts can include terminal, focus or notification updates; unchanged pixels must be distinguished from a loader that actually moves.

No release performance claim is made from this run: the host load exceeded the frame profiler's limit of 2. The native audit records debug-build timings, which include concurrent work. Live commercial providers, assistive-technology operation and Windows/Linux visual rendering remain unverified by this audit.
