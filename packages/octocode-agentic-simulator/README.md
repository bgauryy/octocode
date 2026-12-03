# Agentic simulator

Explore how context, orchestration, tools, caches and recovery interact before wiring a live agent runtime. This JavaScript package runs deterministic, bounded task graphs in virtual time. The HTML interface exposes separate agent windows, request timelines, evidence, failures and policy comparisons.

## Design a harness

Use the workbench to define a workload, run it, inspect its costs and context, then test changes against the same evidence obligations. The policy sweep identifies cost/time tradeoffs among completed runs; it never assigns an intelligence score. See [research and experiment design](RESEARCH.md) for source-backed hypotheses, suggested team workflows and gaps.

Explicit `memoryWrite` and `memoryRead` nodes use a `memoryKey` within the agent's `scope`. Backend fees, per-million-unit processing and subsequent model-input charges are separate. Misses still incur configured lookup fees. Memory expires or becomes stale after source changes; recalls are leads, not primary evidence.

## Run the lab

Requires Node >=24.15 and the repository's installed dependencies. From this directory:

```sh
node tools/build.mjs
node tools/serve.mjs
```

Open `http://127.0.0.1:4178`, or open the built `dist/index.html` directly. The built page is self-contained and makes no provider requests. Change `PORT` to choose another local port. Page reload resets the experiment.

1. Choose a template: user/system events, research team, peer swarm, pipeline, cold-cache stampede, evidence loss, overflow, retries, budget overshoot or recovery.
2. Set workers, rounds and windows. Generate the template, then adjust policies and select **Apply policies**.
3. **Step** advances to a completion or scheduled arrival; **Play** animates those steps; **Run to stop** settles the graph.
4. Click an agent to inspect its context. Inspect **Trace** for warm/cold usage, retries, steering, compaction and source changes.
5. Use **Compare** to run the same workload with one changed policy. A cheaper blocked run is not a successful optimization.
6. Export the flow to reproduce the configuration; export the trace to inspect the result. Trace exports are reports, not resumable checkpoints.

## What is modeled

| Area          | Behavior                                                                                                                                                             |
| ------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Context       | Independent windows; instructions/tool catalog prefix, messages, assistant output, tool previews, loaded skills, recalled memory, pinned steering and output reserve |
| Orchestration | Coordinator/workers, peer handoffs, pipelines and custom dependency graphs; finite loops expanded into nodes                                                         |
| Tools         | Output offload, capped or failed artifact capture, read-only memoization, source revisions, bounded retries and primary-evidence checks                              |
| Compaction    | Body masking with locators, or a paid summary request with configurable retention and raw tail; summary requests can overflow too                                    |
| Cache         | Per-agent/shared/off, immutable prefix identities, cache floors, expiry, eviction, cold fan-out and a first-response warm barrier                                    |
| Admission     | Independent agent occupancy and provider slots, rolling RPM/TPM, output reservation, hard cost reservation or postpaid threshold                                     |
| Continuation  | Quiescent checkpoint, simulated crash/resume, approval pause, action journal, acknowledgement and cancellation                                                       |
| Inspection    | Context meters, overlapping virtual-time spans, dependency cards, evidence state, JSON trace and A/B experiments                                                     |

Cached tokens remain in context. Their TPM weight, cache availability boundary and TTL origin are configurable assumptions. Prices are editable dollars per million tokens. Summary retention is an explicit assumption, not a measured model-quality score. Source drift invalidates artifact evidence and memo entries, including old-revision tool results arriving after the change.

## Describe another flow

**Custom flow** accepts versioned JSON, with at most 2,048 agents and 20,000 tasks. No uploaded JavaScript is evaluated. Every node names an agent, optional `after` dependencies and optional `at` earliest arrival time in virtual milliseconds. User events queue behind active work on their target agent; global cache/world events can occur during work. A task starts when its arrival, dependencies and permits allow it.

