# Octocode Agentic

Ask your agent to design, audit or fix an AI agent, its prompts, its context or its MCP tool descriptions and schemas. It traces what the model receives and decides, repairs the owning contract, and proves the change with a check.

The agent works in four steps:

1. **Establish:** captures the real harness, instructions, schemas and trace, and reproduces the failure. Without a trace, it labels the diagnosis inferred.
2. **Trace:** follows request, context, model, tools, verification and stop to find the first wrong boundary.
3. **Repair:** changes the one place that owns the behavior.
4. **Verify:** replays the deciding check and labels each claim confirmed, inferred or unknown.

The agent follows [SKILL.md](SKILL.md). This page covers setup, configuration, what you get and where it is saved.

## When to use it

- "My assistant keeps repeating the same tool call. Find out why."
- "Review this system prompt and tell me what a small model would misread."
- "Audit the tool descriptions and schemas of our MCP server."
- "Our agent's context is too large and it loses facts. Measure it and cut it."
- "Did this prompt change actually help? Set up an eval."

To delete unused instructions or config, use `octocode-clean-agentic-code`. To weigh code trade-offs, use `octocode-engineer`. To gather repository evidence, use `octocode-research`.

## Install

```sh
npx -y @octocodeai/octocode-mcp skill install octocode-agentic --platform codex --project-dir .
```

- `--platform` accepts `pi`, `cursor`, `claude`, `codex`, `opencode`, `copilot`, `gemini` or `all`.
- `--global` installs for every project, and `--dry-run` previews the install.
- See the [skills overview](https://github.com/bgauryy/octocode/blob/main/skills/README.md) and the [CLI guide](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_CLI.md).

## Requirements

| Need | Required | Notes |
|---|---|---|
| Node.js | Yes | Runs the scripts in `scripts/`. |
| Octocode MCP or CLI | No | Helps the agent read your code and GitHub evidence. See [OCTOCODE_MCP](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_MCP.md). |
| GitHub sign-in | No | Needed only for evidence from GitHub. See [authentication](https://github.com/bgauryy/octocode/blob/main/docs/AUTHENTICATION.md). |
| A runnable server or agent | No | `mcp-surface.mjs capture` starts the MCP server command you give it. The eval scripts read run files that your own harness produced. |

## Configuration

This skill has no settings of its own and reads no keys; it uses Octocode's [configuration](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md). Its scripts take flags per run (see each script's `--help`).

| Setting | What it does | Default |
|---|---|---|
| `<workspace>/.octocode/octocode-agentic/` | Where saved results go. A path you or a parent agent names wins. | the repository root, else the current directory |
| `<workspace>/.octocode/tmp/octocode-agentic/` | Scratch files, such as cold-interview rounds. | same workspace |

The skill never saves inside the installed skill folder.

## What you get

The agent answers in chat, leads with the result, and labels the diagnosis `confirmed` or `inferred`. It then gives the change, the eval that proves it, the remaining risks and the unchecked scope. A small edit needs no file.

A saved report has a status (`Proposed`, `Ready`, `Needs work`, `Keep`, `Discard`, `Accept`, `Revert`, `Inconclusive`, `Invalid`, `Resolved`, `Waiting` or `Blocked`) and sections that match the report type, as [output.md](output.md) lists.

### Where files go

| Path | Contents |
|---|---|
| `<project>/.octocode/octocode-agentic/<YYYY-MM-DD>-<slug>.md` | A design, audit, prompt review, standalone prompt, coordination status or interview report. |
| `<project>/.octocode/octocode-agentic/<YYYY-MM-DD>-<slug>/` | A conversation audit (`prompting-practices.md` and the private `user-messages.md`), or measured evidence that needs a new home. |
| `<project>/.octocode/tmp/octocode-agentic/<run>/round-<n>/` | Cold-interview rounds. Safe to delete. |
| Your source paths | Approved edits to your own code, prompts or skills. |

To view a saved report as HTML, run `node <skill-folder>/scripts/render-report.mjs <project>/.octocode --open`.

## Scripts

The agent runs these, and you can run them yourself. Each takes `--help`.

| Script | Purpose |
|---|---|
| `mcp-surface.mjs` | Captures, sizes and diffs the MCP surface a client receives. |
| `interview-grade.mjs` | Replays cold-interview calls and grades each outcome. |
| `run-stats.mjs` | Summarizes eval runs per arm, with paired deltas and bootstrap intervals. |
| `activation-tally.mjs` | Counts which skill loaded first in each run, per request set and arm. |
| `hook-merge.mjs` | Merges generated hook events into a host hook or settings file; `--dry-run` writes nothing. |
| `residue-scan.mjs` | Finds AI tool markers, tracking parameters and placeholders in text. |
| `render-report.mjs` | Renders saved Markdown reports as one self-contained HTML page. |

## Troubleshooting

| You see | Fix |
|---|---|
| The agent labels a diagnosis `inferred` | It had no trace. Give it the transcript, tool log or run files and ask again. |
| `render-report.mjs` does not open a page | `--open` is skipped when `CI` is set, or on Linux without a display. Open the HTML file it writes. |
| `hook-merge.mjs` changed the wrong file | Preview first with `--dry-run`, and name the exact host file with `--file`. |
| Another skill loads instead | Ask for `octocode-agentic` by name, or see [skill activation](references/skill-activation.md). |

## Learn more

- [SKILL.md](SKILL.md): the steps the agent follows and the reference index.
- [output.md](output.md): the answer format and saved reports.
- [references/](references/): architecture, prompts, context, tools, evals, security and coordination.
- [Octocode documentation](https://github.com/bgauryy/octocode/blob/main/docs/README.md).
