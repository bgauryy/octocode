---
status: Proposed
---

# RFC: Agentic flow and context simulator

Use an offline discrete-event model to test context and orchestration hypotheses, with separately labeled source probes. The package is implemented as a POC; adoption as a production planning tool remains proposed.

## Summary

The user owns acceptance. The decision is to make a reusable simulator with a declarative flow format and an inspectable HTML interface. It replaces a fixed two-agent experiment with bounded graphs and explicit events. It can reveal contradictions in declared budgets and evidence flows; it cannot prove model quality or vendor behavior.

## Features

| ID  | User-visible change                                                                                                                 | Acceptance |
| --- | ----------------------------------------------------------------------------------------------------------------------------------- | ---------- |
| F1  | Fixed flow → custom agents, dependencies, timed user events and peer handoffs                                                       | V1         |
| F2  | Aggregate context → per-agent blocks, output reserves, artifact completeness and paid compaction                                    | V2         |
| F3  | Flat cost → warm/cold prefixes, expiry, rate admission and concurrent budget behavior                                               | V3         |
| F4  | One uninterrupted run → approval, checkpoint, crash, replay and cancellation                                                        | V4         |
| F5  | Assumed correctness → reproducible traces, browser checks and isolated pinned-source comparisons                                    | V5         |
| F6  | Unpriced recall → scoped memory lifecycle with operation fees and later model-input costs                                           | V6         |
| F7  | Ad-hoc tuning → modular graphs, harness assessments, failure cases and equal-work policy sweeps                                     | V7         |
| F8  | Isolated agents → permission/hook boundaries, shared/local memory, model reasoning budgets and fixed-work orchestration comparisons | V8         |

## Proposed design

The orchestration research extension adds seven equal-work topologies, a bounded runtime worker pool, hierarchical team-size sweeps and workload campaigns. See [question coverage](QUESTIONS.md) for each supported experiment and its limits. Custom graphs are bounded to 2,048 agents and 20,000 tasks. Larger runs retain occupancy changes instead of duplicating all-agent snapshots.

Pool ownership is part of the checkpoint state. Resuming restores the exact live assignment rather than reconstructing it from completed tasks. A completed run that exceeded its declared budget remains visible but is ineligible for the cost/time frontier.

`src/schema.mjs` validates JSON before the engine allocates state. `src/engine.mjs` schedules eligible tasks, advances virtual time to an arrival or completion, updates contexts and records transitions. `src/context.mjs` owns cache matching, pricing, artifact retention and compaction planning. `src/scenarios.mjs` creates finite graphs for the presets. The browser renders the same engine used by Node tests; it does not reimplement accounting.

For F1, agents own separate context arrays. Messages reference artifacts while appending recipient context; user events wait for a safe boundary. World events can occur while tools are running. A tool result from an earlier revision is stale even when its completion occurs after a revision change.

For F2, a model request must fit input plus output reserve. Masking preserves locators; summarization pays for a separate request that must itself fit. Verification checks whether the referenced artifact retains each required synthetic fact. It does not accept memory or summary prose as primary evidence.

For F3, cache hits discount input price without reducing window occupancy; rate admission uses the configured cached-token weight. A shared cold-prefix barrier can trade latency for reuse. Reserved budgets include outstanding requests; postpaid admission deliberately permits overshoot. Rate limits are a rolling virtual minute. Prices and retention are user assumptions.

For F4, checkpointing requires no in-flight work. Resume restores context and task progress while retaining spend and the action journal. A committed action is reconciled by task ID. This models a known committed outcome, not a distributed exactly-once guarantee. Stop cancels outstanding modeled work and bills declared output conservatively.

For F5, the UI exposes trace export, one-policy comparisons, artifact status and recorded source probes. Import accepts data only; the built page makes no model calls. Existing runtime contracts and agent prompts are unchanged.

For F6, memory writes persist a scoped record outside the working context. Reads pay the configured backend charge, return only fresh records and append unverified leads. Later model requests account for the recalled tokens separately. Cache writes have an optional premium; warming, TTL origin and cached-token rate weight are independent assumptions.

For F7, `src/flows.mjs` composes local task graphs with explicit links. `src/workbench.mjs` assesses current obligations and compares completed runs on cost and virtual time. `tools/evaluate.mjs` exposes the same operations to local scripts. The UI groups experiments by agentic area and keeps unsupported production claims visible.

For F8, `src/permissions.mjs` defines symbolic provenance and semantic grant requirements; hooks run at explicit boundaries. `src/cache-layers.mjs` exposes independent lifetimes. Memory supports scoped shared/agent records and optimistic version checks. Per-agent model profiles account for declared reasoning cost and retained context. `src/orchestration.mjs` compares four topologies on identical evidence work, while `src/workflow-catalog.mjs` maps the skill catalog with coverage limits. Actual security enforcement and model quality remain outside this model.

### Decisions and reasoning

**D1: Discrete events instead of live agents.** Deterministic scheduling makes races reproducible without provider cost. Live agents provide realism but conflate model variance with accounting errors. Reconsider when a trace adapter can replay independently measured runtime events.

**D2: Finite DAG instead of arbitrary executable plugins.** A bounded plan is inspectable, importable and terminates under explicit guards. Arbitrary code can obscure ownership and make untrusted imports executable. Reconsider dynamic graph expansion only with explicit step/depth limits and replayable decisions.

**D3: Abstract tokens and evidence instead of inferred intelligence.** Numerical input and declared retention expose the assumptions. Character-based token estimates and fabricated quality scores imply unjustified precision. Reconsider with provider-tokenized traces and independent task graders.

**D4: Separate source observations from simulation.** The [source probe fixture](fixtures/source-probes.json) supports narrow cost/artifact conclusions. It does not validate swarms, cache timing or summarization. Extend source equivalence only with a reproducible probe for each new claim.