```json
{
  "version": 1,
  "name": "Two agents, one evidence check",
  "agents": [{ "id": "lead" }, { "id": "worker" }],
  "nodes": [
    { "id": "ask", "type": "user", "agent": "lead", "tokens": 200 },
    { "id": "plan", "type": "llm", "agent": "lead", "after": ["ask"] },
    {
      "id": "brief",
      "type": "message",
      "agent": "lead",
      "to": "worker",
      "tokens": 200,
      "after": ["plan"]
    },
    {
      "id": "read",
      "type": "tool",
      "agent": "worker",
      "tokens": 3000,
      "evidence": ["claim"],
      "after": ["brief"]
    },
    {
      "id": "report",
      "type": "message",
      "agent": "worker",
      "to": "lead",
      "tokens": 250,
      "after": ["read"]
    },
    {
      "id": "check",
      "type": "verify",
      "agent": "lead",
      "requires": ["claim"],
      "after": ["report"]
    }
  ]
}
```

| Node type                | Fields and effect                                                                                                  |
| ------------------------ | ------------------------------------------------------------------------------------------------------------------ |
| `llm`                    | `tokens` adds input once; `output` must fit agent reserve; consumes provider admission and cost                    |
| `tool`                   | `tokens`, `evidence`, `duration`, `readOnly`, `memoKey`, `version`, `failures`; models a result and its artifact   |
| `message`                | `to`, `tokens`, `mode`: `brief`, `summary`, or `full`; transfers locators and consumes recipient context           |
| `user`, `load`, `memory` | Append `tokens`; user constraints are pinned; memory is an unverified lead                                         |
| `cache`                  | `operation`: `evict` clears caches, `prefix` changes this agent's prefix identity                                  |
| `world`                  | Increments the global source revision and invalidates prior verification and memoization                           |
| `verify`                 | `requires` lists facts that must survive in referenced primary artifacts                                           |
| `checkpoint`             | Waits for a quiescent boundary and saves simulated session state                                                   |
| `action`, `ack`          | Action uses its task ID as journal key; `approved: false` pauses; acknowledgement updates dependent action records |
| `wait`                   | Consumes `duration` on this agent without holding a provider slot                                                  |

Defaults and numerical limits live in [schema.mjs](src/schema.mjs). The engine is usable without the UI:

```js
import { Simulator } from './src/engine.mjs';
import { scenario } from './src/scenarios.mjs';
const run = new Simulator(scenario('swarm', { workers: 4, rounds: 3 })).run();
console.log(run.status, run.metrics, run.findings);
```

## Check the model against evidence

```sh
node --test tests/*.test.mjs
```

Browser checks require Playwright and installed Google Chrome. Run `node tests/browser.mjs`; `PLAYWRIGHT_MODULE` can point to an existing Playwright installation. The check opens the built standalone page, exercises every preset, fault controls, JSON input, A/B and export, and checks four viewport widths.

The optional source probe requires Bun and a checkout of `can1357/oh-my-pi` at commit `2e32ac5a8b436274a2b70de6c239714cc57a391b`:

```sh
OMP_ROOT=/path/to/oh-my-pi bun test tests/omp-source.test.ts
```

It imports unmodified `CostGate` and `OutputSink` modules, mocking settings and ASCII presentation helpers. It compares their observations to this engine and writes a report under the repository's ignored `.octocode/tmp/agentic-simulator/`. [Recorded observations](fixtures/omp-source-probes.json) include source hashes and the scope of the comparison.

The probes reproduce postpaid overshoot ($1 cap, two $0.75 requests, $1.50 spent), middle-evidence loss in capped artifacts, zero-as-unlimited capture, and capture failure. OMP documents in-flight cost overshoot; these observations do **not** establish novel upstream defects. The fixture maps ASCII bytes to abstract retention units only, not real tokenizer counts.

## Limits and unknowns

