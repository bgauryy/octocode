# Questions this lab can test

Use **Experiments** to compare equal work, then run the robustness campaign before selecting a design. A cheap failed run cannot win. Every result is conditional on declared tokens, durations, prices, evidence and failure schedules. This page distinguishes executable experiments from claims that still require real agents.

## Orchestration questions

| Question                                                | Executable experiment                                                                                                                         | What the result does not establish                                             |
| ------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------ |
| Can one supervisor manage hundreds of workers?          | Compare flat hub and hierarchy with up to 1,000 workers; inspect supervisor occupancy, elapsed time, model calls and handoff tokens.          | Real supervisor comprehension or live infrastructure capacity.                 |
| Do team leaders help?                                   | Sweep `teamSize` and `workers` with fixed `workItems`; hierarchy pays for leader planning, aggregation and handoffs.                          | An inherent quality benefit from hierarchy.                                    |
| Which topology fits this workload?                      | Seven strategies: single, hub, hierarchy, swarm, verifier, pipeline and online pool.                                                          | A universal winner beyond the tested workloads.                                |
| What task granularity works best?                       | Change item count and per-item payload; compare within each fixed-work case. Custom graphs can declare uneven task sizes.                     | Different decompositions have equal semantic difficulty.                       |
| Which scheduling algorithm helps?                       | FIFO or estimated critical path chooses ready work under resource limits. A dispatch window bounds admitted item dependencies.                | Exact future duration prediction.                                              |
| Can idle workers take more work?                        | Online pool chooses idle workers; model/tool pairs keep the same owner until completion. Compare first-available with least-context dispatch. | Arbitrary agent programs that create new tasks at runtime.                     |
| Does specialization help?                               | Supply separate worker and coordinator model profiles, or role-specific agents in custom JSON.                                                | Skill or reasoning quality caused by a role label.                             |
| Does agent reuse help?                                  | More items than workers reuses context; one worker per item approximates fresh execution. Compare input, cache and compaction overhead.       | Real provider session creation overhead unless declared.                       |
| Where is the supervisor bottleneck?                     | Inspect lead busy time, model calls, returned context and hierarchy sweeps.                                                                   | Undeclared cognitive processing time.                                          |
| What communication frequency works best?                | Custom message nodes model repeated, batched or terminal updates; peer swarm adds explicit exchanges and paid reviews.                        | Whether additional messages improve reasoning.                                 |
| Which aggregation method works best?                    | Compare full/brief/summary handoffs and leader aggregation; inspect locators and verified facts.                                              | Semantic fidelity from merely declaring a summary size.                        |
| What context allocation works best?                     | Independent agent windows, prefixes, tools, output reserves, model profiles and context histories.                                            | A model's effective attention capacity.                                        |
| When does compaction help?                              | Sweep off/mask/paid-summary policies, thresholds and raw tails; inspect evidence retention and cost.                                          | Empirical summary accuracy.                                                    |
| Is warming cache worthwhile?                            | Compare off/agent/shared cache, warming barrier, TTL, write premium and availability timing.                                                  | Provider-exact cache keys or guaranteed hits.                                  |
| Do cache layers invalidate correctly?                   | Independent prompt cache, memo, memory, artifacts and checkpoint controls; source drift and eviction events.                                  | A production distributed cache implementation.                                 |
| When does shared memory pay?                            | Shared/local reads and writes with operation fees, processing charges and subsequent model input.                                             | Semantic search relevance or durable external storage.                         |
| What about conflicting memory writes?                   | Version preconditions reject stale writes; unguarded overwrites produce findings.                                                             | Automatic contradiction resolution.                                            |
| Which models and effort levels help?                    | Override per-role prices, speed, reasoning tokens and retention without changing item outputs.                                                | An effort label predicting quality or token use.                               |
| Where does verification belong?                         | Worker/custom checks, leader checks or a separate paid verifier model followed by evidence validation.                                        | A real answer grader; primary-locator availability is only a structural check. |
| How do failures affect the design?                      | Declare per-item failures, retries and rate limits; unknown mutation outcomes halt.                                                           | Automatic remote reconciliation after an ambiguous write.                      |
| Can interrupted agents resume?                          | Quiescent checkpoint/crash/resume, action journal, retained/cold provider cache and current grants.                                           | Durable process or machine recovery.                                           |
| How does new user input propagate?                      | Timed steering takes priority at safe agent boundaries; messages explicitly distribute it to other roles.                                     | Instant broadcast to every worker.                                             |
| Can private or external data leak through another path? | Grants, provenance, hooks and model-ingestion gates apply across memory, handoffs and summaries.                                              | Real content classification, OS isolation or artifact ACL enforcement.         |
| Can budgets and limits be exceeded?                     | Reserved versus postpaid admission, provider/tool slots, RPM/TPM, deadline and event guards.                                                  | Undeclared provider charges or network latency.                                |
| Which stopping rule works best?                         | Explicit verification gates, budget/deadline/event limits and cancellation. Test costs incurred before stopping.                              | Semantic "enough evidence" decisions or automatic quorum cancellation.         |
| Is a winner robust?                                     | Campaign runs the same candidates against uniform, uneven, retrying, rate-constrained, deadline and context-pressure cases.                   | Statistical confidence from repeated deterministic runs.                       |

