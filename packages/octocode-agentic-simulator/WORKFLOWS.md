# Workflow coverage and supervisor design

The simulator maps all ten execution-pattern rows in [octocode-workflows](../../skills/octocode-workflows/references/catalog.md#execution-patterns). Each row has a finite, runnable graph, primary-artifact obligations and an explicit limitation. This is coverage of the catalog's declared structures, not proof that real builds, deployments, agents or services behave correctly.

Use `workflowCatalog` and `workflow(id)` from [workflow-catalog.mjs](src/workflow-catalog.mjs). `workflow(id)` returns ordinary validated flow JSON, so the same simulator, policy sweep, report and failure injections apply. Returned graphs are fresh objects. Task IDs and evidence obligations remain inspectable.

```js
import { workflow } from './src/workflow-catalog.mjs';
import { Simulator } from './src/engine.mjs';
const run = new Simulator(workflow('evidence-lanes')).run();
console.log(run.status, run.metrics, run.findings);
```

## Execution patterns

**Modeled** means the declared structural mechanism runs in the simulator. **Partial** means the graph represents only part of the pattern's deciding acceptance condition. Every case still uses synthetic inputs; neither label certifies a production workflow.

| Catalog pattern            | ID               | Coverage | What runs                                                                                                | What remains outside the model                                                                    |
| -------------------------- | ---------------- | -------- | -------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------- |
| Bounded execution          | `bounded`        | Modeled  | User input → plan → tool result → acceptance                                                             | Actual domain execution and semantic correctness                                                  |
| Single-actor BFS/DFS audit | `traversal`      | Partial  | One actor inventories two declared paths and reconciles their evidence                                   | Live discovery, unbounded frontiers, reconciliation with a real system inventory                  |
| Runtime surgery            | `runtime`        | Partial  | Separate build/runtime duties; baseline → change/build → activation → identity observation → replay gate | Real loaded identity, processes, binaries, activation and interface tests                         |
| Independent evidence lanes | `evidence-lanes` | Modeled  | Parallel collectors → locator handoffs → coordinator verification → synthesis                            | Whether sources are independent or contradictory in meaning                                       |
| Parallel write lanes       | `write-lanes`    | Partial  | Disjoint declared writers → one integration owner → merged acceptance gate                               | Filesystem locks, leases, merge conflicts, atomic integration and actual merged-tree tests        |
| Independent acceptance     | `acceptance`     | Modeled  | Separate checker context receives contract and primary locators                                          | Whether the checker has a genuinely independent oracle or detects semantic defects                |
| Hypothesis checking        | `hypothesis`     | Partial  | Rival framing → distinguishing observation → source gate → conclusion                                    | Causal inference and whether the observation actually separates rival explanations                |
| Stateful procedure         | `stateful`       | Modeled  | Prerequisites → checkpoint → journaled action → acknowledgement → effect observation                     | Real durable storage, unknown remote effect reconciliation and distributed exactly-once execution |
| Release                    | `release`        | Partial  | Declared frozen identity → dependency publish → target publish → consumer observation                    | Registries, deployment, version immutability, roll-forward and rollback execution                 |
| Resource-flow audit        | `resource`       | Modeled  | Fixed workload, repeated requests and evidence-preserving comparison through the policy sweep            | CPU, heap, production latency and model-quality measurements                                      |

All catalog graphs include nonempty primary-evidence obligations. Truncating those artifacts can block acceptance. An `action` node is a simulated journal entry; its name does not execute the named real-world operation.

## Communication structures

The [interaction-pattern reference](../../skills/octocode-workflows/references/interaction-patterns.md) defines analogies, not automatic performance benefits. These structures map to the existing simulator mechanisms:

| Interaction pattern                      | Available representation                                                             | Coverage gap                                                                                                    |
| ---------------------------------------- | ------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------- |
| Pipeline / assembly line                 | Dependencies, messages and verification nodes                                        | Real schema/semantic conversion checks                                                                          |
| Dependency graph / build system          | Validated DAG, joins, blocked descendants                                            | Live dependency discovery and actual build identities                                                           |
| Queue / postal network                   | Timed tasks, retries, journal and declared message acknowledgement/reply obligations | Dynamic recipient snapshots, persistent transport, duplicate/reordered delivery, atomic acknowledgement storage |
| Shared workspace / blackboard            | Artifact locators and scoped memory records                                          | Arbitration, competing writes and transactional updates                                                         |
| Feedback loop / thermostat               | Bounded rounds expanded into a DAG; fixed acceptance gate                            | Dynamic planning and real control-system stability                                                              |
| Reservation / railway signals            | Provider/tool slots and cost reservations                                            | Resource-specific ownership leases, expiry and fencing                                                          |
| Reconciliation / gardener                | World-revision invalidation and explicit rereads                                     | Real desired/observed-state diff and safe mutation planning                                                     |
| Compensation / expedition checkpoints    | Checkpoints and explicit action dependencies                                         | Automatic compensation and atomic rollback                                                                      |
| Competing hypotheses / immune response   | Distinct evidence lanes and observation gates                                        | Independence, correlated false alarms and causal inference                                                      |
| Contract negotiation / adapter handshake | Declared tool results, dependency gates and blocked routes                           | Live capability negotiation and executable wire-schema compatibility                                            |

## Choose a supervisor method by the missing check

The [composition contract](../../skills/octocode-workflows/references/composition.md) assigns one accountable coordinator, one acceptance ledger and bounded actor duties. It does not require several agents. The simulator follows this distinction: node names describe work; they do not grant authority or make an observation independent.

| Situation                                                 | Starting method                                                  | Compare or reject when                                                              |
| --------------------------------------------------------- | ---------------------------------------------------------------- | ----------------------------------------------------------------------------------- |
| One scoped fact or deterministic task                     | One actor with a deciding check                                  | Delegation adds no distinct evidence or capability                                  |
| Separable research questions                              | Coordinator plus evidence lanes                                  | Shared context or handoffs dominate the fixed workload                              |
| A costly acceptance boundary                              | Producer plus separate checker given contract and primary inputs | The checker merely repeats the producer's conclusion                                |
| A whole-system traversal explicitly assigned to one actor | One actor with a declared inventory/frontier                     | Do not turn this pattern into a swarm; live discovery remains outside this model    |
| Shared writes or builds                                   | Disjoint ownership and one integration/build owner               | Real locks and stale-write checks are missing; a simulated lane name is not a lease |
| Changing state or interrupted work                        | Reconcile current state and effects before continuing            | Effect is unknown or evidence basis changed; automatic replay is unsafe             |
| Resource optimization                                     | Fixed-workload baseline and one policy change                    | Required evidence or acceptance worsens; a lower bill alone is not improvement      |

The [role-pattern reference](../../skills/octocode-workflows/references/role-patterns.md) treats roles as duties. Add an actor only for a distinct check, capability or evidence lane. The model can measure declared coordination tokens, window pressure and virtual delay; it cannot prove that hierarchy, flat peers or a judge improves real answers.

## Task workflows are domain routing

The catalog also lists owner skills for research, implementation, scaffolding, review, brainstorming/RFCs, extraction/browser work, documentation/skill maintenance, and agent-harness work. Those rows choose a domain owner; they are not additional execution algorithms. This package does not invoke those skills or claim they are installed. Any domain can be represented by a declared graph, but real domain-specific acceptance still needs its owning tools and checks.

## Check the coverage claim

Run `node --test tests/workflow-catalog.test.mjs`. The tests pin the catalog rows, ensure every graph completes its declared evidence obligations, preserve single-actor traversal, separate producer/checker contexts and enforce publication/integration dependencies. These tests do not prove the semantic truth of the synthetic observations. Use the [workbench research guide](RESEARCH.md) to turn a real failure into a calibrated regression case.
