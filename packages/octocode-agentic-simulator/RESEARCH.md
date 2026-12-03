# Designing experiments for agent harnesses

This workbench is an offline test model for teams building coding and research agents. It is not a replica of Codex, Claude Code or Cursor internals. The recommendations below combine primary engineering documentation with explicitly labeled design inferences. Sources were checked on December 2, 2026.

## Define what success means before comparing cost

Keep the same task graph, tool payloads, required evidence and output ceilings. Change one policy first. Require completed tasks, current primary evidence and drained operations before comparing cost and virtual latency. A cheaper blocked run is not a successful optimization. No model-intelligence score is inferred from agent count or context size.

The policy sweep compares eleven configurations against the same graph. The cost/time frontier contains completed, evidence-satisfying runs that are not strictly worse on both measures. It is a Pareto frontier for this input, not a universal recommendation. If there are no declared evidence obligations, completion says nothing about answer grounding.

## What engineering teams can test

These are proposed uses, not statements about the vendors' private development tools.

| Harness concern                          | Experiment                                                                                                                                | Evidence and limitation                                                                                                                                                                                                                                                                                                   |
| ---------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Codex-style environment and verification | Selective instruction loading; unavailable tool or failed check; trace the first divergent intermediate step                              | [OpenAI harness engineering](https://openai.com/index/harness-engineering/) describes mechanical boundaries and navigable knowledge; [agent evaluations](https://developers.openai.com/api/docs/guides/agent-evals) recommends repeatable workflow evaluation. This simulator has synthetic facts, not code-test graders. |
| Claude-style context and caching         | Cache floor, write premium, prefix edits, cold fan-out, first-token warming, TTL origin, cached-token rate weighting                      | [Claude caching](https://platform.claude.com/docs/en/build-with-claude/prompt-caching) distinguishes these mechanisms. Independent controls are provided; choosing them does not emulate every Claude payload or billing detail.                                                                                          |
| Cursor-style long-running coordination   | Flat peers versus coordinator/workers, slow tools, duplicate reads, independent verification, stale results and unknown mutation outcomes | [Cursor's scaling report](https://cursor.com/blog/scaling-agents) describes coordination and ownership failures. The lab models bounded dependencies and permits; real locks, leases, merge conflicts and live planners remain outside scope.                                                                             |
| Research agents                          | Collect primary locators in workers; pass them to a separate verifier; gate synthesis on recovered facts                                  | [Anthropic's multi-agent report](https://www.anthropic.com/research/multi-agent-research-system) describes benefits for parallel research and challenges with tightly coupled work. Its reported performance is not a constant in this model.                                                                             |

## Agentic areas and falsifiable hypotheses

| Area             | Hypothesis to challenge                               | Reproduction and deciding observation                                                                                                                                                                                              |
| ---------------- | ----------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Context          | Smaller context always improves a harness             | Switch raw results to offload, masking or paid summaries. Check required facts and summary-request capacity, not occupancy alone. Semantic summary quality remains unknown.                                                        |
| Cache            | More cached tokens always means lower cost            | Give a one-use prefix a write premium. Compare total model cost with cache off. Inspect cache-write cost as a subset of model cost, not an extra charge.                                                                           |
| Cache timing     | Siblings can reuse a prefix immediately               | Compare simultaneous fan-out, completion warming and first-token warming. Then expire the prefix during a long generation.                                                                                                         |
| Memory           | Memory reads are free, or universally have an API fee | Separate backend fixed fees, per-million-unit retrieval/write processing and later model-input cost. Zero marginal backend fees are valid. Every enabled modeled operation is accounted for, including misses and failed attempts. |
| Memory freshness | A remembered claim is verified evidence               | Read before a write completes, after TTL, across scopes and after source drift. Stored memory never satisfies a primary-evidence gate by itself.                                                                                   |
| Swarm            | More parallelism always helps                         | Sweep provider/tool slots on a fixed graph. Inspect handoff tokens, coordinator load and elapsed time. Changing template worker count changes work volume; it is not an equal-work comparison.                                     |
| Tools            | A retry is always safe                                | Exhaust read retries; then inject `unknownOutcome` on a mutation. The latter halts for reconciliation. Model-side safety is not proof of real idempotency.                                                                         |
| Continuation     | A checkpoint guarantees valid completion              | Change source revision after checkpoint, crash and resume. Reconcile committed actions and invalidate stale verification. Real persistence and provider payload compatibility need integration tests.                              |
| Completion       | All nodes finished means the task is correct          | Invalidate evidence after a successful check. The run must block rather than report verified completion.                                                                                                                           |

## Source-backed corrections

[Claude's cache documentation](https://platform.claude.com/docs/en/build-with-claude/prompt-caching) describes availability at the first response and TTL from request start; cached-token rate accounting differs from uncached input. The simulator's original completion-based warming and full cached-TPM weight were assumptions, not universal laws. They remain selectable alongside alternatives. Exact serialization, cache routing, breakpoints and provider quotas still need real traces.

[Claude's memory tool](https://platform.claude.com/docs/en/agents-and-tools/tool-use/memory-tool) delegates storage operations to the application. A fixed backend fee is therefore a workload input, not a vendor fact. Model requests after recall pay for the included context through the regular model ledger. Optional embedding or consolidation work can appear as separately priced processing or explicit model nodes; hidden "free memory intelligence" is not assumed.

[LangGraph's memory guide](https://docs.langchain.com/oss/javascript/concepts/memory) distinguishes writes on the response path from background work. In this lab, put a write on another agent with explicit dependencies to model overlap; the engine still waits for the graph to drain. Background work has not disappeared merely because another agent answered first.

[Anthropic's context-engineering discussion](https://www.anthropic.com/research/effective-context-engineering-for-ai-agents) warns about loss during compaction. Configurable retention here is synthetic. It does not measure whether a real summary preserved nuanced constraints. Pin a real transcript and verify obligations independently before using any retention assumption in a production decision.

## Dated modeled observations

The following are deterministic outputs of the package defaults on December 2, 2026, not provider measurements:

| Experiment                                     | Completed evidence                                     | Model result                                                                   |
| ---------------------------------------------- | ------------------------------------------------------ | ------------------------------------------------------------------------------ |
| Research baseline → shared compatible prefixes | Same six required facts                                | $0.107451 → $0.093681; both 23.2 virtual seconds                               |
| Cold fan-out → shared warm barrier             | Same six required facts                                | $0.107451 → $0.098271; 23.2 → 25.8 virtual seconds: lower cost, higher latency |
| Memory lifecycle                               | One refreshed primary fact; one hit and one stale miss | $0.026260 total = $0.025860 model + $0.000400 backend operations               |

Reproduce with `sweep(scenario('research'))`, `sweep(scenario('stampede'))`, and `new Simulator(scenario('memory')).run()`. No confidence interval is appropriate for these deterministic calculations. Real model outcomes require repeated independent trials.

## Real-runtime validation boundary

The recorded OMP probes import two pinned original modules and check only cost admission and artifact capture. The browser and engine tests check this simulator's implementation. Neither validates retrieval precision, actual answer quality, adversarial security or production performance.

To evaluate a real harness: record its workload and observed model/tool events, map them to a declared graph, calibrate units and prices, reproduce one known failure, and compare intermediate transitions as well as final outcomes. There is no automatic vendor trace importer yet. Keep unknown fields and omitted work visible rather than silently inventing values.

## Correctness audit

The suite includes 240 seeded, varied graphs spanning cache timing and TTL policies, memory operations, read-only and mutating tools, handoffs, context pressure, retries and rate admission. At every scheduling step it checks monotonic virtual time, reserved-budget bounds, provider/tool permits and eventual termination. Completed requests must fit their declared windows; cost events must reconcile to model, memory and tool totals. Seeds are fixed so failures can be reproduced.

Independent adversarial review also produced regression cases for useless warm barriers, summaries incorrectly acting as cache warmers, delayed steering, compaction eligibility changing while a request waits, empty tool output claiming evidence, and invalid local module IDs. These were defects in this simulator, not findings about the upstream providers. The checks demonstrate the declared invariants on these cases; they are not an exhaustive proof of every possible graph or real harness.

## Permission and hook evidence

[Claude Code hook documentation](https://code.claude.com/docs/en/hooks) distinguishes pre-tool prevention from post-tool feedback or output replacement. Post hooks cannot undo completed effects, and asynchronous observers are not blocking permission gates. Error handling depends on the configured hook and event. The simulator deliberately uses its own explicit synchronous phase/decision contract; it is not a drop-in emulation of Claude hooks.

[Claude permissions](https://code.claude.com/docs/en/permissions) distinguishes permission rules from OS/network isolation and preserves deny precedence. The simulator checks semantic operation grants before hook allowances. Its labels and scopes are fixture inputs, not a real sandbox or a data-classification system.

[OpenAI guardrails and human review](https://developers.openai.com/api/docs/guides/agents/guardrails-approvals) treats external and agent-supplied content as untrusted and recommends checks at consequential boundaries. Real approvals need to bind to the proposed action. This model tests data provenance, handoff gates and current authority on resume; exact argument-bound approval tokens and revocation of already-sent operations are not modeled.

## Selecting a supervisor method

Use the four-strategy comparison to reject configurations that are more expensive and slower for the same declared outcome. Then run the failure suite and inspect context peaks, communication tokens, permission denials and memory conflicts. A topology that looks cheap only because it skipped a required check is ineligible.

For separable research, compare parallel evidence lanes against one actor. For consequential decisions, test a separate verifier supplied with primary locators. For shared writes, use version preconditions or one declared writer; peer consensus is not a substitute for write ownership. If peer exchange has no measured acceptance benefit in the target workload, its modeled overhead has no compensating quality benefit. These are falsifiable starting hypotheses, not a universal ranking of supervisor algorithms.

Model/effort comparisons preserve declared work. Prices, reasoning tokens, retention and throughput are inputs. The simulator cannot determine whether a cheaper model actually solves a task; use a stable real-runtime acceptance oracle and repeated trials to establish that before trusting a cost frontier.
