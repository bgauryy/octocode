# Octocode Engineer

Ask your agent to choose how to implement or restructure code: an API, a data structure, storage, concurrency or a refactor. You get a decision that rests on your workload and failure paths, not on habit.

The agent works in steps:

1. Names the workload, the invariant, the success check and the baseline. It marks each size, skew or latency figure as measured or assumed.
2. Compares viable options, including your current design, and traces consumers and failure paths.
3. Tests each important finding against its strongest rival.
4. Implements a change only when you ask, in small reversible slices.
5. Verifies the real affected path and reports the result.

The agent follows [SKILL.md](SKILL.md). This page covers setup, configuration, what you get and where it is saved.

## When to use it

- "Choose between a hash map, a sorted array and an index for this lookup."
- "Review this cache design. What breaks under overload or replay?"
- "Pick a locking strategy for this shared counter."
- "Where are the hotspots in this repo, and what to refactor first."
- "Fit a capacity model to these load-test results."

For how existing code works or why it changed, use `octocode-research`. For a runtime failure you can reproduce, use `octocode-debugging`. For a merge verdict on a pull request, use `octocode-pr-review`.

## Install

```sh
npx -y @octocodeai/octocode-mcp skill install octocode-engineer --platform codex --project-dir .
```

- `--platform` accepts `pi`, `cursor`, `claude`, `codex`, `opencode`, `copilot`, `gemini` or `all`.
- `--global` installs for every project, and `--dry-run` previews the install.
- See the [skills overview](https://github.com/bgauryy/octocode/blob/main/skills/README.md) and the [CLI guide](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_CLI.md).

## Requirements

| Need | Required | Notes |
|---|---|---|
| Node.js | For the scripts | Runs everything in `scripts/`. |
| git | For `hotspots.mjs` | It runs read-only git commands inside your repository. |
| Octocode MCP or CLI | No | Gives the agent code search, symbols and the dependency graph. `callers-union.mjs` reads saved `graphQuery` and `lspSearch` replies. See [Octocode MCP](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_MCP.md). |
| Load-test data | For `capacity.mjs` | A CSV of `concurrency,throughput`. |

## Configuration

This skill has no settings of its own and no `keys.mjs`; it uses Octocode's [configuration](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md). The scripts read no environment variables. Their options are per run:

| Option | What it does | Default |
|---|---|---|
| `hotspots.mjs --since <date>` | Counts commits after this date (`YYYY-MM-DD`, an ISO date-time, or `<n> days\|weeks\|months\|years ago`). | the whole history |
| `hotspots.mjs --complexity indent\|lines` | Sets the complexity proxy for the score. | `indent` |
| `hotspots.mjs --top <n>` | Keeps the `n` highest scores. | all files |
| `hotspots.mjs [pathspec ...]` | Limits the files. Git exclusions work, such as `':(exclude)vendor'`. | the whole repository |

## What you get

The answer leads with the decision or finding, in this form:

```text
Decision: <option> because <deciding trade-off>
Evidence: <path:line or measurement>, marked measured or assumed
Alternatives: <strongest rival>; <what would flip the choice>
Findings: <location> · <trigger → consequence> · <repair> · confirmed or candidate
Checks: <command or measurement → result>; gaps: <what was not checked, and why>
```

A design answer names each failure mode that can flip the choice and the test that settles it. A review orders findings by proof. A decision record keeps the problem, constraints, decision, alternatives and accepted risks. A saved report has the status `Proposed`, `Accepted` or `Needs work`, with the sections Findings, Decision and Checks.

### Where files go

| Path | Contents |
|---|---|
| `<project>/.octocode/octocode-engineer/<YYYY-MM-DD>-<slug>.md` | A saved report, made when you ask, when project instructions require it or when a decision record helps. A path you name wins. |

`<project>` is the repository root, else the current directory. Approved edits go in your source files. To view saved reports as HTML, run `node <skill-folder>/scripts/render-report.mjs <project>/.octocode --open`. `<skill-folder>` is where `skill install` put the skill.

## Scripts

Each takes `--help`.

| Script | Purpose |
|---|---|
| `hotspots.mjs` | Ranks files that change often and carry the most code: score = commits × complexity. Reads git; writes nothing. |
| `capacity.mjs` | Fits the Universal Scalability Law to load-test runs and reports contention, coherency, peak and ceiling. Reads only. |
| `callers-union.mjs` | Unions the callers of one symbol from a `graphQuery` reply and an `lspSearch` reply, with rows only one tool found. Reads only. |
| `render-report.mjs` | Renders saved Markdown output as one self-contained HTML report. |
| `residue-scan.mjs` | Finds leftover AI tool markers and placeholders in a draft. |

```sh
node <skill-folder>/scripts/hotspots.mjs --since "6 months ago" --top 20
node <skill-folder>/scripts/capacity.mjs usl runs.csv
```

## Troubleshooting

| You see | Fix |
|---|---|
| `hotspots.mjs` exits 2 | A bad option, `--since` or `--top` value, or you are not inside a git work tree. Run it in the repository. |
| `hotspots.mjs` exits 1 | A git command failed. Read the error message in the JSON reply. |
| `capacity.mjs` rejects the input | It needs at least three distinct concurrency levels, concurrency of 1 or more, and throughput above 0. |
| A renamed file has little history in `hotspots.mjs` | A rename starts a new history, so earlier commits are dropped. |

More: [evidence limits](references/evidence.md) and [analysis](references/analysis.md).

## Learn more

- [SKILL.md](SKILL.md): the steps the agent follows.
- [output.md](output.md): the answer format and saved reports.
- [references/](references/): data structures, data systems, concurrency, I/O, network, memory, systems and architecture.
- [Octocode documentation](https://github.com/bgauryy/octocode/blob/main/docs/README.md) and [graph](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_GRAPH.md).
