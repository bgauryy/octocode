# Octocode RFC Generator

Ask your agent to write, revise or review an RFC, design proposal or migration plan. It weighs alternatives, records each decision with its evidence, and traces every feature to tasks, checks and sources.

The agent works in steps:

1. Frames the problem, users, current behavior, goals and constraints from the source.
2. Compares viable alternatives and records what was rejected and what would reverse the choice.
3. Shows critical user flows through the affected modules and layers, then plans acceptance checks, tasks, rollout and rollback.
4. Runs `rfc-trace.mjs` to find features without tasks or checks, broken links, cycles and uncited sources.

The agent follows [SKILL.md](SKILL.md). This page covers setup, configuration, what you get and where it is saved.

## When to use it

- "Write an RFC for moving our queue from Redis to Kafka."
- "Review this RFC against the current code."
- "Turn this settled decision into an implementation plan with rollout and rollback."
- "Draft a migration plan for the auth service."

With no option to propose yet, use `octocode-brainstorming` (web evidence) or `octocode-engineer` (codebase trade-offs) first. Implementation needs its own authorization.

## Install

```sh
npx -y @octocodeai/octocode-mcp skill install octocode-rfc-generator --platform codex --project-dir .
```

- `--platform` accepts `pi`, `cursor`, `claude`, `codex`, `opencode`, `copilot`, `gemini` or `all`.
- `--global` installs for every project, and `--dry-run` previews the install.
- See the [skills overview](https://github.com/bgauryy/octocode/blob/main/skills/README.md) and the [CLI guide](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_CLI.md).

## Requirements

| Need | Required | Notes |
|---|---|---|
| Node.js | Yes | Runs the scripts in `scripts/`. |
| Octocode MCP or CLI | Recommended | The agent traces entities and flows from source and cites `path:line` at a commit; the Octocode tools do this. |

## Configuration

This skill has no settings of its own; it uses Octocode's [configuration](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md). Its scripts read no environment variables except `CI`, `DISPLAY` and `WAYLAND_DISPLAY`, which `render-report.mjs` checks to decide whether it may open a browser (it stays closed in CI, or on Linux without a display; `--open` asks it to open).

Run `rfc-trace.mjs` with these flags when needed: `--workspace <dir>` sets a second base for local links (default: the folder holding `.octocode/`, else the git root, else the current directory); `--not-id <ID>` marks a token that looks like an RFC ID but is not one (for example `P99`); `--mermaid` prints only the task graph.

## What you get

One file, `RFC.md`, led by the answer. Required sections, in order: Summary, Features, Proposed design, Tasks and rollout, Validation and success, Open questions, Sources. Optional sections (Glossary, Problem and context, Goals and scope, Prerequisites, Entities and flows, Decisions and reasoning, Risks and mitigations) appear when they carry content. IDs link features (`F`), tasks (`T`), checks (`V`), decisions (`D`), prerequisites (`P`) and questions (`Q`).

The header `status` is `Proposed`, `Accepted`, `Implemented`, `Rejected` or `Superseded`. It stays `Proposed` until the owner accepts.

### Where files go

| Path | Contents |
|---|---|
| `<project>/.octocode/octocode-rfc-generator/<date>-<slug>/RFC.md` | The RFC. A path you name wins, including your repository's RFC folder. |
| `<project>/.octocode/tmp/octocode-rfc-generator/` | Scratch notes and long requests. Safe to delete. |

To view saved reports as HTML, run `node <skill-folder>/scripts/render-report.mjs <project>/.octocode --open`.

## Scripts

Each takes `--help`.

| Script | Purpose |
|---|---|
| `rfc-trace.mjs` | Traces an RFC: undefined or duplicate IDs, features without tasks or checks, forward dependencies, cycles, the critical path, uncited links and broken local links. Reads only. |
| `render-report.mjs` | Renders saved reports as one self-contained HTML page; `--check` validates a report's header and sections; `--manifest` lists saved reports. |
| `residue-scan.mjs` | Finds leftover tool markers, tracking parameters and placeholders in a draft. |

## Troubleshooting

| You see | Fix |
|---|---|
| `rfc-trace.mjs` exit 1 | A finding list is not empty. Fix each entry or report it; see the [trace rules](references/trace.md). |
| `rfc-trace.mjs` exit 2 | Invalid input: unreadable file, a missing required section, a Tasks table without `Serves` or `Depends on` columns, no `F` or `T` rows, or a bad argument. |
| `citationsNotInSources` | A linked source is not listed in Sources. Add it there. |
| `brokenLocalLinks` | The target is missing (`notFound`, `anchorNotFound`, `lineBeyondEnd`, `referenceUndefined` or `footnoteUndefined`). Fix the link. |
| `render-report.mjs --check` exit 2 | A header or section violates the report contract; each `violation:` line names the fix. |

## Learn more

- [SKILL.md](SKILL.md): the steps the agent follows.
- [output.md](output.md): the RFC structure and language rules.
- [references/](references/): workflow, trace rules, diagrams, questions and checklist.
- [Octocode documentation](https://github.com/bgauryy/octocode/blob/main/docs/README.md).
