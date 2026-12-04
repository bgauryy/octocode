# Octocode Generate

Ask your agent to build a new app, service, library or project on any platform: web, mobile, desktop, API, CLI or AI agent. The workflow validates your requirements, selects a suitable starter, designs the product and verifies the built result. A PRD, design and executable plan connect what you want to acceptance evidence.

The agent works in steps:

1. Establishes what you are building, for whom, where it runs, its critical user journeys, the target folder, and any mocks or references; asks only for missing decisions.
2. Validates intended outcomes, scope, priorities and acceptance in `PRD.md`, using `octocode-rfc-generator` when installed. Consequential ambiguities get targeted questions; a complete request needs no extra confirmation round.
3. Uses Octocode to compare current official templates/examples, maintained boilerplates and a minimal CLI against the PRD. Inspects required-feature implementation, versions, licenses, hooks and quality scripts; chooses the base with the least justified adaptation and removal risk.
4. Writes `design.md`. For visual interfaces, researches references that fit the audience and task, then chooses layout, tokens, states and purposeful art or motion. Your mocks and brand lead; nonvisual projects keep interaction/API design.
5. Writes `plan.md` with exact commands, starter gaps, versions, integrations and quality checks. Completes the PRD feature → task → acceptance trace before implementation.
6. Shows all three documents for approval, reusing approval already recorded for the same scope. Scaffolding, installation and project writes wait for it; existing authorized research tools remain usable.
7. Builds from the approved pinned starter, establishes its baseline and fills only missing capabilities. Connects a complete critical journey through navigation, data changes, feedback and recovery before expanding features; Octocode helps inspect wiring and consumers.
8. Checks actual lint/type/test/build coverage, inspects bundles or packages and exercises the built artifact. Visual interfaces add rendered, responsive and accessibility checks; web interfaces add applicable linking, SEO, performance, reactivity and cache checks. Fixes observed failures and rechecks affected behavior.
9. Hands over checked README/AGENTS commands and PRD acceptance evidence. Missing browser, simulator, native target or production evidence stays explicitly unverified.

The agent follows [SKILL.md](SKILL.md). This page covers setup, configuration, what you get and where it is saved.

## When to use it

- "Scaffold a Next.js app with sign-in and a Postgres database."
- "Build me a Rust CLI that syncs a folder to S3."
- "Bootstrap an Expo mobile app from these mockups."
- "Generate a FastAPI service with tests and CI."

To change an existing app, use `octocode-engineer`.

## Install

```sh
npx -y octocode-mcp skill install octocode-generate --platform codex --project-dir .
```

