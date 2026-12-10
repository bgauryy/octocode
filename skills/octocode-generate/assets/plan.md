---
status: Draft
project: <name>
target: <absolute folder>
prd: <generation-folder>/PRD.md
---

# Execution plan: <name>

Use only when execution detail needs a separate document. Product scope, feature/task/check definitions and approval stay in the PRD. Reuse its IDs; move commands here instead of keeping duplicate plans.

## Starter and tooling
| Choice / Source ref | Required features present / Adapt / Missing | Runtime, license, hooks, extras | Decision / Gap to fill |
|---|---|---|---|

<Preserve working conventions; inspect the actual scaffold before applying missing templates. Resolve selected versions and peers. Justify additional libraries against platform facilities; list env variables without values.>

## Execution
| PRD task / Dependencies | Exact command or implementation boundary | Feature / Check IDs | Result / Evidence |
|---|---|---|---|

<Order: approved creation and baseline → first usable journey and recovery → remaining features → final artifact/acceptance. Link detailed design when it exists.>

## Verification
| Gate / Target | Command / Actual scope | Evidence / Status |
|---|---|---|

<Confirm script/ignore/project coverage. Record applicable format/lint/types/tests, bundle/package, runtime/consumer and PRD acceptance. For relevant interfaces add visual, web delivery, performance, reactive/cache checks. Explain non-applicable gates; missing required checks cannot be skipped.>

## Handoff
<Checked run/setup commands, acceptance evidence and failed/unverified scope with its resolving action. Mark Approved with PRD scope acceptance; Built only after required checks pass.>
