Load when choosing how work should proceed.

# Workflow catalog

Choose one primary workflow by what must be true at completion. Add another only for a distinct check. For example, a migration can use a batch to copy records, but finishing the copy does not establish that old readers can retire. Ordinary tasks go directly to their domain skill.

## Execution patterns

| Need | Workflow and path | Done when |
|---|---|---|
| One scoped result | **Bounded execution** → confirm inputs → perform the authorized action → check | The domain acceptance check passes on the requested target. |
| Choose among proposals | **[Compare alternatives](compare-alternatives.md)** → generate → challenge → test | A feasible choice meets the agreed criteria, or the decision remains open with a specific next check. |
| Cover a whole system | **[Single-actor BFS/DFS audit](single-actor-traversal.md)** → inventory broadly → trace each path deeply → reconcile coverage | Reconcile the inventory and empty the traversal queue. Report any unverified paths. |
| Change running behavior | **[Runtime surgery](runtime-surgery.md)** → reproduce → prove cause → change/build → activate → replay | The intended loaded artifact passes the same acceptance and material edge checks. |
| Investigate separable questions | **[Independent evidence lanes](composition.md#orchestrator-and-actor-contract)** → assign questions → gather primary evidence → merge | Recheck deciding sources at matching revisions. Count shared observations once and resolve or report disagreements. |
| Decide what to delegate to `assistant_agent` | **[Assistant workflow](assistant.md)** → triage → brief → verify | Apply the guide’s reflection and stopping rules before integrating a result or retrying. |
| Change separate parts concurrently | **[Parallel write lanes](parallel-write-lanes.md)** → partition paths → edit → integrate → check | Checks pass on the merged tree under one build owner. |
| Check a result independently | **[Independent acceptance](role-patterns.md)** → give the checker the contract and raw inputs → derive checks → inspect result | An independent checker verifies consumer and edge cases against stable criteria. Disclose when only a self-check was possible. |
| Distinguish rival causes | **[Hypothesis checking](mental-models.md#issue-hunting-loop)** → predict a distinct observation for each rival → run the smallest deciding check → compare | The observation separates the causes, or the deciding gap is named. |
| Act on changing state | **[Stateful procedure](verification.md#diagnose-and-replan-from-evidence)** → inspect prerequisites → act → confirm durable effect | Verify the intended transition by operation identity. Reconcile uncertain effects before replay. |
| Process a collection across interruptions | **[Batch reconciliation](batch-reconciliation.md)** → pin scope → checkpoint items → reconcile | Each expected identity has the required outcome and no unexplained extras or duplicates remain. |
| Switch between live versions | **[Staged migration](staged-migration.md)** → establish compatibility → move data and traffic → retire | Consumers use the new path, state agrees and retirement conditions hold for the requested phase. |
| Release, publish or deploy | **Release** → freeze version, commit and digest → publish authorized dependencies first → publish the target → verify at the consumer | Consumers receive the frozen identity. [Reconcile a lost receipt](verification.md#diagnose-and-replan-from-evidence) before retrying. Preserve immutable versions. Roll forward or move an authorized mutable alias to a compatible version. |
| Diagnose waste or resource growth | **[Resource-flow audit](resource-flow.md)** → map → measure → diagnose → repair → replay | Both runs pass. The target improves while required metrics stay within limits and evidence remains intact. |

A workflow name sets no worker count: split duties across actors only under the [orchestrator and actor contract](composition.md#orchestrator-and-actor-contract). A proposed selection needs no ledger; an executed one keeps the [coverage ledger](verification.md#keep-one-compact-coverage-ledger).

## Task workflows

Choose the domain owner separately from the execution pattern. Use installed skills; these names do not imply availability.

| Task | Owner skill |
|---|---|
| Source, history or package evidence | `octocode-research` |
| Dependency graphs, impact or cycles | `octocode-graph` |
| Diagnose a failure or slowdown / design a test plan | `octocode-debugging` / `octocode-test-plan`, respectively |
| Live work assignment and recovery / relay to another agent | `octocode-orchestrator` / `octocode-messages-proxy`, respectively |
| Octocode setup, login or client connection | `octocode-get-started` |
| Implementation, architecture, refactor or cleanup | `octocode-engineer` |
| New app or project scaffold | `octocode-generate` |
| Diff review or merge decision / explicit critique without a verdict | `octocode-pr-review` / `octocode-roast`, respectively |
| Research gaps, competing explanations and experimental tests | `octocode-hypothesis` |
| Generate alternatives, optionally followed by a test design | `octocode-brainstorming` first, then `octocode-hypothesis` for the test |
| Written design proposal | `octocode-rfc-generator` |
| Public-page extraction / live browser work | `octocode-scraping` / `octocode-browser-tools`, respectively |
| Documentation / skill maintenance | `octocode-documentation` / `octocode-skills`, respectively |
| Prompts, evaluation, one agent's harness or agent messaging setup | `octocode-agentic` |

In the Octocode repository, `octocode-dev` owns builds, tests and contract generation.
