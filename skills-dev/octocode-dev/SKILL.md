---
name: octocode-dev
description: "Load this skill first when asked to choose Octocode monorepo commands, validate edited skills, build, test, lint or release the repo. Use for development work and cloud sessions."
---

# Octocode Dev

For commands only, return just the commands. Otherwise include the working directory and required checks. Skip execution for advice. Verify the task name before suggesting a command. From repository root define `dev` and `octo` per [AGENTS.md](../../AGENTS.md#work-locally).

## Request flow

1. Find the owner, callers and tests ([where code lives](docs/DEVELOPMENT.md#where-code-lives)).
2. Reproduce defects with a failing test or record the command and output.
3. Fix the owner, remove dead code and document reusable lessons.
4. Validate the interface ([task runner](#task-runner)); stop when it passes.
5. Report checks, passing state and gaps ([AGENTS.md](../../AGENTS.md#report-to-the-user)). Leave local git writes to the owner. In cloud sessions open one PR per request from your branch and push follow-ups there.

## Task runner

[dev](scripts/dev.mjs) `--help` lists tasks. Extra args reach the last step. See [scripts/README.md](scripts/README.md) for scripts.

| When | Run |
|---|---|
| One crate's tests | `dev test:dev --crate <name> [--lib] -- <filter>`: the package name with or without `octocode-`; `crates/runtime` is `native` |
| Handing over a change | `dev check` (static only) with a focused test; Rust alone: `dev lint:rust` |
| Any skill or documentation edit, including wording only | Run both `dev skills:check` and `dev docs:verify` |
| Cross-package handoff | `dev verify` |
| Release candidate, end of a multi-agent round | `dev gates` |
| Behavior after a build | [CHECKS.md](../../packages/octocode-benchmark/CHECKS.md): direct calls judged by reading, no harness scripts |

## Build constraints

- Format only edited files. `dev format` runs across workspaces. `dev profile --build`, `cargo dev-test` and `bacon` bypass build slots. Match `test:rust` features and package selection to avoid duplicate builds.
- Changes in `tools-shared`, `runtime-base` or `github` also run their consumers’ tests. Regenerate contracts before [tool inventory](scripts/tool-inventory.mjs).

## Read next

- Crates and contracts [DEVELOPMENT.md](docs/DEVELOPMENT.md), Rust tools [RUST_BUILDS.md](docs/RUST_BUILDS.md), lint [LINT_CHECKS.md](docs/LINT_CHECKS.md), profiling [PROFILING.md](docs/PROFILING.md).
- Tool changes [TOOL_QUALITY.md](docs/TOOL_QUALITY.md) and test matrix [TOOL_CHECKS.md](docs/TOOL_CHECKS.md).
- Settings [ADDING_CONFIG.md](docs/ADDING_CONFIG.md), sources and environment [CONFIG_ENVIRONMENT.md](docs/CONFIG_ENVIRONMENT.md), credentials [CONFIG_CREDENTIALS.md](docs/CONFIG_CREDENTIALS.md).
- Scraping scripts or providers [SCRAPING_MAINTENANCE.md](docs/SCRAPING_MAINTENANCE.md).
- Multiple agents [orchestration](references/orchestration.md).
- Graph engine or battery — `octocode-graph-dev`.

Run tasks through `dev`. For maintenance only use the following scripts.
- Build — [setup](scripts/dev-setup.mjs), [resolution](scripts/dev-resolution-contract.mjs), [workspaces](scripts/workspace-health.mjs), [packages](scripts/package-build.mjs), [freshness](scripts/artifact-freshness.mjs), [core](scripts/core-build.mjs) or [contracts](scripts/contracts-regen.mjs).
- Checks — [core lint](scripts/core-lint-sync.mjs), [baseline](scripts/oxlint-baseline.mjs), [Rust lint](scripts/rust-lint.mjs), [quality](scripts/rust-quality.mjs), [LSP lock](scripts/lsp-lock.mjs), [dependencies](scripts/dedupe-deps.mjs) or [end to end](scripts/e2e.mjs).
- Docs — [links](scripts/docs-pinned-links.mjs), [vocabulary](scripts/check-vocabulary.mjs), [examples](scripts/check-research-guidance.mjs), [walk](scripts/walk.mjs) and [verification](scripts/docs-verify.mjs).
- Release — [pin](scripts/pin.mjs), [gates](scripts/gates.mjs), [prepublish](scripts/prepublish.mjs) or [Homebrew](scripts/brew-formula.mjs).
