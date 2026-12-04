---
name: octocode-agentic-simulator
description: "Use Octocode's offline agentic simulator to model and validate workflows, stress-test scale and failures, and interpret results without confusing simulation with real harness correctness."
---

# Octocode Agentic Simulator

Use this skill to model, validate, compare, or improve flows with `packages/octocode-agentic-simulator` when the Octocode repository is available. For example, check whether a workflow is representable or how declared costs, failures, and scale affect it.

## Establish the question

State the workflow decision and acceptance condition. Separate real-harness measurements from assumptions. Inspect the package README and schema for defaults, supported fields, and limits; if the package is absent, say so rather than inventing its API.

Choose the smallest useful model:

- Use a built-in scenario for a known boundary such as retries, evidence loss, overflow, cache stampede, budget admission, or recovery.
- Use `orchestrationFlow` / the comparison UI for the supported fixed-work topologies.
- Use custom versioned JSON for a finite DAG, or `composeFlow` for reusable subgraphs. Keep each task's agent, dependencies, earliest arrival, declared inputs, costs, and evidence obligations explicit.
- For dynamic behavior, expand a bounded schedule into tasks only when the expansion preserves the behavior being evaluated. Otherwise mark it unsupported.
- For swarms or autonomous/background workers, map arrival, persistence, wake, context delivery, work completion, acknowledgement, cancellation, drain and acceptance separately. If the selected model collapses any of these states, do not use it to rank wake, retry or recovery policies.

## Configure and validate

Set the values that decide the question: agents and grants; model/profile and output reserves; task payloads and durations; failure counts and retry policy; cache scope/TTL; tool/provider concurrency; RPM/TPM; budget mode; context windows; and stop limits. Declare permissions explicitly when permission behavior matters. Do not treat omitted defaults as a production security policy. For `verify` nodes, declare `reportTokens` when the simulated verification report consumes context; verified fact count is symbolic evidence, not model-written summary length.

Validate at the flow boundary before interpreting a run. Exercise the normal path and the risky path with one changed assumption at a time. For a claimed improvement, hold required work and evidence obligations constant, include failures in the report, and reject a lower-cost run that did not complete the same obligations. Keep virtual milliseconds, abstract tokens, bytes, and dollars distinct; do not convert them into production latency, tokenizer counts, or cost without calibration.

## Verify without overclaiming

Use `Simulator` or the UI to inspect task states, findings, context, events, spans, evidence, and the cost ledger. Use `tools/evaluate.mjs` for a reproducible flow assessment and selected fault checks; use `tools/research.mjs` for the deterministic robustness campaign. A check passes only for its declared model condition.

For recorded Octocode requests, use `inspectHarnessTrace` from `src/trace-import.mjs`; keep observed, estimated and unknown usage distinct. Trace inspection checks tool IDs within span/agent scope and request order, but it does not replay actual provider messages through the simulator. For team hierarchies, autonomous delivery and compaction, use the source-calibration checklist in [harness calibration](references/harness-calibration.md).

For broad-scale questions, test a representative size and the configured boundary, plus one over-limit rejection. Include skewed work, failures, exhausted budgets, context pressure, and recovery when those can change the conclusion. Record agent/task counts, virtual time, events, occupancy samples, verified declarations, status, and findings. A scale pass establishes bounded simulator behavior for that graph, not real provider or host capacity.

## Run it

From `packages/octocode-agentic-simulator`:

```sh
node tools/build.mjs
node tools/serve.mjs
node --test tests/*.test.mjs
node tools/evaluate.mjs examples/research-modules.json --suite --sweep
node tools/research.mjs
```

Use the browser lab for interactive flow editing, trace inspection, comparison, and export. The standalone page is an editor for the same declarative model; it is not a live agent harness. Run only the checks needed for the claim, and report omitted checks.

When a run reveals a gap, classify it as a model defect, unmodeled real behavior, or invalid assumption. Prefer reusable state transitions or acceptance invariants over preset-specific exceptions. For a simulator change, add a failing reproducer, update package docs, and rerun focused and affected package checks. Use a code-review/roast workflow separately when reviewing code. Report the decision, flow, assumptions, results, checks, real-runtime validation status, and unsupported behavior that could change the conclusion.
