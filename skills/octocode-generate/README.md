# Octocode Generate

Ask your agent to build a new app, service, library or project on any platform: web, mobile, desktop, API, CLI, TUI or AI agent. The workflow validates requirements, chooses a suitable base, designs the product and verifies the result. A concise PRD holds design, execution and acceptance for small projects; detailed design or execution can move into separate documents when useful.

The agent works in steps:

1. Establishes what you are building, for whom, where it runs, its critical user journeys, the target folder, and any mocks or references; asks only for missing decisions.
2. Validates intended outcomes, scope, priorities and acceptance in `PRD.md`, using `octocode-rfc-generator` when installed. Consequential ambiguities get targeted questions; a complete request needs no extra confirmation round.
3. Uses Octocode to inspect a fixed compatible base or compare alternatives for an open choice. Keeps feature coverage, versions, hooks and quality evidence; small direct-source tools need no unnecessary framework or scaffolder.
4. Specifies journeys, interfaces and recovery. Visual interfaces add researched layout, tokens, states and useful art or motion; your mocks and brand lead. Substantial design detail can move to `design.md`.
5. Records exact commands, versions, integration setup and applicable checks. Completes the feature → task → acceptance trace; extensive execution detail can move to `plan.md`.
6. Presents the concrete proposal and reuses approval covering its scope. Otherwise it asks once before scaffolding, installation and project writes; authorized research remains usable.
7. Builds from the approved pinned starter, establishes its baseline and fills only missing capabilities. Connects a complete critical journey through navigation, data changes, feedback and recovery before expanding features; Octocode helps inspect wiring and consumers.
8. Checks actual lint/type/test/build coverage, inspects bundles or packages and exercises the built artifact. Visual interfaces add rendered, responsive and accessibility checks; web interfaces add applicable linking, SEO, performance, reactivity and cache checks. Fixes observed failures and rechecks affected behavior.
9. Hands over checked README/AGENTS commands and PRD acceptance evidence. Missing browser, terminal/PTY, simulator, native target or production evidence stays explicitly unverified.

The agent follows [SKILL.md](SKILL.md). This page covers setup, configuration, what you get and where it is saved.

For a planning-only request, it delivers a `Proposed` PRD with explicit assumptions and unresolved checks, then stops. Implementation approval and application execution are not required to complete that planning task.

## When to use it

- "Scaffold a Next.js app with sign-in and a Postgres database."
- "Build me a Rust CLI that syncs a folder to S3."
- "Bootstrap an Expo mobile app from these mockups."
- "Generate a FastAPI service with tests and CI."

To change an existing app, use `octocode-engineer` when installed.

## Install

```sh
npx -y @octocodeai/octocode-mcp skill install octocode-generate --platform codex --project-dir .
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
| Research and brainstorming skills | Optional | Uses `octocode-research` and `octocode-brainstorming` when installed for source tracing or unresolved alternatives; straightforward facts use direct lookups. |
| GitHub sign-in | Recommended | Code search needs a login. See [authentication](https://github.com/bgauryy/octocode/blob/main/docs/AUTHENTICATION.md). |
| Network access | For online research/setup | Registry checks and template downloads require it. Offline work uses available evidence and records unresolved source/version gaps. |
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

A project in `<target>` with evidence for its applicable checks, or a report of failed/unverified checks and their blockers. The agent returns the created artifact paths, journey coverage, decisions and check evidence, run/setup commands and anything it did not verify. It never commits, pushes, deploys or creates cloud resources unasked, keeps `.env` git-ignored with a `.env.example`, and records scaffolder extras before execution.

### Where files go

| Path | Contents |
|---|---|
| `<workspace>/<slug>/` | The new project. |
| `<workspace>/.octocode/octocode-generate/<slug>/PRD.md` | Required product/acceptance record. Also holds design, commands, gate applicability, approval and results while they fit a concise review. |
| `<workspace>/.octocode/octocode-generate/<slug>/design.md` | Optional: detailed journeys, layout/tokens/states, visual evidence, data and API design. Links PRD IDs; does not duplicate requirements. |
| `<workspace>/.octocode/octocode-generate/<slug>/plan.md` | Optional: extensive commands, versions, integration setup, implementation order and verification evidence. |
| `<workspace>/.octocode/octocode-generate/<slug>/context/` | Attachments, substantial research and rendered evidence when needed. Short findings and links stay in PRD Sources. |

Planning lives outside `<target>` because scaffolders refuse a nonempty folder. Approval sets the PRD to `Accepted`; required checks passing earns `Implemented` and, for any split documents, `Built`. A small project still retains acceptance, recovery and applicable artifact checks. Unverified outcomes remain visible.

## Scripts

The agent runs these, and you can run them yourself. Each takes `--help`.

| Script | Purpose |
|---|---|
| `detect-workspace.mjs` | Reports repository, package manager and toolchains at/above the target. Intake uses `--no-probe`; approved setup can check installed versions. |
| `check-versions.mjs` | Resolves planned dependencies across npm, crates, PyPI, Go, Maven, NuGet, RubyGems, Packagist, pub, Hex and JSR, with a ready pin, peer conflicts and deprecations. |
| `apply-template.mjs` | Layers baseline templates (CI, lint, test config) onto a project. It never overwrites a file; `--list` shows the templates. |
| `verify-project.mjs` | Derives and runs applicable format, lint, typecheck, test and build gates. `--list` skips gate execution; detection may probe tool versions. |

The helper requires named gate scripts or explicit `--gate` mappings; a generic `check` no longer supplies missing format/lint/type gates. The agent still inspects actual coverage. A planned `--only` selection may omit genuinely inapplicable gates, such as compilation for directly executed JavaScript; it cannot hide missing required checks. A successful `--list` means commands were listed, not executed.

## Troubleshooting

| You see | Fix |
|---|---|
| `verify-project.mjs` exits 1 | A gate failed, timed out, is `missing` or is `not-installed`. Read the gate's `tail` and `hint`, then fix it at its cause or install the tool. |
| A gate is `missing` | Add its required command, or map an inspected composite command with `--gate`. If genuinely inapplicable, record why and use the planned `--only` selection. |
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
- [Web quality](references/web-quality.md) and [state and caching](references/state-and-caching.md): applicable navigation, SEO, performance, asynchronous behavior and cache checks using official guidance.
- [Best-practice research](references/best-practices.md): finding current guidance, checking its applicability and tying it to an observable acceptance check.
- [Backend quality](references/backend-quality.md) and [terminal quality](references/terminal-quality.md): service lifecycle, access and persistence; pipe/TTY contracts, terminal cleanup and recovery.
- [Rust starters](references/stacks-rust.md) and [terminal starters](references/stacks-terminal.md): minimal services versus app frameworks; parsers, prompts and full-screen TUIs.
- [references/](references/): stacks, boilerplates, libraries, integrations and toolchain.
- [Octocode documentation](https://github.com/bgauryy/octocode/blob/main/docs/README.md).
