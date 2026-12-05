---
status: Draft
project: <name>
context: <workspace>/.octocode/octocode-generate/<slug>/context/
prd: <workspace>/.octocode/octocode-generate/<slug>/PRD.md
---

# Design: <name>

Use this separate document only when design detail needs it; otherwise keep the applicable decisions in PRD Proposed design. Link feature/acceptance IDs instead of redefining requirements. Cite inspected sources; mark unsupported choices `assumed`. Remove irrelevant sections and link this file from the PRD.

## Product
Audience, primary task, content/data, platform and input methods, frequency of use, brand constraints, and what a successful first version does (one paragraph).

## Design evidence and direction (visual UI)
Record fixed decisions from mocks or the existing brand first. Link `context/design-research.md`; distinguish inspected visuals from text-only references.

| Source / Surface inspected | Pattern and why it fits | Adapt / Avoid | Evidence (URL or commit/path, date) |
|---|---|---|---|

Chosen direction and its product-specific reason; when the direction was open, name the alternative and why it lost. State what the design should make easy and what makes it recognizable.

## Core flows
| Journey / Criticality | PRD feature / Check | Entry / Preconditions | Action → Data change → Visible outcome | Failure / Recovery / Resume | Source |
|---|---|---|---|---|---|

## Screens and navigation (tabs, stack, sidebar or routes, and which screens need sign-in)
| Screen / Route / Command | Purpose / Linked journey | Entry links / Access / History behavior | Main components / Data | Source |
|---|---|---|---|---|

## Web delivery (when applicable)
Classify routes by public discovery and access. Specify rendering, metadata/canonical/linking and indexing policy where needed. Trace the critical rendering path and define device/network conditions and performance targets; distinguish local measurements from field evidence.

## State and data freshness (when applicable)
| Value / Resource | Owner / Key / User scope | Freshness / Cache layer | Mutation / Invalidation / Retry | Visible pending / Conflict / Offline behavior |
|---|---|---|---|---|

## Composition and responsive behavior (visual UI)
Include a wireframe or concrete layout description for the primary screen with realistic content: hierarchy, focal point, primary action, navigation, alignment, density and reading order. Specify what collapses, wraps or changes at the target widths; address long content and text enlargement.

## Design tokens (visual UI)
Use explicit values and roles, extending the approved brand where present. Name where the implementation will own the tokens and which themes are supported.

| Token / Rule | Value and role | Components / States | Source or rationale |
|---|---|---|---|
| Colors: canvas, surface, text, muted, action, border, focus, semantic status | | | |
| Typography: families/fallbacks, sizes, weights, line heights, reading width | | | |
| Layout: spacing scale, containers, grid, responsive changes | | | |
| Surfaces: radii, borders, elevation; UI primitives and icon family | | | |

## Components, states and recovery (visual UI)
Cover applicable loading, empty, error, success, selected, disabled, hover and focus states, including validation and permission failures.

| Component / Flow | State and visible content | Action / Recovery | Keyboard / Touch / Semantics |
|---|---|---|---|

## Art and motion (when useful)
For each asset: purpose, subject/style, placement/size/crop, source/license and fallback. For each animation: purpose, trigger, duration/easing, interruption and reduced-motion/static behavior. Record `none` when the product does not benefit from these.

## Data model
| Entity | Fields (type) | Relations | Stored in |
|---|---|---|---|

## Architecture & API surface (clients, server/API, data store, integrations, and where auth is checked)
| Route, action or function | Input | Output | Auth |
|---|---|---|---|

## States, accessibility and locales
First run, offline and permission handling across interfaces; accessibility requirements and applicable guidance, locales/formats and directionality. For visual UI, connect these requirements to the component states above.

## Visual acceptance (visual UI)
Plan checks before building; fill results from the actual render. Missing preview/browser/simulator access remains `not run`, even when the build passes.

| Screen / Flow / State | Viewport or device | Expected visual / Interaction behavior | Evidence and result (passed / failed / not run) |
|---|---|---|---|

## Open questions
Link the owning PRD question. Name its impact, owner and resolving action; distinguish blockers from assumptions with a safe default. Do not implement a dependent decision while its blocker is unresolved.
