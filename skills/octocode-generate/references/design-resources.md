Load during the design step for a visual interface. This is a starting map, not a mandatory reading list. Select sources for unresolved product decisions, then return to the [design workflow](design.md).

# Design resources and skills

Sources checked on 2026-12-04. Re-read the relevant source in the current run; repository paths and skills evolve. Record the exact file/URL and what it decided in `context/design-research.md`. User requirements and an existing brand lead; official platform and accessibility guidance constrain adaptations; community references supply ideas.

## Visual direction and craft

| Resource | When it helps | What to inspect and retain |
|---|---|---|
| [Awesome DESIGN.md](https://github.com/bgauryy/awesome-design-md) | A visual language is missing, or the user names a reference brand. | Find a relevant collection entry; read its actual DESIGN.md and inspect its preview when available. Extract semantic tokens, typography, component states and responsive rules. These are community analyses, not the brands' official specifications; verify which surface they describe. Some entries link to external or gated sites. |
| [Anthropic frontend-design](https://github.com/anthropics/skills/blob/main/skills/frontend-design/SKILL.md) | Choosing a direction for a new UI. | Ground type, layout, copy and the distinctive element in the subject and audience; review the plan against the brief, then critique the render. Use judgment rather than treating taste preferences as universal bans. |
| [Impeccable](https://github.com/pbakaus/impeccable) | A design needs sharper hierarchy, clearer copy, responsive adaptation or a critique. | Locate the current skill and its relevant design/critique reference (authored entry at review: `skill/SKILL.src.md`). Read only the branch needed; its runtime and commands are not prerequisites for this skill. |
| [Anidoodle](https://github.com/alexgreensh/anidoodle) | Illustration or animation would explain the product or support its identity. | Read its [skill](https://github.com/alexgreensh/anidoodle/blob/main/skills/anidoodle/SKILL.md) and [site-art workflow](https://github.com/alexgreensh/anidoodle/blob/main/skills/anidoodle/references/workflows/site-art.md), then inspect a relevant style example. Design around the actual slot, adjacent copy and page colors; choose a consistent medium and a useful static frame. It is an optional art workflow, not the UI component system. |

## Interaction and platform patterns

| Resource | When it helps | What to inspect and retain |
|---|---|---|
| [Vercel Web Interface Guidelines](https://github.com/vercel-labs/web-interface-guidelines) and [review skill](https://github.com/vercel-labs/agent-skills/tree/main/skills/web-design-guidelines) | Reviewing a web interface's interactions and finish. | Applicable focus, forms, loading, layout, motion and performance guidance. Check source code and rendered behavior; the review skill's current instructions determine which guidelines snapshot it uses. |
| [GOV.UK patterns](https://design-system.service.gov.uk/patterns/) | Forms, onboarding, multi-step tasks, validation and confirmation. | The pattern for the user's task, its rationale and recovery behavior. Adapt the interaction to the product's own visual language. |
| [Carbon data table](https://www.carbondesignsystem.com/building-blocks/core/components/data-table/specifications) | Data-dense workspaces and tabular comparisons. | Content density, row/column hierarchy, state tokens and available table interactions. Carry over only what the workflow needs. |
| [Apple Human Interface Guidelines](https://developer.apple.com/design/human-interface-guidelines/) | Apple mobile or desktop interfaces. | The target platform's navigation, layout, input and accessibility guidance. Use the page's Markdown link if the documentation requires JavaScript. |
| [W3C ARIA patterns](https://www.w3.org/WAI/ARIA/apg/patterns/) and [WCAG quick reference](https://www.w3.org/WAI/WCAG22/quickref/) | Web semantics, keyboard behavior and accessibility checks. | Read the relevant widget pattern and applicable criteria. Prefer native controls; verify focus, names, contrast, reflow and alternatives to motion or gestures. Visual taste guidance does not replace accessibility criteria. |

For other platforms or domains, find their current official design guidance and the closest real task flow. Match platform, audience and content before borrowing a pattern; a landing-page reference alone cannot settle a mobile interaction or a dense workbench.

## Using another skill or asset

If a relevant design skill is installed, load its entry and only the needed references; keep the product brief and chosen tokens consistent. If it is absent, use the source as reading material and continue with this workflow. Do not require a skill installation to complete design research. Any proposed installation or added runtime belongs in the plan and existing approval boundary.

Adapt principles in your own words. Check the actual asset/code/font license before reuse and preserve required attribution; a repository's license does not grant rights to every pictured brand asset. Cite inspiration separately from reused material. Do not download an art engine, sound pack or font merely because a reference mentions it.
