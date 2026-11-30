---
status: Draft
project: <name>
target: <absolute folder>
context: <workspace>/.octocode/octocode-generate/<slug>/context/
design: <workspace>/.octocode/octocode-generate/<slug>/design.md
---

# Generation plan: <name>

## Requirements
| Topic | Answer | Source |
|---|---|---|
| Purpose and core features | | user |
| Runs on / rendering | | user |
| Package manager and runtime | | detected / user / assumed |
| Deployment target / Out of scope / Preset | | user / assumed |

## Context (`context/`)
| Item | What it decides (screens, fields, flows, style) |
|---|---|

## Decisions (costly-to-reverse choices: framework, runtime, package manager, lint lane, database, auth)
| Decision | Chosen | Runner-up and why it lost | Evidence | Revisit if |
|---|---|---|---|---|

## Evidence (looked up in this run per `references/research.md`: scaffold CLI, templates, CI action SHAs, `securityCheck`)
| Claim | Source (`owner/repo@commitSha:path:line`, URL or tool result) |
|---|---|

## Integrations & Scaffolder extras
| Service / Extra | SDK or flag | Env vars / Keep or opt out | Tested with / Note | Docs |
|---|---|---|---|---|

## Versions (`check-versions.mjs <every planned package>`: pins, conflicts, missing peers, deprecations) & Tests (one per core feature + main smoke flow)
| Package or Feature | Version or Test | Note |
|---|---|---|

## Risks & Quality gates (`format`, `lint`, `typecheck` when typed, `test`, `build`, app `dev server`)
| Gate or Risk | Command or check | Required |
|---|---|---|

## Steps
1. [ ] Create in `<target>` with `<creational CLI / boilerplate + non-interactive flags>` (`references/boilerplates.md`); apply `apply-template.mjs <target> base <stack> dependabot --pm <pm>` (dry run, then `--write`).
2. [ ] Install resolved versions; implement `<feature> → <files>` with its test; format once, then run `verify-project.mjs <target>`; hand over README run section and `AGENTS.md`.

## Approval (building starts only after explicit user approval; set `status: Approved`, then `Built` after gates pass)
Approved by user on `<date>`, changes: `<none or list>`.
