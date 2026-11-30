# Octocode Generate

Ask your agent to build a new app, service, library or project on any platform: web, mobile, desktop, API, CLI or AI agent. You get a working project that passes its own lint, type, test and build gates, plus a design and a plan you approved before anything was built.

The agent works in steps:

1. Asks what you are building, for whom, where it runs, its core features, the target folder, and any mocks or references.
2. Researches the current creational CLI or boilerplate, the closest official example and the SDK usage.
3. Writes `design.md` and `plan.md`, with each row citing its source.
4. Shows you both documents and waits for your approval. Nothing that runs third-party code or writes project files happens before it.
5. Builds with the approved CLI or boilerplate, non-interactively, and adds each feature with a small test.
6. Runs the gates, fixes failures at their cause, and hands over a README run section and an `AGENTS.md`.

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
| Octocode MCP or CLI | Yes | The agent researches GitHub examples through it. See [OCTOCODE_MCP](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_MCP.md). |
| GitHub sign-in | Recommended | Code search needs a login. See [authentication](https://github.com/bgauryy/octocode/blob/main/docs/AUTHENTICATION.md). |
| Network access | Yes | `check-versions.mjs` queries package registries, and scaffolders download templates. |
| The stack's own tools | Per stack | `verify-project.mjs` runs your project's commands. A gate whose tool is not on `PATH` shows as `not-installed`. Gates cover JavaScript, Deno, Rust, Python, Go, Dart, .NET, JVM, Swift, Ruby, PHP and Elixir. |

## Configuration

This skill has no settings of its own and reads no keys; it uses Octocode's [configuration](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md). You choose the target folder and stack in the intake questions, and defaults per project kind are in [presets](references/presets.md). The scripts take these flags:

| Setting | What it does | Default |
|---|---|---|
| `<target>` | The new project folder. | `<workspace>/<slug>` |
| `check-versions.mjs --node <version>` | Node.js version that engines are checked against. | the running Node.js |
| `check-versions.mjs --registry <url>` | npm registry base URL. | `https://registry.npmjs.org` |
| `check-versions.mjs --project <dir>` | Also checks the dependencies that `<dir>/package.json` declares. | not set |
| `apply-template.mjs --pm <name>` | Package manager (`npm`, `pnpm`, `yarn` or `bun`) for template commands. | `npm` |
| `apply-template.mjs --node <version>`, `--java <version>`, `--name <name>` | CI Node.js version, CI JDK version and project name. | `lts/*`, `21`, the target folder name |
| `apply-template.mjs --write` | Applies the changes; without it the script is a dry run. | dry run |
| `verify-project.mjs --only <gates>`, `--gate <gate>=<command>`, `--timeout <seconds>` | Runs chosen gates, overrides a gate's command, and sets the per-gate limit. | all gates, derived commands, 600 s |

## What you get

A project in `<target>` that passes every gate, or a report of the failing gate and its blocker. The agent returns the context folder path, what it created, the gate results, each decision with its evidence, next steps (the dev command and any env to fill) and anything it did not run. It never commits, pushes, deploys or creates cloud resources unasked, keeps `.env` git-ignored with a `.env.example`, and lists any extras a scaffolder adds in the plan.

### Where files go

| Path | Contents |
|---|---|
| `<workspace>/<slug>/` | The new project. |
| `<workspace>/.octocode/octocode-generate/<slug>/context/` | Your mocks, screenshots, specs and links, and the agent's research notes. They stay local. |
| `<workspace>/.octocode/octocode-generate/<slug>/design.md` | Product, flows, screens, style, data model, architecture and API. |
| `<workspace>/.octocode/octocode-generate/<slug>/plan.md` | Stack choices, commands, integrations, env vars, tests and evidence. |

The documents live outside `<target>` because scaffolders refuse a folder that is not empty. Both are marked `Built` at hand-over.

## Scripts

The agent runs these, and you can run them yourself. Each takes `--help`.

| Script | Purpose |
|---|---|
| `detect-workspace.mjs` | Reports the repository, package manager and toolchains found at and above the target. |
| `check-versions.mjs` | Resolves planned dependencies across npm, crates, PyPI, Go, Maven, NuGet, RubyGems, Packagist, pub, Hex and JSR, with a ready pin, peer conflicts and deprecations. |
| `apply-template.mjs` | Layers baseline templates (CI, lint, test config) onto a project. It never overwrites a file; `--list` shows the templates. |
| `verify-project.mjs` | Derives and runs format, lint, typecheck, test and build gates. `--list` runs nothing. |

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
- [references/](references/): stacks, boilerplates, libraries, integrations and toolchain.
- [Octocode documentation](https://github.com/bgauryy/octocode/blob/main/docs/README.md).
