# Octocode Workflows

Pick or define a multi-stage process before work starts. The agent finds the matching pattern in a catalog (for example a bounded execution, a single-actor audit or parallel write lanes), lists the participants, orders the dependencies, and specifies each handoff's inputs, outputs, owner and recovery. For a consequential run it keeps one coverage ledger and checks every stage against a stated acceptance check.

A design alone needs no ledger. During execution the coverage ledger tracks acceptance checks, while the coordinator’s plan tracks live assignments. Link evidence between them by check ID. Running assigned workers against it, integration and replanning go to `octocode-orchestrator`. When a domain skill can finish the request directly, the agent uses that skill instead.

The agent follows [SKILL.md](SKILL.md). This page covers setup, configuration, what you get and where it is saved.

## When to use it

- "Which workflow fits this migration, and what are its checkpoints?"
- "Define the stages, handoffs and rollback for this release."
- "Several agents will edit this repo at once; set up write lanes."
- "Plan a [reasoning council](references/role-patterns.md#reasoning-council) to challenge a decision. Which checks can run in parallel, and what can one agent do alone?"
- "How can we [compare two proposals](references/compare-alternatives.md) without confusing cache effects with improvements?"
- "How do we [resume an import](references/batch-reconciliation.md) after a partial write?"
- "When can we [retire an old data format](references/staged-migration.md) while jobs are still running?"
- "Resume the interrupted run: what is verified and what is stale?"

To track and recover live workers, use `octocode-orchestrator`. For a plain task, use its domain skill (for example `octocode-engineer` or `octocode-debugging`).

## Install

```sh
npx -y @octocodeai/octocode-mcp skill install octocode-workflows --platform codex --project-dir .
```

- `--platform` accepts `pi`, `cursor`, `claude`, `codex`, `opencode`, `copilot`, `gemini` or `all`.
- `--global` installs for every project, and `--dry-run` previews the install.
- More: [skills overview](https://github.com/bgauryy/octocode/blob/main/skills/README.md) and [CLI guide](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_CLI.md).

The skill is marked `excluded-hosts: octocode-code` in its metadata.

## Requirements

| Need | Required | Notes |
|---|---|---|
| Node.js | Yes | Runs the scripts. |
| Octocode MCP or CLI | No | [Role tools](references/role-tools.md) name Octocode tools for roles and evidence questions; the skill works without them. |
| GitHub sign-in, API keys | No | None of the scripts use them. |
| macOS or Linux | For `machine-snapshot.mjs` | Other platforms exit 1. |
| Display | For `render-report.mjs --open` | CI, or Linux with no display, keeps the page closed. |

## Configuration

This skill has no settings of its own and no `keys.mjs`; it uses Octocode's [configuration](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md) only through the host. Script flags that matter:

| Setting | What it does | Default |
|---|---|---|
| Ledger file | `coverage.md` or `coverage.jsonl`, the one table of surfaces and their `State` (`queued`, `verified`, `failed`, `unverified`, `stale`). | `<project>/.octocode/tmp/octocode-workflows/<YYYY-MM-DD>-<slug>/coverage.md`, or the task's existing ledger |
| `ledger.mjs --stale-after <name>` | Marks a changed row and everything depending on it stale. Repeatable. | None |
| `ledger.mjs --dedupe` | Drops queued repeats only when the name, check and dependencies match a retained row and the repeat carries no evidence or other details. | Off |
| `ledger.mjs --claim full` | Exits 1 unless a full completion claim is allowed. | Off |
| `ledger.mjs --write` | Applies stale marks and removed duplicates to the file. Without it nothing is written. | Off |
| `machine-snapshot.mjs --disk <dir>` | Directory whose filesystem to read. Repeatable. | Current folder |
| `machine-snapshot.mjs --children <pid,...>` | Reports whether listed processes and their descendants have exited. | None |
| `render-report.mjs --workspace`, `--out`, `--title`, `--open`, `--strict` | Where reports are found and written, title, opening the page, strict checks. | Page stays closed |

## What you get

The answer leads with the conclusion, then claim and evidence, then limits. A workflow selection names the primary workflow, why it fits, who does what, owner skills and the next check. A design lists the intended result, current state, participants, ordered steps or branches, exchanged messages, acceptance and recovery, with one success and one failure walkthrough. A completion report gives the result and confidence, verified scope, decisive evidence, failed, unverified and stale counts from the ledger, and the next action. A delivered message is never presented as verified work. See [output.md](output.md).

### Where files go

| Path | Contents |
|---|---|
| `<project>/.octocode/tmp/octocode-workflows/<YYYY-MM-DD>-<slug>/` | Working files: the coverage ledger and captures. Safe to delete. |
| `<project>/.octocode/octocode-workflows/<YYYY-MM-DD>-<slug>.md` | A saved selection, handoff or completion report, made when you ask or when resume needs durable evidence. |
| `<project>/.octocode/octocode-workflows/<name>.html` | HTML next to a saved report after rendering. |

To render saved reports: `node <skill-folder>/scripts/render-report.mjs <project>/.octocode/octocode-workflows --open`.

## Scripts

The agent runs these, and you can run them yourself. Each takes `--help`.

| Script | Purpose |
|---|---|
| `ledger.mjs` | Checks a coverage ledger, marks stale rows, de-duplicates and decides whether a full completion claim is allowed. |
| [`rank-sources.mjs`](scripts/rank-sources.mjs) | [Resume evidence checks](references/rank-sources.md#verify-and-resume) from a saved reply and checked references. Keep independent reviews separate from the shared queue. |
| `machine-snapshot.mjs` | Prints CPU, load, memory, swap and disk readings, and whether named child processes have exited. |
| `render-report.mjs` | Renders saved Markdown reports as one self-contained HTML page; `--check` validates a report. |
| `residue-scan.mjs` | Finds leftover tool markers and tracking parameters in a draft. |

## Troubleshooting

| You see | Fix |
|---|---|
| `ledger.mjs --claim full` exits 1 | Check for duplicate names, unfinished rows and missing checks or evidence. Reconcile duplicates before claiming coverage. |
| Rows turned `stale` | A dependency changed. Recheck those rows before claiming completion. |
| `machine-snapshot.mjs` exits 1 | A `--children` process is still running, the platform is not macOS or Linux, or the process table cannot be read. |
| `machine-snapshot.mjs` or `ledger.mjs` exits 2 | Invalid options or an unreadable path. |
| `residue-scan.mjs` exits 1 | Findings are candidates; quotations and fixtures can keep theirs. Exit 2 means no path or an unknown option. |
| Mermaid diagram shows source text | Mermaid loads from a pinned CDN; offline, the source is shown. |

More: [verification and recovery](references/verification.md) and [report rendering](references/report-render.md).

## Learn more

- [SKILL.md](SKILL.md): the steps the agent follows.
- [output.md](output.md): the answer format and saved reports.
- [catalog](references/catalog.md), [composition](references/composition.md), [verification](references/verification.md), [handoff contract](references/handoff-contract.md), [parallel write lanes](references/parallel-write-lanes.md), [machine budget](references/machine-budget.md).
- [Octocode documentation](https://github.com/bgauryy/octocode/blob/main/docs/README.md).
