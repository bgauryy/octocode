---
status: Proposed
question: <What outcome does the user need?>
---

# PRD: <name>

Use concise entries for a bounded project. Add optional RFC sections only for real decisions; split detailed design/execution only when needed. Remove template instructions after filling.

## Summary
<Users, problem, outcome, target/platform, constraints and exclusions. Distinguish supplied facts from assumptions; cite the request/context.>

## Features
| ID | Priority | Consumer | Before → After | Example input → Outcome | Accepted by |
|---|---|---|---|---|---|

## Proposed design
<Feature-linked journeys, data/interfaces, success and recovery; relevant first-run, return, cancel and exit paths. For UI: layout, tokens and applicable states/accessibility; for services or terminals: their lifecycle/interaction contract. Preserve brand inputs. Split design only if its detail warrants it.>

<Chosen base/ref, feature coverage and gaps, source-backed practices and effects. Link each adopted practice to an observable check. Compare alternatives for open choices; a fixed compatible choice needs no invented runner-up.>

## Tasks and rollout
| ID | What to make | Where | Serves | Depends on | Done when |
|---|---|---|---|---|---|

<Prerequisites, first usable slice and ordered commands: creation, resolved dependencies, setup/env, checks and local run. Add P IDs in a Prerequisites section when tasks depend on them. Keep commands here or link the separate plan; do not duplicate. No publishing unless requested.>

## Validation and success
| ID | Accepts | Given | When | Then (observable outcome) | Evidence / Status |
|---|---|---|---|---|---|

| Quality check | Exact command / Scope | Evidence / Status |
|---|---|---|

<Include applicable lint, format, types, tests, artifact/runtime and UI checks. Explain omitted gates; do not invent a build for directly executed source. Results distinguish passed, failed and not run, with build/target identity.>

## Open questions
<Blocking (Q1): question, consequence, deciding evidence and owner. Non-blocking (Q2): detail, owner and resolution trigger. Use None. only when none remain.>

## Approval
<Record existing authorization or the user's approval of the concrete scope and effects; then set Accepted. Set Implemented only after required acceptance and quality checks pass.>

## Sources
<Recorded request/context and inspected source links with relevant ref/version. Store short findings here; use context/ for attachments or substantial evidence. List each cited source once.>
