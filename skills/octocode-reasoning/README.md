# Octocode Reasoning

Use [this skill](SKILL.md) to test whether a conclusion follows from given facts, find a counterexample or break a problem into checkable tasks.

## Examples

| Ask | Expect |
|---|---|
| “Every failed job triggers an alert. Does an alert prove a job failed?” | No. Another event might also trigger an alert. The reverse implication needs its own evidence. |
| “Split a data migration between two engineers.” | Deliverables, dependencies, parallel work and a check on the combined result. |
| “Does passing these three cases prove the invariant?” | A proof, a reachable counterexample or the missing condition. |
| “If we reward ticket closures, will users get help faster?” | A way the metric can mislead, the conditions that matter and a test for the proposed change. |

The answer appears in the conversation unless you request another format or location. You can ask for a formal proof, a worked counterexample or a plain-language plan.

## How to check a decision

Suppose a comparison tool approves a run only if the new run passes and preserves the original evidence. A test where the old run passes and the new one fails catches a swapped flag. A second test where both fail catches a different mistake, approving every result when the baseline was bad. Check the approval and lost evidence directly so an unrelated metadata field can change harmlessly.

For a disputed decision, ask for [independent checks](references/council.md) of the premises, the inference and a concrete test case.

## Install

From the project root, for a release containing the skill, run

```sh
npx -y @octocodeai/octocode-mcp skill install octocode-reasoning --platform codex --project-dir .
```

Use `--global` for all projects or `octocode-mcp skill install --help` for other platforms. See the [skills guide](https://github.com/bgauryy/octocode/blob/main/skills/README.md).

## Requirements and settings

No keys, external services or host configuration are required. The skill can use available search, code navigation and calculation tools to check facts.

## Resume a decision

Ask “Save the rollout decision” or “Resume rollout and check which evidence still holds.” The [checkpoint guide](references/memory.md) covers storage, commands and recovery. Saved decisions are local plain text. Keep sensitive data out and check the project's ignore rules.

## Troubleshooting

- If the agent starts implementing a design, specify “plan only” and the acceptance criteria you want.
- If a conclusion depends on an unstated assumption, ask for the smallest example that would change it.
- For conflicting sources, use `octocode-critical-inquiry`. For a controlled experiment, use `octocode-hypothesis`. For runtime failures, implementation or coordinated execution, see `octocode-debugging`, `octocode-engineer` or `octocode-workflows`.
