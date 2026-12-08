# Design research: VS Code and Zed, for tinyeditor

Compiled 2026-12-08 from web search and the primary pages linked below. I did not run either editor. Numbers come from the cited pages; items marked **Hypothesis** are my inference, not sourced.

## Positioning

tinyeditor is the lean, fast, efficient version of VS Code. It is not a Zed clone.

| | VS Code | Zed | tinyeditor (target) |
|---|---|---|---|
| Identity | Flexible workbench, familiar to most developers | GPU-rendered, keyboard-first, collaboration and agents in one space | VS Code's familiar workflow in one small, fast binary |
| Cost of familiarity | Spacing grew about 20px wide, 12-18px tall in the 2026 refresh | New layout model (docks) and new conventions to learn | Keep VS Code's mental model; spend no extra space |
| Reach | Huge theme and extension ecosystem | Own extension and theme system | Imports VS Code themes; WASM plugins; MCP/ACP agents |

**Rule of thumb:** copy VS Code's *mental model* (what users already know), copy Zed's *discipline* (checklists, tokens, performance bar), and do neither's *bloat*.

## What to take, what to leave

| Take | From | Why |
|---|---|---|
| Activity Bar / Sidebar / Panel / Status Bar layout | VS Code | Users already know it; zero learning cost |
| Status bar scoping: workspace left, file right, capped count | VS Code | Wider spacing hid items, so item count is a real constraint |
| Density as a token (compact default) | VS Code | VS Code had to add `window.density.layout=compact` after growing spacing |
| Fallback for unknown theme colors | VS Code | New color IDs fall back to existing ones, so imported themes keep working |
| PR checklist: keyboard, light/dark, narrow panes, instant feedback, edge cases, actionable errors | Zed | Concrete and testable |
| Frame budget 8ms (120fps) as a stated bar | Zed checklist | Matches the speed positioning |
| Icon grid: 16x16, 1.2px stroke, 12x12 content box | Zed | A ready, simple spec |
| APCA contrast check | Zed | Better than ratio-only checks |
| Live-preview theme picker | Zed | Cheap to build, high delight |
| Settings that are discoverable, not JSON-only | Zed | Their stated reason: JSON can't be discovered |

| Leave | From | Why |
|---|---|---|
| Free-form dock model | Zed | Adds layout state and a new mental model; VS Code users don't need it |
| 200+ token theme system | Zed | Heavy to maintain; start with a small token set |
| Real-time collaboration (DeltaDB) | Zed | Off-positioning, and announced rather than shipped |
| Large spacing increases | VS Code 2026 | Opposite of "lean" |
| All-caps header removal, pill-to-connected tab churn | VS Code 2026 | Not needed; pick one tab style and keep it |

**Hypothesis:** the "lean VS Code" slot is open because VS Code is growing heavier (spacing, flags) while Zed asks users to relearn. Verify with user interviews before building marketing on it.

## Recommendations

1. Make the Zed UI checklist the PR gate for UI changes.
2. Define a small token set for spacing, size and color, with compact as the default and comfortable as an option.
3. Keep VS Code's four-region layout; do not add docks.
4. Status bar: workspace items left, file items right, with a cap.
5. One icon grid (16px, 1.2px stroke); Lucide is a compatible source.
6. Ship command palette and live-preview theme picker before more panels.
7. State a measurable performance bar in docs (startup, input latency, memory) and test it. Zed's bar is 8ms frames; VS Code publishes only render timings.
8. Use APCA to check imported VS Code themes and flag low-contrast ones.

## Findings by area

