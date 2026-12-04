---
status: Draft
project: <name>
target: <absolute folder>
context: <workspace>/.octocode/octocode-generate/<slug>/context/
prd: <workspace>/.octocode/octocode-generate/<slug>/PRD.md
design: <workspace>/.octocode/octocode-generate/<slug>/design.md
---

# Generation plan: <name>

## PRD and implementation constraints
Link `PRD.md` for product scope, priorities and acceptance. Reuse its feature, task and check IDs; do not redefine them here.

| Topic | Answer | Source |
|---|---|---|
| PRD feature/check coverage | | PRD |
| Runs on / rendering | | user |
| Package manager and runtime | | detected / user / assumed |
| Deployment target / Out of scope / Preset | | user / assumed |

## Journey coverage
| User journey / Criticality | PRD F/T/V IDs | Design decision | Implementation boundaries / Order | Success and recovery checks | Evidence / Status |
|---|---|---|---|---|---|

## Context (`context/`)
| Item | What it decides (screens, fields, flows, style) |
|---|---|

## Decisions (costly-to-reverse choices: framework, runtime, package manager, lint lane, database, auth)
| Decision | Chosen | Runner-up and why it lost | Evidence | Revisit if |
|---|---|---|---|---|

## Starter selection and baseline
| Candidate / Pinned source | Must-have features: present / adapt / missing | Runtime, license, hooks and service requirements | Gate coverage / Gaps | Choice and adaptation cost |
|---|---|---|---|---|

After scaffolding, compare actual files and commands with this research. Preserve working conventions; apply templates only to missing capabilities.

## Evidence (looked up in this run per `references/research.md`: scaffold CLI, templates, CI action SHAs, `securityCheck`)
| Claim | Source (`owner/repo@commitSha:path:line`, URL or tool result) |
|---|---|

## Integrations & Scaffolder extras
| Service / Extra | SDK or flag | Env vars / Keep or opt out | Tested with / Note | Docs |
|---|---|---|---|---|

## Versions (`check-versions.mjs <every planned package>`: pins, conflicts, missing peers, deprecations) & Tests (one per core feature + main smoke flow)
| Package or Feature | Version or Test | Note |
|---|---|---|

For each added library, record the feature it enables, why framework/platform facilities are insufficient, runtime/peer compatibility, license and relevant bundle/accessibility tradeoffs. Avoid overlapping owners for routing, server data or state.

## Risks & Quality gates
Record passed, failed, not run or not applicable with evidence/reason; distinguish local checks from field or deployed results.

| Gate or Risk | Command or check | Applicability | Evidence / Status |
|---|---|---|---|
| Ecosystem gates | Exact format, lint, typecheck, test and build commands from the selected toolchain | Per ecosystem | |
| Gate coverage | Inspect scripts, ignores and project references; compare `verify-project.mjs --list` with actual command scope | Every project | |
| Bundle / Package | Inspect outputs, entry points, assets, dependencies and size regressions; exercise the built artifact or packed consumer | Per deliverable; see `references/build-quality.md` | |
| Visual UI | Rendered checks from `design.md`: hierarchy, responsive layouts, states, accessibility and reduced motion | Visual interfaces | |
| Production runtime / Consumer | Exact local preview/start or consumer command; direct entry, links/imports, main journey, assets and error behavior | Per deliverable; name dev-only fallbacks | |
| Web delivery and performance | Route discovery/indexing checks; initial/repeat-load and interaction measurements with stated device/network conditions | Per route and product; field results need field data | |
| Reactive state / Caching | Rapid responses, safe retries, mutation propagation, freshness, identity isolation and reconnect where relevant | When these behaviors exist | |

## Steps
1. [ ] Create in `<target>` with `<approved pinned starter + non-interactive flags>`; inspect actual files, install resolved versions and establish baseline gates. Fill only missing capabilities with `apply-template.mjs` (dry run before `--write`) or code.
2. [ ] For visual UI, implement tokens and inspect a representative screen; connect `<critical PRD F/T/V journey> → <routes/commands, service/data, states>` and recovery before expanding features.
3. [ ] Confirm gate scope, format, run `verify-project.mjs <target>`, inspect the bundle/package and replay applicable PRD checks against the delivered artifact. Hand over README/AGENTS run commands, journey coverage, evidence and anything not verified.

## Approval (building starts only after explicit user approval; set `status: Approved`, then `Built` after required checks pass)
Approved by user on `<date>`, changes: `<none or list>`.
