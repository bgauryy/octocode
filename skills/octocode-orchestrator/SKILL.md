---
name: octocode-orchestrator
description: "Coordinate parallel agents, assign ownership, resolve conflicting edits, replace a stalled agent or integrate results."
metadata:
  labels: "parallel agents, assign ownership, conflicting edits, stalled agent"
  related-skills: "octocode-workflows octocode-messages-proxy octocode-agentic"
  excluded-hosts: "octocode-code"
---

# Octocode Orchestrator

Recover the goal, acceptance criteria, authority and active work. For status, inspect current artifacts. For handoff advice propose how to block late writes, recover pending effects, transfer ownership and verify integration. Stop before launching workers.

Reuse existing workers, plans and evidence. Spawning, messaging and external writes require authority. If delegation adds no value or is unavailable, work directly and disclose missing independent checks. Continue independent tasks while resolving blockers.

## Coordinator loop

When considering `assistant_agent`, use `octocode-workflows/references/assistant.md` from the installed `octocode-workflows` skill for triage and briefing before each call. Complete its reflection loop before acting on a result or retrying. If the tool or guide is unavailable, handle that question locally.

1. **Observe.** Verify worker claims against artifacts. For large collections, reuse [`clasify` scout](references/scout.md) results for the same question and revision. Give independent checkers raw inputs first. Track owners, dependencies, acceptance, evidence and actions once. Use the [dependency graph](references/dependency-graph.md) with `plan.json` for automated checks.
2. **Choose.** Act on unmet dependencies. For a plan file run the [validator](scripts/dep-graph.mjs) via `node <skill-folder>/scripts/dep-graph.mjs --plan <plan.json>`. For branches or blockers use [execution graph](references/loops.md#execution-graph), for emerging questions [adaptive research](references/adaptive-research.md), for failed acceptance [evaluate and repair](references/evaluate-repair.md).
3. **Assign.** One owner per task. Specify scope, authority, inputs, output and checks in the [task contract](references/protocol-catalog.md#delegate-and-coordinate). Require sources and verification per claim. Add workers for distinct skills or independent checks. Serialize conflicting writes and shared builds.
4. **Integrate.** Verify [evidence](references/evidence.md), test disagreements, discard stale checks and verify the combined result before handoff.
5. **Recover.** Use [recovery and resume](references/recovery.md) for stalls, uncertain effects, cancellation or context loss. Continue authorized work until checks pass or blocked.

Wait for notifications when idle. Request status for decisions. Respect shared capacity.

## Connected skills and tools

Route only when needed and installed.

| Need | Owner |
|---|---|
| Process design, checkpoint coverage and acceptance criteria | `octocode-workflows` |
| One agent's harness, prompts, context, model routing or host binding | `octocode-agentic` |
| Repository claims | `octocode-research` |
| A domain change | Its domain skill; in Octocode, `octocode-dev` owns builds and gates |
| Relay between separate agent systems | `octocode-messages-proxy`, only with messaging authority |
| Bounded local text/image work | `octocode-orchestrator-local-worker` when installed separately. Keep final verification. |

For the design basis and alternatives, read [research notes](references/research.md). To evaluate this skill, use the [behavioral checks](references/checks.md).

Report the verified outcome, evidence and gaps. Hand off owners, handles, blockers, uncertain effects and next safe action. Stop or transfer owned workers and processes. Preserve other sessions.