**D5: Inspect real traces without silently turning them into synthetic runs.** `src/trace-import.mjs` validates Octocode agentic-testkit request arrays and reports observed, estimated and unknown usage separately, with `(span, agent)` context grouping and explicit/inferred event counts. It does not yet replay those requests through the policy simulator: actual ordered provider messages and actual token provenance remain separate evidence until an event-timed trace replay can preserve both.

## Tasks and rollout

| ID  | Work and owner                                                                                                                        | Serves | Depends on | Done when      |
| --- | ------------------------------------------------------------------------------------------------------------------------------------- | ------ | ---------- | -------------- |
| T1  | Package maintainer: schema and scheduler in `src/schema.mjs`, `src/engine.mjs`                                                        | F1     | None       | V1 passes      |
| T2  | Package maintainer: context, cache and evidence accounting in `src/context.mjs`                                                       | F2, F3 | T1         | V2 and V3 pass |
| T3  | Package maintainer: checkpoint, journal and stop transitions in `src/engine.mjs`                                                      | F4     | T1         | V4 passes      |
| T4  | Package maintainer: browser UI, build and source probe in `web/`, `tools/`, `tests/`                                                  | F5     | T2, T3     | V5 passes      |
| T5  | Package maintainer: scoped memory and cost accounting in `src/engine.mjs`, `src/schema.mjs`                                           | F6     | T2         | V6 passes      |
| T6  | Package maintainer: module composition, assessments, UI and CLI in `src/flows.mjs`, `src/workbench.mjs`, `tools/evaluate.mjs`, `web/` | F7     | T4, T5     | V7 passes      |
| T7  | Package maintainer: boundary, cache-layer, model, memory and topology contracts in `src/` and their UI                                | F8     | T5, T6     | V8 passes      |

The POC is opt-in and local. No production service consumes it. Roll back by ceasing use of the package; no persisted production data needs migration. Expand its use only after a pinned real trace reproduces a relevant failure and the corresponding model invariant agrees. A mismatch blocks that modeled claim, not unrelated experiments.

## Validation and success

| ID  | Given–When–Then                                                                                                                                                                                                                       | Accepts |
| --- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------- |
| V1  | Given a scheduled user event during a request, when time advances, then that event queues behind the target agent while another agent receives its event on time; presets settle within bounds                                        | F1      |
| V2  | Given lost or stale primary evidence, when verification runs, then completion blocks; given paid compaction, its input/output/cost is accounted and locators survive                                                                  | F2      |
| V3  | Given identical workloads, when cache expires, then billing changes but occupancy does not; given simultaneous requests, reserved admission respects its ceiling while postpaid admission can overshoot                               | F3      |
| V4  | Given commit before acknowledgement, when crash/resume runs, then the action executes once; cancellation leaves no active reservations                                                                                                | F4      |
| V5  | Given a built page and pinned source modules, when browser and source tests run, then UI controls operate and isolated cost/artifact observations match the modeled cases                                                             | F5      |
| V6  | Given a write, read, source drift and another read, when the flow runs, then every configured operation is billed, only the fresh read returns context and memory does not prove primary facts                                        | F6      |
| V7  | Given a modular graph, when modules are linked and swept, then IDs are unambiguous, dependencies remain valid and incomplete runs are excluded from the frontier                                                                      | F7      |
| V8  | Given external/private data, queued hooks, resume, shared-memory races and alternate topologies, when evaluated, then provenance and current grants survive, charges reconcile, stale writes refuse and compared work stays identical | F8      |

Run `node --test tests/*.test.mjs`, build with `node tools/build.mjs`, then run `node tests/browser.mjs` with Playwright and Chrome available. Run `SOURCE_ROOT=/path/to/checkout bun test tests/source-probe.test.ts` for the independent source cases. Test coverage is evidence about these scenarios, not proof that every graph or provider is represented.

## Open questions

Non-blocking (Q1): Which real runtime trace can calibrate token accounting and event order first? The user selects the runtime before adding a trace adapter; until then all latency and token inputs are assumptions.

Non-blocking (Q2): Which provider cache pricing and compaction contract needs emulation? The package maintainer must pin official specifications and executable observations before adding a provider profile. Cache-write premiums are configurable. Exact provider serialization, routing and native payloads remain unmodeled.

Non-blocking (Q3): Which workload needs dynamic swarms, real artifact ACL enforcement or remote mutation reconciliation? The user prioritizes these when a concrete workload needs them. Independent tool permits and unknown-outcome refusal are modeled; real distributed enforcement is not.

## Sources

- [Research question coverage](QUESTIONS.md), [campaign implementation](src/research.mjs), [scale and pool checks](tests/scale.test.mjs).

- [Schema and limits](src/schema.mjs), [scheduler](src/engine.mjs), [context operations](src/context.mjs), [preset graphs](src/scenarios.mjs).
- [Behavior checks](tests/engine.test.mjs), [browser checks](tests/browser.mjs), [source probe](tests/source-probe.test.ts), [recorded source observations](fixtures/source-probes.json).
- Pinned source at commit `2e32ac5a8b436274a2b70de6c239714cc57a391b`: cost admission `packages/coding-agent/src/session/cost-gate.ts:112`, output capture `packages/coding-agent/src/tools/streaming-output.ts:1323`, documented in-flight overshoot `docs/settings.md:1232`.

- [Workbench checks](tests/workbench.test.mjs), [flow composition](src/flows.mjs), [assessments](src/workbench.mjs), [research and experiment design](RESEARCH.md).

- [Permission checks](tests/permissions.test.mjs), [model checks](tests/models.test.mjs), [orchestration checks](tests/orchestration.test.mjs), [workflow coverage](WORKFLOWS.md).
