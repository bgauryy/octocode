# Octocode Roast

Ask your agent to roast code or a design. It returns the verified defects ranked by impact, and each one gets a pointed critique, the smallest repair and a check that proves it. The humor targets the code, never the coder.

The agent works in steps:

1. Pins the files, diff, PR or branch to a revision.
2. Hunts for what the code promises and which ordinary situation breaks it, tracing input, guards, callers and outcome.
3. Tries the strongest innocent explanation and drops findings that do not survive.
4. Ranks by severity, then gives one row per finding and a fix order.

The agent follows [SKILL.md](SKILL.md). This page covers setup, configuration, what you get and where it is saved.

## When to use it

- "Roast src/auth/middleware.ts."
- "Brutally critique this design doc."
- "No mercy: roast the changes on this branch."
- "Roast our retry logic and tell me how to fix it."

The skill runs only when you ask for a roast. For a merge verdict on a PR, use `octocode-pr-review`.

## Install

```sh
npx -y @octocodeai/octocode-mcp skill install octocode-roast --platform codex --project-dir .
```

- `--platform` accepts `pi`, `cursor`, `claude`, `codex`, `opencode`, `copilot`, `gemini` or `all`.
- `--global` installs for every project, and `--dry-run` previews the install.
- See the [skills overview](https://github.com/bgauryy/octocode/blob/main/skills/README.md) and the [CLI guide](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_CLI.md).

## Requirements

| Need | Required | Notes |
|---|---|---|
| Node.js | Yes | Runs the scripts in `scripts/`. |
| Octocode MCP or CLI | Recommended | The hunt uses structure, text and AST search, LSP callers and history. |

## Configuration

This skill has no settings of its own; it uses Octocode's [configuration](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md). Its scripts read no environment variables except `CI`, `DISPLAY` and `WAYLAND_DISPLAY`, which `render-report.mjs` checks to decide whether it may open a browser (it stays closed in CI, or on Linux without a display; `--open` asks it to open).


Tone is set in the request: sharp and dry by default; "brutal", "harsh" or "no mercy" switches to aggressive stand-up. Whole-repository scope needs a request; otherwise name the paths. The agent stays read-only unless you ask for repairs.

## What you get

The answer leads with the worst proven finding and a scope-qualified assessment. Each finding is one row:

```text
**<severity> · <path:line>.** <trigger> → <mechanism> → <consequence>. Evidence: … Repair: … Check: … Confidence: … <punchline>
```

Severity is `Critical`, `High`, `Medium` or `Low`. A fix order follows. If no finding holds, the agent names the scope it reviewed. When you ask for fixes, it applies the smallest repair per finding, runs the relevant checks and reports repaired, failed and outstanding items.

A saved report has the status `Blocking`, `Needs work` or `Acceptable`, with `## Findings` and `## Fix order`.

### Where files go

| Path | Contents |
|---|---|
| `<project>/.octocode/octocode-roast/<date>-<slug>.md` | A saved report, made when you ask or when the roast outgrows chat. |
| `<project>/.octocode/tmp/octocode-roast/` | Scratch files. Safe to delete. |

To view saved reports as HTML, run `node <skill-folder>/scripts/render-report.mjs <project>/.octocode --open`.

## Scripts

Each takes `--help`.

| Script | Purpose |
|---|---|
| `render-report.mjs` | Renders saved reports as one self-contained HTML page; `--check` validates a report's header and sections; `--manifest` lists saved reports. |
| `residue-scan.mjs` | Finds leftover tool markers, tracking parameters and placeholders in a draft. |

## Troubleshooting

| You see | Fix |
|---|---|
| `render-report.mjs <file.md> --check` exits 2 | The status or the `Findings` and `Fix order` sections break the contract; each `violation:` line names the fix. |
| `render-report.mjs --check` exits 1 | The check could not run: missing file, bad option or malformed contract. |
| `residue-scan.mjs` exits 1 | Findings are candidates; keep quotations and documented examples. Exit 2 means invalid input. |

## Learn more

- [SKILL.md](SKILL.md): the steps the agent follows.
- [output.md](output.md): the finding format and saved reports.
- [references/](references/): the hunt catalog, ranking and writing rules, and evidence rules.
- [Octocode documentation](https://github.com/bgauryy/octocode/blob/main/docs/README.md).
