# RFC for the simulator correctness audit

Status: Proposed  
Owner: Simulator maintainers

## Summary

Audit the current working tree by running the public entry points and challenging their outcome claims. Use three independent review lanes and one integration owner. Each confirmed defect needs a reproducer, a repair and a passing regression. Keep provider behavior and physical capacity claims tied to runtime evidence.

A source-only review is fast but can miss misleading success states. A live fleet trial can measure actual latency and quality but introduces provider variation and cannot replace repeatable regressions. Start with deterministic tests and use local runtime checks for the boundaries they can establish.

## Features

| Feature | Consumer            | Before → after                                                     | Example                          | Accepted by |
| ------- | ------------------- | ------------------------------------------------------------------ | -------------------------------- | ----------- |
| F1      | Flow author         | Suspect engine outcomes → verified transitions                     | Check limits and recovery        | V1          |
| F2      | Harness author      | Suspect mailbox and trace cases → checked receipts and attribution | Retry and inspect duplicate IDs  | V2          |
| F3      | Experiment operator | Suspect ranking and UI outcomes → checked reports                  | Compare equal work under failure | V3          |

## Proposed design

| Lane      | Scope                                                                                                                                   | Acceptance evidence                                                                    |
| --------- | --------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------- |
| Engine    | Schema and modules, virtual scheduling, limits, context, pricing, cache, memory, hooks, permission boundaries, checkpoints and recovery | Challenge task status, state transitions, ledger reconciliation and evidence freshness |
| Harness   | Mailbox CLI, retries, outage and cancellation, trace inspection, local message delivery and recorded model requests                     | Compare timeline and identity invariants, then run targeted local runtime tests        |
| Workbench | Scenarios, orchestration and pool, equal work, failure assessment, campaign, browser and exports                                        | Exercise normal and fault paths, compare acceptance and replay exported inputs         |

## Tasks and rollout

| Task | What                                   | Where                                       | Serves     | Depends on | Done when                                   |
| ---- | -------------------------------------- | ------------------------------------------- | ---------- | ---------- | ------------------------------------------- |
| T1   | Reproduce findings and record severity | Package sources, tests and runtime          | F1, F2, F3 | None       | Each finding has a repeatable case          |
| T2   | Repair confirmed defects               | Owning source modules                       | F1, F2, F3 | T1         | Regressions pass                            |
| T3   | Verify public entry points             | Test suite, browser, CLI and runtime probes | F1, F2, F3 | T2         | Results and remaining coverage are recorded |

Deliver local changes for review. Revert an individual repair and its regression if it breaks an existing valid workload.

## Validation and success

- V1 (F1). Given a malformed or interrupted flow, its guards and outcome must match the declared rules.
- V2 (F2). Given interrupted delivery or an inconsistent trace, the harness checks must expose the event or inconsistency.
- V3 (F3). Given equal work and a failed candidate, the reports and UI must keep the failure visible.

## Open questions

Non-blocking (Q1): Local fixtures establish only the behavior they exercise. The integration owner records provider coverage separately.

## Sources

- [Package contract](README.md)
- [Research and limitations](RESEARCH.md)
- [Existing design](RFC.md)