## Reproduce a research campaign

From the package directory:

```sh
node tools/research.mjs
```

The JSON report includes the full input specification, every run, per-workload cost/time frontiers and completion counts. Failed runs remain in total costs. A candidate is marked robust only when every declared case completes. Exit 0 means at least one candidate completed every case; exit 1 means none did; exit 2 means invalid input. It does not certify the winner for deployment.

To supply a campaign, pass a JSON file with `workloads` and `candidates`. Each entry has a unique `id` and `options`; candidates also name `strategy`. Candidate options cannot change item count, payload, durations or failure schedules. Model and scheduling differences remain visible experimental choices. Campaigns are bounded to 128 runs.

```json
{
  "workloads": [
    {
      "id": "uneven",
      "options": {
        "workItems": 4,
        "itemDurations": [10000, 100, 100, 100]
      }
    }
  ],
  "candidates": [
    { "id": "flat", "strategy": "hub", "options": { "workers": 2 } },
    { "id": "pool", "strategy": "pool", "options": { "workers": 2 } },
    {
      "id": "teams",
      "strategy": "hierarchy",
      "options": { "workers": 2, "teamSize": 1 }
    }
  ]
}
```

Large experiments must explicitly declare suitable budget, RPM/TPM, concurrency, context, event and time limits. Keeping restrictive limits is useful when testing refusal; the simulator never inflates them to manufacture completion. Custom flows accept up to 2,048 agents and 20,000 tasks; the orchestration generator accepts up to 1,000 workers and 1,000 items. These are validated bounds, not a claim that every graph of that size finishes quickly.

## Checks behind the claims

- [Scale tests](tests/scale.test.mjs): 1,000-agent execution with reconciled billing, deep DAG validation, failure propagation, scheduler priority and pool ownership/recovery.
- [Orchestration tests](tests/orchestration.test.mjs): equal work, actual pipeline transfers, paid verification, hierarchy, runtime pool redispatch and 1,000-worker flat/hierarchical execution.
- [Research tests](tests/research.test.mjs): deterministic campaigns, equal-work enforcement and exclusion of failed cheap candidates.
- [Interaction tests](tests/interactions.test.mjs): 144 combinations of cache, compaction selection, model boundary, provenance gates and handoff mode through memory. This matrix does not force a compaction in every case; [engine tests](tests/engine.test.mjs) exercise actual pressure and summary admission.
- [Invariant tests](tests/invariants.test.mjs): 240 generated graphs check termination, reservation, capacity and billing invariants.
- [Permission tests](tests/permissions.test.mjs), [model tests](tests/models.test.mjs) and [browser checks](tests/browser.mjs) cover the boundary contracts and visible controls.

The next evidence needed for a production recommendation is a held-out set of actual harness tasks with provider usage, timings, failure outcomes and independent answer grading. Use it to calibrate declared inputs and check whether the simulated tradeoff persists. The offline test suite cannot substitute for that experiment.
