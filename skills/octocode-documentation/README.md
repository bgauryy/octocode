# Octocode Documentation

Ask your agent to write, shorten or review a README, guide, runbook, docstring or comment. It builds the page around the reader's next action and checks every command, link and claim against its source.

The agent works in steps:

1. Reads the page and nearby conventions, and identifies the reader and the destination.
2. Writes or edits, or reviews and returns findings (location, issue, correction, severity, verified).
3. Checks facts against their owning source, contract or test.
4. Runs `doc-check.mjs` on the changed Markdown for broken links, missing anchors and missing commands.

The agent follows [SKILL.md](SKILL.md). This page covers setup, configuration, what you get and where it is saved.

## When to use it

- "Write a README for this package."
- "Shorten this runbook without losing steps."
- "Review our setup guide and tell me which commands are wrong."
- "Add docstrings to this module."

For a design proposal with open decisions, use `octocode-rfc-generator`. For code or package claims that are still unproven, use `octocode-research`.

## Install

```sh
npx -y @octocodeai/octocode-mcp skill install octocode-documentation --platform codex --project-dir .
```

- `--platform` accepts `pi`, `cursor`, `claude`, `codex`, `opencode`, `copilot`, `gemini` or `all`.
- `--global` installs for every project, and `--dry-run` previews the install.
- See the [skills overview](https://github.com/bgauryy/octocode/blob/main/skills/README.md) and the [CLI guide](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_CLI.md).

## Requirements

| Need | Required | Notes |
|---|---|---|
| Node.js | Yes | Runs the scripts in `scripts/`. |
| Octocode MCP or CLI | No | The skill points to `octocode-research` for unresolved code claims; that skill uses the Octocode tools. |

## Configuration

This skill has no settings of its own; it uses Octocode's [configuration](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md). Its scripts read no environment variables except `CI`, `DISPLAY` and `WAYLAND_DISPLAY`, which `render-report.mjs` checks to decide whether it may open a browser (it stays closed in CI, or on Linux without a display; `--open` asks it to open).

`doc-check.mjs` takes flags per run: `--checks <list>` picks a subset of `links`, `anchors`, `headings`, `words`, `style`, `commands`; `--root <dir>` sets the base for links; `--renamed <old>=<new>` with `--write` rewrites stale inbound links; `--lookup <word>` shows word-list guidance.

## What you get

A document in the requested format and repository style, or a Markdown review: verdict (`Needs work` or `Ready`), review comments, claim and link checks, and the facts still unverified.

### Where files go

| Path | Contents |
|---|---|
| The path you name, or the project's docs location | A shipped document such as a README, guide or ADR. |
| `<project>/.octocode/octocode-documentation/<date>-<slug>.md` | A review, audit or draft with no named destination. Saved when you ask, or when the artifact is worth keeping. |

To view saved reports as HTML, run `node <skill-folder>/scripts/render-report.mjs <project>/.octocode --open`.

## Scripts

Each takes `--help`.

| Script | Purpose |
|---|---|
| `doc-check.mjs` | Checks Markdown for broken links, missing anchors, heading and style issues, word-list hits and missing commands. Reads only, unless `--write`. |
| `render-report.mjs` | Renders saved reports as one self-contained HTML page; `--check` validates a report's header and sections; `--manifest` lists saved reports. |
| `residue-scan.mjs` | Finds leftover tool markers, tracking parameters and placeholders in a draft. |

## Troubleshooting

| You see | Fix |
|---|---|
| `brokenLinks` or `missingAnchors` | Fix each entry; `suggestion` names the anchor you probably meant. |
| `missingCommands` | Fix the script path or name. Ignore it when the command runs your own file or a folder the text names. When `counts.commands: 0` appears, the document had no checkable local commands. |
| `staleInboundAnchors` without `written: true` | Replace the `link` with `replacement` yourself, or rerun with `--write`. `replacementOk: false` means the renamed heading or file does not exist yet. |
| `headingIssues`, `wordListHits`, `styleIssues` | Judge each in context; keep names and quoted examples as written. |
| Exit 2 | Pass valid flags as shown in `doc-check.mjs --help`; the JSON error names the bad option. |

## Learn more

- [SKILL.md](SKILL.md): the steps the agent follows.
- [output.md](output.md): the answer format and saved reports.
- [references/](references/): writing rules, style guide, agent-readable docs and evidence rules.
- [Octocode documentation](https://github.com/bgauryy/octocode/blob/main/docs/README.md).