### Layout
- VS Code: 4 containers, Activity Bar, Primary Sidebar, Panel, Status Bar. A Secondary Sidebar sits opposite the primary one; the Activity Bar can move or go compact (`workbench.activityBar.compact`). Guidelines: every View needs an icon in case it moves; don't put always-visible Views in the Panel. ([overview](https://code.visualstudio.com/api/ux-guidelines/overview), [custom layout](https://code.visualstudio.com/docs/configure/custom-layout.md))
- Zed: up to 3 docks (left, right, bottom) holding Panels. Project Panel, Terminal and Agent Panel are dockable and sizable; tab bar, status bar, minimap and gutter toggle individually. ([glossary](https://zed.dev/docs/development/glossary), [appearance](https://zed.dev/docs/appearance))

### Density and typography
- VS Code 2026: added spacing costs about 20px horizontal and 12-18px vertical at 1080p; `window.density.layout=compact` restores it. All-caps view headers removed; `workbench.experimental.modernUIUppercaseViewHeaders` restores them. ([blog](https://code.visualstudio.com/blogs/2026/10/15/modern-ui))
- Zed: line height comfortable 1.618 (default), standard 1.3, or custom; separate buffer, UI and terminal fonts. ([appearance](https://zed.dev/docs/appearance))

### Tabs and status bar
- VS Code replaced pill tabs with connected tabs (selected tab joins the editor surface); `workbench.experimental.modernUIEditorTabStyle` restores the pill. Wider status bar spacing hid items, so spacing was revisited. ([blog](https://code.visualstudio.com/blogs/2026/10/15/modern-ui), [status bar](https://code.visualstudio.com/api/ux-guidelines/status-bar))

### Color and themes
- VS Code Dark/Light 2026: narrower surface palette; unified hover, focus, selection, validation and agent states; new color IDs fall back to existing ones. ([blog](https://code.visualstudio.com/blogs/2026/10/15/modern-ui))
- Zed: 200+ tokens (16 UI categories, 10 syntax categories, player colors). Theme Builder has live preview, a right-click inspector showing which token controls an element, and linked colors that are suggestions. ([Theme Builder](https://zed.dev/blog/theme-builder), [themes.md](https://github.com/zed-industries/zed/blob/main/docs/src/themes.md), [theme.rs](https://github.com/zed-industries/zed/blob/main/crates/theme/src/theme.rs))
- Zed default settings include an APCA minimum-contrast setting for text over editor highlights, default 45. ([default.json](https://github.com/zed-industries/zed/blob/main/assets/settings/default.json))

### Icons
- VS Code: Codicons icon font; each UI slot maps to an icon ID. ([codicons](https://github.com/microsoft/vscode-codicons), [v0.0.42](https://github.com/microsoft/vscode-codicons/releases/tag/v0.0.42), [icons in labels](https://github.com/Microsoft/vscode-docs/blob/main/api/references/icons-in-labels.md))
- Zed: 16x16 viewbox, 1.2px stroke for outlined icons, content inside an internal 12x12 box, no clipping masks, snake_case SVG names, mostly from Lucide. ([icons README](https://raw.githubusercontent.com/zed-industries/zed/main/crates/icons/README.md))

### Keyboard, focus modes, settings
- VS Code: palette on Shift+Cmd+P; Zen Mode hides Activity Bar, status bar and line numbers (exit: double Esc); Do Not Disturb hides error notifications too. The user-interface page was truncated when fetched, so these are summaries. ([user interface](https://code.visualstudio.com/docs/getstarted/userinterface))
- Zed: theme picker on Cmd-K Cmd-T with live preview; settings are a window, not a tab, because user and project scopes differ; stated reason for a UI: "impossible to make new settings discoverable with a simple JSON file." ([settings UI](https://zed.dev/blog/settings-ui))

### Agents
- Zed 1.0: humans and agents in one space, parallel agents, external agents through ACP. DeltaDB and Zed for Business are announced, not shipped. ([Zed 1.0](https://zed.dev/blog/zed-1-0))
- tinyeditor already bridges MCP and ACP, so compete on staying lean while supporting them.

## Zed UI/UX checklist (adopt as PR gate)
Source: [ui-checklist.md](https://raw.githubusercontent.com/zed-industries/zed/main/docs/src/development/ui-checklist.md)

- Keyboard: usable without a mouse; shortcuts discoverable in tooltips, menus and docs.
- Themes: looks right in light and dark; hover and focus states clear and consistent.
- Size: works in narrow and short panes (13" laptops) and on high-DPI displays; dialogs stay in viewport.
- Platform: works on Windows, Linux and macOS; respects system fonts, scaling and input methods.
- Performance: instant feedback; frames no more than 8ms (120fps); handles large files and projects.
- Consistency: spacing, typography, icons, labels and tone match.
- Edge cases: happy and unhappy paths, offline and online, signed in and out, missing or corrupt or delayed data; actionable error messages.
- Learning: a first-time user can manage without docs; undo/redo; beginner-to-expert path.

## Gaps and caveats
- No usability or onboarding data from either company. VS Code's only numbers are render performance: style recalculation -8.2%, wall-clock -3.3%, layout +6.6%.
- Zed's blog and docs give no numeric latency target; 8ms/120fps appears only in the checklist.
- Zed's `assets/themes/one/one.json` token tree was not retrieved.
- VS Code UX guidelines are about five years old; some Zed posts are 1-3 years old.
- Zed [discussion #66658](https://github.com/zed-industries/zed/discussions/66658) is a community proposal, not official guidance.
- No evidence collected yet on Zed's weaknesses or on what VS Code users complain about most; the positioning table's "cost of familiarity" row rests on the sources above only.

## Next steps
- Audit tinyeditor's UI against the checklist above (read-only).
- Define the token set and density default.
- Measure tinyeditor's startup, latency and memory against VS Code and Zed on one machine, so the "lean and fast" claim has numbers.
- Research VS Code user pain points (GitHub issues, forums) to find what "lean" must fix.

## All sources

VS Code
- [UX Guidelines overview](https://code.visualstudio.com/api/ux-guidelines/overview)
- [Activity Bar](https://code.visualstudio.com/api/ux-guidelines/activity-bar)
- [Panel](https://code.visualstudio.com/api/ux-guidelines/panel)
- [Status Bar](https://code.visualstudio.com/api/ux-guidelines/status-bar)
- [Views](https://code.visualstudio.com/api/ux-guidelines/views)
- [User interface](https://code.visualstudio.com/docs/getstarted/userinterface)
- [Custom layout](https://code.visualstudio.com/docs/configure/custom-layout.md)
- [Modernizing the VS Code UI](https://code.visualstudio.com/blogs/2026/10/15/modern-ui)
- [Codicons](https://github.com/microsoft/vscode-codicons), [gallery](https://microsoft.github.io/vscode-codicons/dist/codicon.html), [v0.0.42](https://github.com/microsoft/vscode-codicons/releases/tag/v0.0.42)
- [Icons in labels](https://github.com/Microsoft/vscode-docs/blob/main/api/references/icons-in-labels.md)

Zed
- [Zed 1.0](https://zed.dev/blog/zed-1-0)
- [Settings UI](https://zed.dev/blog/settings-ui)
- [Theme Builder](https://zed.dev/blog/theme-builder)
- [Appearance](https://zed.dev/docs/appearance)
- [Glossary](https://zed.dev/docs/development/glossary)
- [Developing Zed](https://zed.dev/docs/development)
- [Rendering UI at 120 FPS](https://zed.dev/blog/videogame)
- [From Atom to Zed](https://zed.dev/blog/we-have-to-start-over)
- [UI checklist](https://raw.githubusercontent.com/zed-industries/zed/main/docs/src/development/ui-checklist.md)
- [Icons README](https://raw.githubusercontent.com/zed-industries/zed/main/crates/icons/README.md)
- [theme.rs](https://github.com/zed-industries/zed/blob/main/crates/theme/src/theme.rs)
- [themes.md](https://github.com/zed-industries/zed/blob/main/docs/src/themes.md)
- [default.json](https://github.com/zed-industries/zed/blob/main/assets/settings/default.json)
- [Discussion #66658](https://github.com/zed-industries/zed/discussions/66658)
- [awesome-gpui](https://github.com/zed-industries/awesome-gpui)
