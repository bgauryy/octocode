# Harness calibration

Use this checklist when comparing simulator assumptions with a local agent harness. The simulator is not the harness: preserve separate measured and modeled results.

## Recorded request traces

Inspect Octocode agentic-testkit `Trace.toJSON()` output with `inspectHarnessTrace` from `packages/octocode-agentic-simulator/src/trace-import.mjs`. Keep the trace's ordered `messages[]` intact. The inspector scopes `tool_calls[].id` and `tool_call_id` by `(span, agent)`, flags duplicates and results without a preceding call, groups context by `(span, agent)`, and reports provider-observed, testkit-estimated and unknown usage separately. JSON bytes, message counts and estimated usage are not actual tokens. Keep `{data.inferred:true}` lineage or compaction events separate from explicit harness events. Do not include raw message bodies in reports; they can contain prompts, code, paths, tool arguments or credentials.

## Multiple teams and team leads

Compare a flat coordinator with a bounded hierarchy while holding workers, evidence obligations, tools and retry policy constant. Test realistic and deliberately small lead windows; include uneven task durations, late or failed messages, retries, context pressure and final synthesis. Report peak context per lead, total input, virtual time, cost, retries and verified declarations. A hierarchy can reduce one lead's context while increasing relay traffic and total work. It is not universally better. Expand only bounded loops into explicit tasks; a static DAG cannot discover dynamic spawns, unplanned messages or semantically bad summaries.

For background services, add independent cron/webhook arrivals and burst tests alongside completion-paced worker loops. Compare polling, per-message wake, batching and idle notifications only when the runtime model distinguishes persist → offered → context-seen → terminal work → accepted result. Inject busy/offline workers, duplicate deliveries, lost acknowledgements after commit, lease expiry, restart and cancellation during effects. The current finite-DAG engine does not model these mailbox and drain transitions; record results as unmodeled until an event-queue or real-runtime test represents them.

## Compaction and recovery

Treat compaction as a measured runtime transition. Record what history changed, its byte/token units, which tool boundaries and recovery/edit context survived, whether the summary was stale, and whether it was reused. Testkit compaction can be inferred from message-history lengths; those counts are not tokens. Pi-style tool-payload pruning and Octocode's production inbox/early-summary policies need separate runtime probes before claiming equivalence. Compare message delivery and acknowledgement separately from model context: inbox batching, late delivery, retries and recipient context acknowledgement are transport behavior, not token accounting.

## Local reference boundaries

- Installed Pi's agent loop can resolve parallel tool calls out of completion order while preserving declared-order results in the next request. A truncated tool call may produce lifecycle events and error results without executing the tool.
- Octocode agentic-testkit's in-process runner is useful for request arrays, token/byte estimates and compaction probes, but its children run sequentially. It cannot prove production swarm parallelism.
- Octocode's production team inbox and Rust host-turn scheduler must be probed separately for batching, delivery retries, acknowledgement, concurrency and compaction behavior.
- Identify the actual harness before applying these conclusions. “PyHarness” was not found locally; Pi was treated as the likely reference based on the installed Pi coding agent.
