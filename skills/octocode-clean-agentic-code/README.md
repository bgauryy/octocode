# Octocode Clean Agentic Code

Ask your agent to remove dead code, duplicate helpers, debug leftovers and unused agent instructions or config. It removes only what it can prove unused, and it checks that behavior survives each removal.

The agent works in steps:

1. Records your scope, existing edits and a baseline of the affected checks and coverage.
2. Lists literal cleanup candidates with `scan-signals.mjs`.
3. Checks references, public entry points, configuration, dynamic loading and outside consumers for each candidate.
4. Removes proven candidates in reversible batches and defers the uncertain ones with the check that would settle them.
5. Replays the checks and compares them with the baseline.

The agent follows [SKILL.md](SKILL.md). This page covers setup, configuration, what you get and where it is saved.

## When to use it

- "Remove the dead code and unused helpers from `src/`."
- "Clean up the debug prints and commented-out code my agent left in this branch."
- "Find unused dependencies in this package."
- "Trim unused rules from our agent instructions without changing behavior."

For a cleanup that changes how an agent behaves, use `octocode-agentic`. For an unresolved design choice, use `octocode-engineer`. To audit, package or sync an Agent Skill folder, use `octocode-skills`.

## Install

```sh
npx -y @octocodeai/octocode-mcp skill install octocode-clean-agentic-code --platform codex --project-dir .
```

- `--platform` accepts `pi`, `cursor`, `claude`, `codex`, `opencode`, `copilot`, `gemini` or `all`.
- `--global` installs for every project, and `--dry-run` previews the install.
- See the [skills overview](https://github.com/bgauryy/octocode/blob/main/skills/README.md) and the [CLI guide](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_CLI.md).

## Requirements

| Need | Required | Notes |
|---|---|---|
| Node.js | Yes | Runs the scripts in `scripts/`. |
| Octocode MCP or CLI | Yes | The agent uses `lspSearch` references and `localSearch` reads to check consumers. See [OCTOCODE_MCP](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_MCP.md). |
| git | No | In a git work tree, `scan-signals.mjs` reads tracked and untracked-but-not-ignored files, and `--diff <base>` limits it to your change. |
| Your project's test runner | No | Produces the baseline and after-change reports (JUnit XML, TAP, JSON or a list of failing check names) and coverage reports (lcov, istanbul or coverage.py JSON). |

## Configuration

This skill has no settings of its own and reads no keys; it uses Octocode's [configuration](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md).

| Setting | What it does | Default |
|---|---|---|
| `<workspace>/.octocode/tmp/octocode-clean-agentic-code/` | Holds the baseline check and coverage reports. | the repository root, else the current directory |
| `<workspace>/.octocode/octocode-clean-agentic-code/` | Holds saved reports. | same workspace |
| `scan-signals.mjs --diff <base>`, `--signal`, `--category` | Limit the scan to a change, signal names or categories. Run `--list` for the signal table. | whole paths |

## What you get

The agent leads with the outcome (`Done` or `Partial`). It connects each removal to its redundancy proof and behavior check, and it explains each deferred candidate and the check that would settle it. The report has `Removed`, `Deferred` and `Checks` sections. Under `Checks`, it lists `introduced`, `preExisting`, `fixed` and `missing` checks by name, plus files that lost coverage. Blocked or unrun checks are named, never counted as passes. Defects that need a behavior change stay out of the cleanup.

### Where files go

| Path | Contents |
|---|---|
| `<project>/.octocode/tmp/octocode-clean-agentic-code/` | Baseline and after-change check and coverage reports. Safe to delete. |
| `<project>/.octocode/octocode-clean-agentic-code/<YYYY-MM-DD>-<slug>.md` | A saved report, made when you ask for one. You can name another path. |
| Your source paths | The approved removals. |

To view saved reports as HTML, run `node <skill-folder>/scripts/render-report.mjs <project>/.octocode --open`.

## Scripts

The agent runs these, and you can run them yourself. Each takes `--help`.

| Script | Purpose |
|---|---|
| `scan-signals.mjs` | Lists literal cleanup candidates, one JSON line per hit. Exit 1 only means rows were printed. |
| `deps-usage.mjs` | Compares a JS/TS package's declared dependencies with what its sources import. |
| `check-diff.mjs` | Compares baseline and after-change check reports. Exit 1 means `introduced` holds failures. |
| `coverage-diff.mjs` | Compares baseline and after-change coverage and lists files that lost it. |
| `render-report.mjs` | Renders saved reports as one self-contained HTML page. |
| `residue-scan.mjs` | Finds leftover tool markers and filler phrases in text. |

## Troubleshooting

| You see | Fix |
|---|---|
| `check-diff.mjs` exits 1 | `introduced` lists failures the batch caused. Revise the diagnosis, or undo only that batch. |
| `missing` checks | The after run lacks checks the baseline had. The agent reports them as unverified. Rerun the full affected checks. |
| `scan-signals.mjs` exits 1 | Rows were printed. Read them; it is not an error. |
| `deps-usage.mjs` lists `referencedOnly` | A script or root config file names the dependency. Keep it unless that use is removed. |
| A non-JS package | `deps-usage.mjs` reads JS/TS manifests only. The script's help points to the `octocode-graph` `undeclared-dependency` detector. |

See [checker suppressions](references/checker-suppressions.md) and [agent blockers](references/agent-blockers.md) for more.

## Learn more

- [SKILL.md](SKILL.md): the steps the agent follows.
- [output.md](output.md): the report format.
- [references/](references/): code smells, tests, dependencies, text and config hygiene.
- [Octocode documentation](https://github.com/bgauryy/octocode/blob/main/docs/README.md).
