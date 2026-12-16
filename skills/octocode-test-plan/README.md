# Octocode Test Plan

Ask your agent for a written test plan for a feature, change or fix. You get risk-ranked cases with setup, expected results and pass criteria, written so an executor can run them from the plan file and the repository alone.

The agent works in steps:

1. Identifies the target, revision and who or what will execute the plan.
2. Maps entry, validation, state, output and consumers, and pins commands from manifests, CI or docs.
3. Ranks risks (`P0` must pass to ship, `P1` should pass, `P2` adds confidence) and picks the cheapest test level that observes each.
4. Writes the plan and runs `plan-check.mjs` on it.

It plans only: it does not run the cases or edit tests unless you ask separately.

The agent follows [SKILL.md](SKILL.md). This page covers setup, configuration, what you get and where it is saved.

## When to use it

- "Write a test plan for the new checkout flow."
- "Give QA a plan to verify this bug fix, including the regression boundaries."
- "What should we test before shipping this migration?"
- "Plan tests for this PR that another agent can execute."

For a failure that needs reproducing first, use `octocode-debugging`. For a merge verdict, use `octocode-pr-review`.

## Install

```sh
npx -y @octocodeai/octocode-mcp skill install octocode-test-plan --platform codex --project-dir .
```

- `--platform` accepts `pi`, `cursor`, `claude`, `codex`, `opencode`, `copilot`, `gemini` or `all`.
- `--global` installs for every project, and `--dry-run` previews the install.
- See the [skills overview](https://github.com/bgauryy/octocode/blob/main/skills/README.md) and the [CLI guide](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_CLI.md).

## Requirements

| Need | Required | Notes |
|---|---|---|
| Node.js | Yes | Runs the scripts in `scripts/`. |
| Octocode MCP or CLI | Recommended | The agent exact-reads source and confirms identity with LSP; the Octocode tools do this. |

## Configuration

This skill has no settings of its own; it uses Octocode's [configuration](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md). Its scripts read no environment variables except `CI`, `DISPLAY` and `WAYLAND_DISPLAY`, which `render-report.mjs` checks to decide whether it may open a browser (it stays closed in CI, or on Linux without a display; `--open` asks it to open).

`plan-check.mjs` takes `--results <results.md>` to also check an executor's results table against the plan.

## What you get

The agent leads in chat with readiness, the main risk and blocking gaps, and links the saved plan. The plan has these sections in order: Answer, Scope, Executor contract, Features, Cases, Success criteria, Not tested, Findings (optional), Gaps, Results format. Each case has an ID, priority, Given/When/Then, pass and fail conditions, evidence to capture and cleanup; each `P0` also names a fault under which it fails.

The header `status` is plan readiness, never test results:

| Status | Meaning |
|---|---|
| `Ready` | The plan check passes and every P0 is runnable by the named executor. |
| `Draft` | Named gaps remain, such as unconfirmed commands or unread code. |
| `Blocked` | A missing decision, credential or environment prevents P0 execution. |

### Where files go

| Path | Contents |
|---|---|
| `<project>/.octocode/octocode-test-plan/<date>-<slug>.md` | The plan, always saved. A path you name wins. |
| `<project>/.octocode/tmp/octocode-test-plan/` | Scratch files. Safe to delete. |

To view saved plans as HTML, run `node <skill-folder>/scripts/render-report.mjs <project>/.octocode --open`.

## Scripts

Each takes `--help`.

| Script | Purpose |
|---|---|
| `plan-check.mjs` | Checks a plan: unique case IDs, required case fields, Features rows with a source and cases, orphan cases and a `Discriminates` field on every P0. With `--results`, checks results against the plan. |
| `render-report.mjs` | Renders saved reports as one self-contained HTML page; `--check` validates a report's header and sections; `--manifest` lists saved reports. |
| `residue-scan.mjs` | Finds leftover tool markers, tracking parameters and placeholders in a draft. |

## Troubleshooting

| You see | Fix |
|---|---|
| `plan-check.mjs` exit 1 | Every non-empty list is a failure. Fix it, or list it under Gaps and use `Draft`. |
| `duplicateIds` or `missingFields` | The `{id, field}` entries name the case to fix. |
| `featuresWithoutSource`, `featuresWithoutCases`, `unknownCaseRefs` | Fill the Source, or map the Features row to defined cases or to Not tested. |
| `p0WithoutDiscriminates` | Add a base revision, revert or seeded fault under which the P0 case fails. |
| `structureErrors` | A section, table or column was not found, which hides later checks. Fix the structure first. |
| `plan-check.mjs` exit 2 | Wrong path or arguments, reported as `{"ok":false,"error":{code,message}}`. |

## Learn more

- [SKILL.md](SKILL.md): the steps the agent follows.
- [output.md](output.md): the plan format, status values and plan check.
- [references/](references/): case design, oracles, code-map recipes, executor contract and evidence rules.
- [Octocode documentation](https://github.com/bgauryy/octocode/blob/main/docs/README.md).