This is an engineering hypothesis lab, not an LLM or provider emulator. It does not infer attention, answer accuracy or actual tokenization; reasoning-token usage is declared, not predicted. It does not reproduce provider-specific cache serialization, provider-exact storage fees or native compaction payloads. The supplied cheat sheet's vendor claims and percentage improvements are not assumed true here.

The model accepts finite declared DAGs, not arbitrary dynamic agent programs. It serializes work within each agent and supports pre-effect failures or unknown mutation outcomes that halt; it does not model remote mutation reconciliation, real subprocess draining, real sandbox enforcement, artifact ACLs, tool-call protocol signatures, durable disk checkpoints, semantic memory retrieval or distributed blackboard writes. Cancellation is instantaneous in virtual time and conservatively bills declared outstanding output. Cache availability and TTL origin are independent controls; their defaults use response completion. Prefix equality uses declared block identity, not actual serialized bytes. Handoff summaries assume a declared size; only the `summary` pressure policy performs a charged summary request.

Keep modeled findings separate from source observations. To claim a production issue, reproduce it in the relevant runtime with a pinned revision, real payload accounting and an independent outcome check. See the [RFC](RFC.md) for decisions and extension criteria.

## Compose reusable modules

Use `composeFlow` from `./src/flows.mjs` to connect small graphs. Local task IDs are namespaced; agent and evidence identifiers remain shared intentionally. Explicit links connect module endpoints and are checked for missing nodes and cycles.

```js
import { composeFlow } from './src/flows.mjs';
const flow = composeFlow({
  name: 'Collect and verify',
  agents: [{ id: 'researcher' }],
  modules: [
    {
      id: 'collect',
      nodes: [
        {
          id: 'read',
          type: 'tool',
          agent: 'researcher',
          tokens: 500,
          evidence: ['claim'],
        },
      ],
    },
    {
      id: 'verify',
      nodes: [
        {
          id: 'check',
          type: 'verify',
          agent: 'researcher',
          requires: ['claim'],
        },
      ],
    },
  ],
  links: [
    {
      from: { module: 'collect', task: 'read' },
      to: { module: 'verify', task: 'check' },
    },
  ],
});
```

Use the `review` preset for separate collector and verifier contexts. Set a mutating node's `failureMode` to `unknownOutcome` with a positive `failures` count to test reconciliation refusal; it must not retry automatically. Model embeddings or memory formation with explicit priced operations or `llm` nodes rather than attributing intelligence to the store.

## Run a reproducible report

```sh
node tools/evaluate.mjs examples/research-modules.json --suite --sweep
```

This accepts either ordinary flow JSON or module JSON and prints a JSON assessment, cost ledger, failure suite and policy candidates. Exit 0 means the modeled baseline completed and selected checks have no review results; exit 1 means an outcome needs review; exit 2 means invalid input or invocation. This is a deterministic regression entry point, not a live-agent evaluator.

## Compare orchestration algorithms

Use **Experiments → Compare orchestration** with a fixed item count, payload size and model assumptions. The seven strategies preserve the same item evidence and output requirements: one actor, coordinator/workers, peer exchange, separate verification, hierarchical teams, an explicit handoff pipeline and an online worker pool. Planning, handoffs and peer-review calls are explicit overhead. Invalid model budgets fail validation; no work is silently reduced to fit.

```js
import { compareOrchestrations } from './src/orchestration.mjs';
const candidates = compareOrchestrations({
  workItems: 6,
  workers: 3,
  toolTokens: 2000,
});
console.table(
  candidates.map(({ name, status, cost, time, frontier }) => ({
    name,
    status,
    cost,
    time,
    frontier,
  }))
);
```

A frontier candidate is not dominated on modeled cost and time among equally completed runs. It is not proof of better answers. Calibrate prices, token sizes, timings and acceptance against real traces before choosing a production strategy. The [workflow catalog](WORKFLOWS.md) maps all ten execution patterns from `octocode-workflows`, with partial coverage labeled.

