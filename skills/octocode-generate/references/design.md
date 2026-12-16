Load after PRD validation establishes what is being built, for whom and on which platform, for graphical web/native interfaces. Return during implementation and before hand-over. A CLI/TUI uses [terminal design and checks](terminal-quality.md); an API/library keeps its interface design in the PRD.

# Design from the product

## Understand before choosing a look

Derive the design from PRD features and checks: audience, task, content/data, input methods, frequency, brand and success. Keep it in Proposed design or split out `design.md` by [document depth](requirements.md#choose-document-depth). Classify each surface by its job: deciding, doing or reading; one product may need different layouts for each.

Trace the PRD's critical journeys. For web delivery, navigation, forms, discovery and rendering performance, apply [web quality](web-quality.md); for reactive behavior and freshness, apply [state and caching](state-and-caching.md). Visual choices must support those decisions.

Read the supplied mocks, brand assets and any existing design system first. Record what they fix and what remains open. Ask only for missing information that changes the direction; otherwise choose a reasonable default and label it `assumed`. A UI kit supplies implementation primitives; its default theme is not a product design brief.

## Research patterns that fit

1. Select sources from [design resources](design-resources.md) by the brief's unresolved decisions. Search beyond the catalog when the domain or platform needs it: combine the product task with the pattern, such as “booking reschedule flow” or “inventory table bulk actions”. Prefer actual product screens and official pattern guidance over popularity or a marketing screenshot.
2. Inspect the relevant DESIGN.md, component guidance, skill reference or rendered example, not just its README or search snippet. For visual claims, open the preview, screenshot or live surface with available image/browser tools; identify text-only evidence when rendering is unavailable. Use [research](research.md) for GitHub reads and citations.
3. Save findings in `context/design-research.md`: source URL or commit/path, date checked, surface observed, pattern, why it fits, what to adapt and what to avoid. Separate visual inspiration from interaction rules. A signed-out marketing page does not establish the design of a signed-in workspace.
4. Where the direction is open, compare the plausible choice with a meaningfully different alternative. Decide from task clarity, content density, brand, accessibility, device constraints and implementation cost. Preserve explicit user choices; explain the choice and rejected alternative briefly. Stop when the unresolved decisions have evidence and the result can be implemented.

Unavailable or gated source: record what could not be inspected, use an accessible official or local reference, and mark unsupported choices as assumptions. Do not claim visual fidelity from text alone. External skills and examples are research material; reading them does not authorize installers, downloads, telemetry or changes to host instructions.

## Make the direction buildable

Specify the relevant rows below in the PRD. Use the [design template](../assets/design.md) when detail warrants a separate document; do not fill irrelevant sections:

| Area | Specify |
|---|---|
| Direction | A concise visual concept grounded in the subject and audience, the relevant reference, and what makes this product recognizable. Keep brand constraints and explicit user preferences. |
| Composition | A wireframe or layout description for the primary screen: content order, focal point, main action, navigation, density, alignment, width and responsive changes. Use realistic copy and data, including long content. |
| Tokens | Semantic color roles and values; type families, fallbacks, sizes, weights and line heights; spacing scale, containers, radii, borders and elevation. Define supported themes. Tie tokens to components and keep their implementation in one place. |
| Interactions | Components and their loading, empty, error, success, selected, disabled, hover and focus states where applicable; validation, recovery, permissions and keyboard/touch behavior. Name actions in the user's vocabulary. |
| Assets and motion | Only when they serve the product: subject, style, placement, dimensions/crop, source/license and fallback. For motion, name its purpose, trigger, duration/easing, interruption and reduced-motion/static behavior. Keep meaningful text and controls accessible outside decorative art. |

Use one coherent visual system. Combine compatible patterns deliberately; do not assemble unrelated brand palettes and component treatments. A repeated card grid, gradient or unusual font needs a reason in this brief, just as a restrained system font does. Check typography and layout before adding decoration.

Include the direction, representative layout and visual acceptance checks in the existing design/plan review. This adds no separate approval round. After approval, implement the tokens and a representative screen with real content, inspect it, and correct the composition before extending the same components to other screens.

## Review the rendered UI

Use the host's browser, simulator or preview tools; the Octocode browser skill when installed covers live Chrome. Inspect the actual render against the approved design, and save evidence in `context/` with screen, viewport/device, state and finding. Fix observed problems and recheck affected screens.

| Check | Evidence to collect |
|---|---|
| Hierarchy and consistency | Primary task/action is clear; content, type, spacing, imagery and component states follow the chosen direction. Check the whole page as well as detailed controls. |
| Responsive behavior | Narrow and wide layouts appropriate to the target; navigation, long content, text enlargement, tables and media remain usable without unintended clipping or overflow. |
| Accessibility and recovery | Exercise the main flow, keyboard/focus order, names/labels, contrast, validation and empty/error recovery; inspect semantics with available accessibility tools. Use the applicable platform guidance and W3C references, not a screenshot alone. |
| Motion and assets | Verify reduced motion, readable static fallback, unobstructed controls, correct asset loading and stable layout; check interaction performance when animation or large data makes it a risk. |

Record each check as passed, failed or not run with evidence. Missing browser/simulator access leaves visual verification unverified; report the missing check and how to run it. A successful HTTP request, build or automated accessibility scan alone does not prove visual quality or complete accessibility.
