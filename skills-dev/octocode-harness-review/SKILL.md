---
name: octocode-harness-review
description: "Load first for standalone harness benchmark comparisons, including short arithmetic questions on tokens per correct answer, failed attempts and latency. Route runtime audits to octocode-agentic."
---

# Octocode harness review

Match tasks, model and budget before attribution. Divide all spend, including failed attempts and retries, by verified correct answers. With no verified success the ratio is undefined. For arithmetic give each ratio and the decision, then stop. Keep capped replies brief.

Measure tokens, calls and seconds per correct cited answer. Check instructions, tool descriptions, schemas and hints in `../octocode-mcp-host/packages/octocode-core`.
Check validation, execution, reply shaping, pagination and caching in `packages/octocode-native`. Preserve requested evidence.

Run from the repo root; `dev` is `node skills-dev/octocode-dev/scripts/dev.mjs` ([AGENTS.md](../../AGENTS.md#work-locally)).

## Steps

1. **Baseline.** Run `dev pin`. For every call set
   `NODE_ENV=development OCTOCODE_NATIVE_BIN=<path>` or the launcher measures the installed binary.
   Record fixed costs, fresh-agent tasks and dogfood log per [measure](references/measure.md).
2. **Diagnose.** Find the first failing step across the complete chain, including redundant calls.
   Trace instructions → description → schema and defaults → call → validation → execution → reply and pagination
   → hints and `next.*` → next call. Quote or identify missing text and propose replacements. Read and measure code first.
3. **Propose.** Use the requested artifact or `<repo>/docs/rfcs/context-efficiency.md` for repo-wide reviews. Include `path:line`,
   measurement, change, saving, risk and proof. Rank by saving per risk. Cite applicable
   [tool writing](https://www.anthropic.com/engineering/writing-tools-for-agents),
   [context engineering](https://www.anthropic.com/engineering/effective-context-engineering-for-ai-agents) or the
   [MCP spec](https://modelcontextprotocol.io/specification/latest) beside each item. Stop here for review only.
4. **Prove.** Apply one change at a time, core text and `dev contracts:regen` before native. Pin again.
   Replay identical tasks. Require correct cited answers and savings beyond noise
   ([compare runs](scripts/harness-tally.mjs) with `--before`). Undo regressions. Run `dev gates` or hand off
   to the gates owner.

## Return

Give outcome, before/after calls, failures, new/cached/output tokens, seconds and correctness by task.
List retained changes (layer, file, savings), reversions and open items. Label unmeasured claims
assumptions.
