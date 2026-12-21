---
name: octocode-dev
description: "Load first for Octocode monorepo commands, skill checks, builds, tests, lint, releases, dev work, cloud sessions."
---
# Octocode Dev

Commands-only/advice: return commands only without executing; verify task names first. Else give cwd+checks. Define `dev`/`octo` at root ([AGENTS.md](../../AGENTS.md#work-locally)).

## Request flow
1. Owner/callers/tests ([code](docs/DEVELOPMENT.md#where-code-lives)).
2. Repro (failing test or cmd+output).
3. Fix owner, drop dead code, note lessons.
4. Run [task runner](#task-runner); stop green.
5. Report checks/gaps ([AGENTS.md](../../AGENTS.md#report-to-the-user)). Owner owns local git; cloud: 1 PR/req.

## Task runner
[dev](scripts/dev.mjs) `--help` (extra args->last step); [scripts](scripts/README.md).

|When|Run|
|---|---|
|1 crate|`dev test:dev --crate <name> [--lib] -- <filter>` (`octocode-` opt; `crates/runtime`=`native`)|
|Handoff/Rust|`dev check`+test; Rust: `dev lint:rust`|
|Skill/doc edit (even wording-only)|Both `dev skills:check` and `dev docs:verify`|
|Cross-pkg/release|`dev verify` / `dev gates`|
|Post-build|[CHECKS.md](../../packages/octocode-benchmark/CHECKS.md) (direct calls, no harness)|

## Build constraints
Format edited files only (`dev format` spans repo). `dev profile --build`/`cargo dev-test`/`bacon` bypass slots. Match `test:rust` features/pkgs. `tools-shared`/`runtime-base`/`github` edits test consumers. Regen pre [inv](scripts/tool-inventory.mjs).

## Read next
- Docs: crates/contracts [DEVELOPMENT.md](docs/DEVELOPMENT.md), builds/tools [RUST_BUILDS.md](docs/RUST_BUILDS.md), lint/tape [LINT_CHECKS.md](docs/LINT_CHECKS.md), [PROFILING.md](docs/PROFILING.md), rules/audit [TOOL_QUALITY.md](docs/TOOL_QUALITY.md), matrix [TOOL_CHECKS.md](docs/TOOL_CHECKS.md), [ADDING_CONFIG.md](docs/ADDING_CONFIG.md), [CONFIG_ENVIRONMENT.md](docs/CONFIG_ENVIRONMENT.md), [CONFIG_CREDENTIALS.md](docs/CONFIG_CREDENTIALS.md), [SCRAPING_MAINTENANCE.md](docs/SCRAPING_MAINTENANCE.md), [orchestration](references/orchestration.md), `octocode-graph-dev`.
- Build: [setup](scripts/dev-setup.mjs) [resolution](scripts/dev-resolution-contract.mjs) [workspaces](scripts/workspace-health.mjs) [package-build](scripts/package-build.mjs) [freshness](scripts/artifact-freshness.mjs) [core-build](scripts/core-build.mjs) [regen](scripts/contracts-regen.mjs)
- Check: [lint-sync](scripts/core-lint-sync.mjs) [oxlint](scripts/oxlint-baseline.mjs) [rust-lint](scripts/rust-lint.mjs) [rust-quality](scripts/rust-quality.mjs) [lsp-lock](scripts/lsp-lock.mjs) [dedupe](scripts/dedupe-deps.mjs) [e2e](scripts/e2e.mjs)
- Docs/Rel: [pinned-links](scripts/docs-pinned-links.mjs) [vocab](scripts/check-vocabulary.mjs) [guidance](scripts/check-research-guidance.mjs) [walk](scripts/walk.mjs) [docs-verify](scripts/docs-verify.mjs) [pin](scripts/pin.mjs) [gates](scripts/gates.mjs) [prepublish](scripts/prepublish.mjs) [brew](scripts/brew-formula.mjs) [channels](scripts/release-channels.mjs)