- `--platform` accepts `pi`, `cursor`, `claude`, `codex`, `opencode`, `copilot`, `gemini` or `all`.
- `--global` installs for every project, and `--dry-run` previews the install.
- See the [skills overview](https://github.com/bgauryy/octocode/blob/main/skills/README.md) and the [CLI guide](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_CLI.md).

## Requirements

| Need | Required | Notes |
|---|---|---|
| Node.js 20 or later | Yes | Runs the scripts in `scripts/`. |
| Octocode MCP or installed CLI | Preferred | The agent researches GitHub examples through it. If unavailable, it uses the host's read-only GitHub/web tools and records the gap. See [OCTOCODE_MCP](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_MCP.md). |
| RFC skill | Optional | Uses its PRD/RFC framing and trace validator when installed; otherwise uses the bundled PRD template and checks the trace manually. No installation is required to continue. |
| GitHub sign-in | Recommended | Code search needs a login. See [authentication](https://github.com/bgauryy/octocode/blob/main/docs/AUTHENTICATION.md). |
| Network access | Yes | `check-versions.mjs` queries package registries, and scaffolders download templates. |
| The stack's own tools | Per stack | `verify-project.mjs` runs your project's commands. A gate whose tool is not on `PATH` shows as `not-installed`. Gates cover JavaScript, Deno, Rust, Python, Go, Dart, .NET, JVM, Swift, Ruby, PHP and Elixir. |

## Configuration

This skill has no settings of its own and reads no keys; it uses Octocode's [configuration](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md). You choose the target folder and stack in the intake questions, and defaults per project kind are in [presets](references/presets.md). The scripts take these flags:

| Setting | What it does | Default |
|---|---|---|
| `<target>` | The new project folder. | `<workspace>/<slug>` |
| `detect-workspace.mjs --no-probe` | Reads workspace files without running tool-version commands; used before setup approval. | Version probes otherwise run and may activate tool shims. |
| `check-versions.mjs --node <version>` | Node.js version that engines are checked against. | the running Node.js |
| `check-versions.mjs --registry <url>` | npm registry base URL. | `https://registry.npmjs.org` |
| `check-versions.mjs --project <dir>` | Also checks the dependencies that `<dir>/package.json` declares. | not set |
| `apply-template.mjs --pm <name>` | Package manager (`npm`, `pnpm`, `yarn` or `bun`) for template commands. | `npm` |
| `apply-template.mjs --node <version>`, `--java <version>`, `--name <name>` | CI Node.js version, CI JDK version and project name. | `lts/*`, `21`, the target folder name |
| `apply-template.mjs --write` | Applies the changes; without it the script is a dry run. | dry run |
| `verify-project.mjs --only <gates>`, `--gate <gate>=<command>`, `--timeout <seconds>` | Runs chosen gates, overrides a gate's command, and sets the per-gate limit. | all gates, derived commands, 600 s |

## What you get

A project in `<target>` with evidence for its applicable checks, or a report of failed/unverified checks and their blockers. The agent returns the context folder path, what it created, journey coverage and check results, each decision with its evidence, next steps (run commands and any env to fill) and anything it did not run. It never commits, pushes, deploys or creates cloud resources unasked, keeps `.env` git-ignored with a `.env.example`, and lists any extras a scaffolder adds in the plan.

### Where files go

| Path | Contents |
|---|---|
| `<workspace>/<slug>/` | The new project. |
| `<workspace>/.octocode/octocode-generate/<slug>/context/` | Your mocks, screenshots, specs and links, research notes (`design-research.md` for visual work), and rendered review evidence. They stay local. |
| `<workspace>/.octocode/octocode-generate/<slug>/PRD.md` | Problem, users, scope, priorities, features, alternatives, prerequisites, tasks and Given–When–Then acceptance checks. Owns product requirements and their IDs. |
| `<workspace>/.octocode/octocode-generate/<slug>/design.md` | Product, design evidence and chosen direction, flows, screens, tokens, states, optional art/motion, visual acceptance, data model, architecture and API. Visual sections are omitted for projects without a visual UI. |
| `<workspace>/.octocode/octocode-generate/<slug>/plan.md` | PRD coverage, starter comparison and gaps, stack/library choices, commands, integrations, env vars, tests, bundle/production/visual/web/cache checks and evidence. |

The documents live outside `<target>` because scaffolders refuse a folder that is not empty. After approval the PRD is `Accepted`; it becomes `Implemented`, and design/plan become `Built`, only when required acceptance and quality checks pass. Failed or unverified checks remain visible at hand-over.

## Scripts

The agent runs these, and you can run them yourself. Each takes `--help`.

| Script | Purpose |
|---|---|
| `detect-workspace.mjs` | Reports repository, package manager and toolchains at/above the target. Intake uses `--no-probe`; approved setup can check installed versions. |
| `check-versions.mjs` | Resolves planned dependencies across npm, crates, PyPI, Go, Maven, NuGet, RubyGems, Packagist, pub, Hex and JSR, with a ready pin, peer conflicts and deprecations. |
| `apply-template.mjs` | Layers baseline templates (CI, lint, test config) onto a project. It never overwrites a file; `--list` shows the templates. |
| `verify-project.mjs` | Derives and runs format, lint, typecheck, test and build gates. `--list` runs nothing. |

Gate inference is a starting point: the agent checks actual script/config scope. A generic `check` script or successful build does not establish that lint, types, tests or every workspace package were covered.

## Troubleshooting

| You see | Fix |
|---|---|
| `verify-project.mjs` exits 1 | A gate failed, timed out, is `missing` or is `not-installed`. Read the gate's `tail` and `hint`, then fix it at its cause or install the tool. |
| A gate is `missing` | The project lacks that tool. Add it; do not skip the gate. |
| A gate is `timeout` | Raise `--timeout <seconds>` (default 600). |
| `verify-project.mjs` exits 2 | Invalid input; the JSON `error` has a `code` and `message`. |
| `check-versions.mjs` `ok` is false | `conflicts`, `deprecated`, `engineMismatches` or `errors` is not empty. Install the exact `install` specs and run the package manager's dry run. |
| The scaffolder refuses the folder | The folder is not empty. Use a new `<target>`. |

See [toolchain](references/toolchain.md) and [intake](references/intake.md) for more.

## Learn more

- [SKILL.md](SKILL.md): the steps the agent follows.
- [Requirements validation](references/requirements.md) and [PRD template](assets/prd.md): the RFC-based product proposal and feature/task/check trace.
- [Starter selection](references/boilerplates.md), [Octocode quality loop](references/octocode-quality.md) and [build quality](references/build-quality.md): evidence-based scaffolding, command coverage, bundling, packaging and runtime proof.
- [Design workflow](references/design.md) and [design resources](references/design-resources.md): how references such as Awesome DESIGN.md, Anidoodle, design skills and official interaction guidance inform the result. External skills are optional; research does not install them.
- [Flow checkpoints](references/flow-checkpoints.md), [web quality](references/web-quality.md), and [state and caching](references/state-and-caching.md): decisions and checks through every generation step, using Google/web.dev, platform and framework guidance.
- [references/](references/): stacks, boilerplates, libraries, integrations and toolchain.
- [Octocode documentation](https://github.com/bgauryy/octocode/blob/main/docs/README.md).
