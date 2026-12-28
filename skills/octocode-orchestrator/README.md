# Octocode Orchestrator

Keep one multi-agent task under control. The agent turns your goal into a single plan where every piece has one owner, its inputs and outputs, and an acceptance check. It then releases only the work that is ready, checks what workers report against real artifacts, and resumes stalled or lost work from a saved checkpoint.

The agent owns the user-facing result and the integration. It uses only the delegation capabilities your host already allows: this skill grants no permission to spawn agents, contact peers or change external systems. When delegation is unavailable, the agent does the work itself and says which independent check is missing.

The agent follows [SKILL.md](SKILL.md). This page covers setup, configuration, what you get and where it is saved.

## When to use it

- "Coordinate these three workers on the migration and tell me what is blocked."
- "Check which tasks in the plan are ready to start and who owns each."
- "A worker stalled halfway; recover the task and continue from the plan."
- "Save a checkpoint so the next session can pick this work up."

To choose or define the stages of a process, use `octocode-workflows`. To send a message to another agent system, use `octocode-messages-proxy`. To design one agent's prompts and context, use `octocode-agentic`. For a repository question, use `octocode-research`.

## Install

```sh
npx -y @octocodeai/octocode-mcp skill install octocode-orchestrator --platform codex --project-dir .
```

- `--platform` accepts `pi`, `cursor`, `claude`, `codex`, `opencode`, `copilot`, `gemini` or `all`.
- `--global` installs for every project, and `--dry-run` previews the install.
- More: [skills overview](https://github.com/bgauryy/octocode/blob/main/skills/README.md) and [CLI guide](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_CLI.md).

The skill is marked `excluded-hosts: octocode-code` in its metadata.

## Requirements

| Need | Required | Notes |
|---|---|---|
| Node.js | Yes | Runs `scripts/dep-graph.mjs`. |
| Existing agents or workers | No | The skill works alone; without delegation the agent performs the work directly. |
| Neighbor skills | No | `octocode-workflows`, `octocode-agentic`, `octocode-research`, `octocode-messages-proxy`, or `octocode-orchestrator-local-worker` (not shipped with this skill) are used only when installed and needed. |
| Octocode MCP or CLI, GitHub sign-in, API keys | No | The skill and its script use none of them. |

## Configuration

This skill has no settings of its own and reads no environment variables or keys; it uses Octocode's [configuration](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md) only through the host.

Its one choice of location is the working folder:

| Setting | What it does | Default |
|---|---|---|
| Run folder | Holds `plan.json` and `checkpoint.json` for one run. | `<project>/.octocode/tmp/octocode-orchestrator/<run>/` |
| `--plan <plan.json>` | Plan file that `dep-graph.mjs` analyzes. | Required |
| `--validate-checkpoint <checkpoint.json>` | Checkpoint file to validate. | None |
| `--changed <task-or-artifact>` | Repeatable; marks a changed input so downstream results show as `stale`. | None |

## What you get

The answer leads with the outcome, then decisive evidence, changed artifacts and remaining work. It separates verified completion, partial work and a blocker; a blocker names the missing prerequisite and its owner. On handoff it keeps current assignments, handles, unknown effects and the next safe action. The agent stops workers it started or hands them over.

`dep-graph.mjs --plan` prints which tasks are `ready`, `waiting`, `failed`, `neverReady` or `stale`, and reports cycles, missing producers and writer conflicts. Task statuses are `pending`, `running`, `reported`, `accepted`, `failed`, `blocked` and `cancelled`; only an accepted producer makes its output available.

### Where files go

| Path | Contents |
|---|---|
| `<project>/.octocode/tmp/octocode-orchestrator/<run>/plan.json` | The tracker: tasks with owner, inputs, output, scope and status. Safe to delete after the run. |
| `<project>/.octocode/tmp/octocode-orchestrator/<run>/checkpoint.json` | Goal, acceptance, plan, handles, evidence, unresolved effects and next actions, written before handoff or compaction when the host has no task store. |

## Scripts

The agent runs this, and you can run it yourself. It takes `--help`.

| Script | Purpose |
|---|---|
| `dep-graph.mjs` | Checks a plan for cycles, missing producers and writer conflicts, lists ready work, and validates a checkpoint. Reads files only. |

Exit codes: 0 means no cycle, missing producer, writer conflict or never-ready task; 1 means at least one of those; 2 means invalid input.

## Troubleshooting

| You see | Fix |
|---|---|
| Exit 1 with `cycles` | Tasks wait on each other; break the loop by supplying one input or splitting a task. |
| `missingProducers` | An input has no producing task. Add the producer or list the artifact under `available`. |
| `writerConflicts` | Two tasks by different owners write the same artifact or overlapping scope. Serialize them or narrow a scope. |
| `neverReady` | The cause is a cycle, a missing producer or a cancelled producer; `via` shows the chain. |
| `stale` after `--changed` | Those downstream results used the changed input; redo or recheck them. |
| Exit 2, `ok: false` | Unreadable JSON, a duplicate or unknown task id, or an unknown status. Fix the file. |
| Checkpoint `errors` | A running or reported task needs a handle, and an accepted task needs current evidence and no unknown effect upstream. |

More: [dependency graph](references/dependency-graph.md) and [recovery](references/recovery.md).

## Learn more

- [SKILL.md](SKILL.md): the steps the agent follows.
- [dependency graph](references/dependency-graph.md), [loops](references/loops.md), [recovery](references/recovery.md), [evidence rules](references/evidence.md), [protocol catalog](references/protocol-catalog.md), [research notes](references/research.md), [behavioral checks](references/checks.md).
- [Octocode documentation](https://github.com/bgauryy/octocode/blob/main/docs/README.md).
