Load when choosing how work should proceed.

# Workflow catalog

Choose one primary workflow by what must be true at completion. Add another only for a distinct check. For example, a migration can use a batch to copy records, but finishing the copy does not establish that old readers can retire. For broad evidence, use the [optional scout](scout.md) column to choose what to read first. Ordinary tasks go directly to their domain skill.

## Execution patterns

| Need | Workflow and path | Optional scout | Done when |
|---|---|---|---|
| One scoped result | **Bounded execution** → confirm inputs → perform the authorized action → check | Which passage states the target behavior, and which shows an exception? | The domain acceptance check passes on the requested target. |
| Choose among proposals | **[Compare alternatives](compare-alternatives.md)** → generate → challenge → test | Ask separately about each option’s prerequisite and the strongest objection. | A feasible choice meets the agreed criteria, or the decision remains open with a specific next check. |
| Cover a whole system | **[Single-actor BFS/DFS audit](single-actor-traversal.md)** → inventory broadly → trace each path deeply → reconcile coverage | Which paths cross boundaries? Reconcile even low-ranked paths. | Reconcile the inventory and empty the traversal queue. Report any unverified paths. |
| Change running behavior | **[Runtime surgery](runtime-surgery.md)** → reproduce → prove cause → change/build → activate → replay | Rank traces of the first divergence separately from traces of recovery. | The intended loaded artifact passes the same acceptance and material edge checks. |
| Investigate separable questions | **[Independent evidence lanes](composition.md#orchestrator-and-actor-contract)** → assign questions → gather primary evidence → merge | Which reports share an underlying observation? Verify provenance before counting them. | Recheck deciding sources at matching revisions. Count shared observations once and resolve or report disagreements. |
| Decide what to delegate to `assistant_agent` | **[Assistant workflow](assistant.md)** → triage → brief → verify | Which passages identify a question a separate worker could resolve? Check scope first. | Apply the guide’s reflection and stopping rules before integrating a result or retrying. |
| Change separate parts concurrently | **[Parallel write lanes](parallel-write-lanes.md)** → partition paths → edit → integrate → check | Which changes share a contract or caller? Check exact file ownership before partitioning. | Checks pass on the merged tree under one build owner. |
| Check a result independently | **[Independent acceptance](role-patterns.md)** → give the checker the contract and raw inputs → derive checks → inspect result | Which edge cases could pass a faulty check? Keep expected answers out of the request. | An independent checker verifies consumer and edge cases against stable criteria. Disclose when only a self-check was possible. |
| Distinguish rival causes | **[Hypothesis checking](mental-models.md#issue-hunting-loop)** → predict a distinct observation for each rival → run the smallest deciding check → compare | Ask one observable prediction per rival. Read evidence for the least favored explanation too. | The observation separates the causes, or the deciding gap is named. |
| Act on changing state | **[Stateful procedure](verification.md#diagnose-and-replan-from-evidence)** → inspect prerequisites → act → confirm durable effect | Which logs show a completed transition and which show only intent? Match the operation ID. | Verify the intended transition by operation identity. Reconcile uncertain effects before replay. |
| Process a collection across interruptions | **[Batch reconciliation](batch-reconciliation.md)** → pin scope → checkpoint items → reconcile | Which items need manual review? Reconcile every ID, including missing judgments. | Each expected identity has the required outcome and no unexplained extras or duplicates remain. |
| Switch between live versions | **[Staged migration](staged-migration.md)** → establish compatibility → move data and traffic → retire | Which readers still use the old format? Trace each candidate at the target version. | Consumers use the new path, state agrees and retirement conditions hold for the requested phase. |
| Release, publish or deploy | **Release** → freeze version, commit and digest → publish authorized dependencies first → publish the target → verify at the consumer | Which release notes indicate a breaking change? Verify the actual consumer behavior. | Consumers receive the frozen identity. [Reconcile a lost receipt](verification.md#diagnose-and-replan-from-evidence) before retrying. Preserve immutable versions. Roll forward or move an authorized mutable alias to a compatible version. |
| Diagnose waste or resource growth | **[Resource-flow audit](resource-flow.md)** → map → measure → diagnose → repair → replay | Which traces show repeated work? Compare counters on the same workload. | Both runs pass. The target improves while required metrics stay within limits and evidence remains intact. |

A workflow name sets no worker count: split duties across actors only under the [orchestrator and actor contract](composition.md#orchestrator-and-actor-contract). A proposed selection needs no ledger; an executed one keeps the [coverage ledger](verification.md#keep-one-compact-coverage-ledger).

## Task workflows

Use `octocode-workflows` to design or resume a process. For a single result go straight to its owner. Related skills are optional alternatives or later steps. Use only installed skills and pass verified inputs forward. Stop at the requested result.

| Task | Owner and handoff |
|---|---|
| Ideas or options | `octocode-brainstorming`. For an experiment too, pass feasible options and constraints to `octocode-hypothesis`. |
| Proof or task breakdown | `octocode-reasoning` checks what follows from given premises. |
| Disputed premises or sources | `octocode-critical-inquiry` checks evidence. Carry verified premises into any proof. |
| Separate causes | `octocode-hypothesis` designs a discriminating test. A design alone permits no execution. |
| Votes, objections or shared terms | `octocode-consensus` checks current assent. Report feasibility separately. Approval alone grants no permission to act. |
| Code evidence or dependency map | `octocode-research` for source and history. `octocode-graph` for impact or cycles. |
| Failure or QA cases | `octocode-debugging` isolates the fault. `octocode-test-plan` specifies regression checks. |
| New project or existing code | `octocode-generate` scaffolds. `octocode-engineer` implements or refactors. |
| Design proposal or documentation | `octocode-rfc-generator` for an RFC. `octocode-documentation` for instructions. |
| Merge verdict or blunt critique | `octocode-pr-review` decides merge readiness. `octocode-roast` critiques without a verdict. |
| Public extraction or live interaction | `octocode-scraping` collects pages. `octocode-browser-tools` operates a browser. |
| Setup or skill maintenance | `octocode-get-started` connects a client. `octocode-skills` creates, tests or installs skills. |
| Live assignments or messages | `octocode-orchestrator` coordinates owners. `octocode-messages-proxy` drafts or relays authorized messages. |
| Agent evaluation | `octocode-agentic` diagnoses live behavior. Use retired `octocode-agentic-simulator` only to interpret archived estimates. |
| Feedback after a task | `octocode-learning` saves reusable preferences within the user's memory instructions. |

In the Octocode repository, `octocode-dev` owns builds, tests and contract generation.