## Model and effort assumptions

Each agent has `model`, `effort`, `reasoningTokens`, `reasoningRetention`, `window`, `reserve`, and optional `profile` overrides for input/cached/output/reasoning prices, latency and output speed. Blank profile fields in the editor inherit the global policy. Effort is a label: it does not fabricate quality, speed or reasoning tokens. Ordinary visible output plus reasoning must fit the agent's output reserve. Paid compaction separately checks its explicit summary output plus reasoning against the summarizer's window.

Billed input is cumulative across requests; the working window contains only the active blocks for one agent. Cache hits discount billing without removing input from that window. Reasoning is billed at its declared rate, but only the declared retained fraction becomes a later context block. Cache lineage is conservatively separated by scope, model and effort; actual provider behavior needs calibration.

## Permissions and hooks

The **Permissions & hooks** view edits agent grants and tests external-data admission. Nodes declare `source: internal | external`, `dataClass: public | private` and an optional `operation`. Semantic grants cannot be weakened by that operation label. Tools, actions and memory operations check grants; cross-scope handoffs require egress. External-origin context and private data sent to an external model have separate policy gates. These labels are supplied by the experiment, not detected from real text.

Hooks run at `beforeTool`, `afterTool`, `beforeModel` or `beforeHandoff`. Decisions are allow, deny, symbolic redaction or injected error; error policy is explicitly fail-open or fail-closed. Observer hooks record decisions without enforcing them. Hook fees are separate; queued requests do not repeatedly pay for an unchanged transform. Redaction removes matching evidence references as well as data labels, so it cannot manufacture proof. Post-effect denial cannot undo a write.

These are deterministic, synchronous simulated hooks. There is no arbitrary hook execution, real network sandbox, argument-bound approval token, asynchronous-hook scheduler or provider-specific hook emulation. Represent an actual model-based reviewer as an explicit agent/model node so its context, tokens and latency are counted.

## Memory and cache layers

The layer inspector separates working context, provider prompt cache, tool memo, stored memory, artifacts and checkpoints. Evicting one does not silently erase all the others. `resumeCache: cold | retain` selects whether provider entries survive a simulated crash; TTL and current permissions still apply. Tool memo is discarded, while stored memory and artifacts survive within the simulation. Page reload resets everything.

Memory nodes use `memoryScope: shared | agent` (default shared). Shared records are visible within the same agent scope; agent-local records additionally include owner identity in the lookup key. Records expose visibility, owner, version, source revision and freshness. `expectedMemoryVersion` on a write is an optimistic precondition: zero means create-only. A competing stale write is refused but its attempted backend operation is still billed. Unguarded overwrites produce findings. Neither shared nor local memory is primary evidence by itself.

## Research coverage and scheduling

See [the complete question matrix](QUESTIONS.md) for executable experiments and the limits of each claim. **Run robustness campaign** compares candidates across six workload conditions and retains failed outcomes in its report. The same experiment is available through `node tools/research.mjs` or the `./research` export.

The generator accepts up to 1,000 workers/items, `teamSize`, `batchSize`, `itemDurations`, `itemFailures` and static `assignment: roundRobin | leastLoaded`. Estimated load uses declared model and tool durations. `policies.scheduler: fifo | criticalPath` selects ready-task priority; critical-path estimates exclude unknown queue, cache and compaction effects.

The `pool` strategy assigns work at runtime. `policies.dispatcher: firstAvailable | leastContext` chooses an idle worker. Custom pool model nodes declare `agentPool` and `poolRelease`; their directly dependent tool declares `agentFrom`. The pair keeps its selected owner through retries and checkpoint recovery. This is bounded online dispatch over declared work, not arbitrary dynamic task generation.

Above 32 agents, context history stores occupancy changes instead of repeated snapshots of every agent. Trace export labels this as `contextSampling: changes`; consumers must carry forward each agent's latest value. The UI pages large agent/task views without discarding underlying run state.
