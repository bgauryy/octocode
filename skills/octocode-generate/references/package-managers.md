# Package managers

Load when choosing a package manager or resolving selected dependencies. Existing conventions win: inspect `packageManager`, `devEngines`, lockfiles and CI. Multiple lockfiles need ownership research; ask only if it remains ambiguous, and never delete one just to remove the ambiguity.

## JavaScript

| Manager | Use when | Watch out |
|---|---|---|
| npm | Zero setup, ships with Node, simplest CI; small single-package projects | Slower installs; hoisted `node_modules` hides undeclared imports |
| pnpm | Multi-package workspaces or projects needing strict isolated `node_modules`, catalogs and content-addressed storage; `minimumReleaseAge` can hold back fresh versions | For a small single package with no existing convention, npm avoids extra setup. A tool assuming hoisting may need `public-hoist-pattern`; verify settings at the selected version |
| Yarn (Berry, 4.x) | The repository already uses it; Plug'n'Play zero-installs or constraints are wanted | Needs Corepack, which Node.js stopped distributing in v25: `npm install --global corepack && corepack enable` |
| Bun | The app runs on Bun (`Bun.serve`, `bun test`), or install speed dominates; workspaces, catalogs, isolated installs for new workspaces | Runtime gaps for some Node APIs and native addons: check each dependency; pin the Bun version in CI |

Pin the manager in `"packageManager": "<name>@<version>"` and Node in `.nvmrc` or `engines`. Include the chosen manager's authoritative lockfile; this does not authorize a git commit.

| Task | npm | pnpm | Yarn | Bun |
|---|---|---|---|---|
| Install from lockfile (CI) | `npm ci` | `pnpm install --frozen-lockfile` | `yarn install --immutable` | `bun install --frozen-lockfile` |
| Add dev dependency | `npm i -D x` | `pnpm add -D x` | `yarn add -D x` | `bun add -d x` |
| Run a script named by `script` in package.json | `npm run "$script"` | `pnpm run "$script"` | `yarn run "$script"` | `bun run "$script"` |
| One-off binary | `npx -y x` | `pnpm dlx x` | `yarn dlx x` | `bunx x` |
| Scaffold | `npm create x@latest` | `pnpm create x` | `yarn create x` | `bun create x` |
| Workspaces | `workspaces` in package.json | `pnpm-workspace.yaml` | `workspaces` in package.json | `workspaces` in package.json |

## Other ecosystems

| Ecosystem | Manager | Lock and pin | Workspaces |
|---|---|---|---|
| Rust | Cargo | `Cargo.lock` (commit it for apps and libraries); `cargo --locked` in CI; toolchain in `rust-toolchain.toml` | `[workspace]` members and `[workspace.dependencies]` |
| Python | uv (manages Python too) | `uv.lock`; Python in `.python-version`; `uv sync --locked` in CI | `[tool.uv.workspace]` |
| Go | Go modules | `go.sum`; Go version in `go.mod` (`go` and `toolchain` lines) | `go.work` |
| Deno | Deno (npm and JSR packages) | `deno.lock`; CI `deno ci` | `workspace` in `deno.json` |
| Dart, Flutter | pub | `pubspec.lock`; SDK constraint in `pubspec.yaml` | `workspace:` in the root `pubspec.yaml` |
| .NET | NuGet through `dotnet` | `packages.lock.json` when `RestorePackagesWithLockFile` is on; SDK in `global.json` | `.slnx` solution; `Directory.Packages.props` for central versions |
| JVM | Gradle (Kotlin DSL) or Maven | Commit the wrapper (`gradlew`, `mvnw`); versions in `gradle/libs.versions.toml` | `settings.gradle.kts` `include(...)`; Maven modules |
| Swift | Swift Package Manager | `Package.resolved` | Local packages in `Package.swift` |
| Ruby | Bundler | `Gemfile.lock`; Ruby in `.ruby-version` | — |
| PHP | Composer | `composer.lock` | Path repositories |
| Elixir | Mix (Hex) | `mix.lock` | Umbrella apps |

Poetry, pip-tools and Conda remain valid where a repository already uses them; do not migrate unasked.

## Resolve dependencies once

Run `check-versions.mjs [--project <target>] <specs>` on the selected runtime/dev dependencies; skip it if none are added or unresolved. `--help` lists supported registries and spec syntax. Record pins, conflicts and deprecations; add reported `missingPeers` for Yarn. A permitted package-manager dry run settles transitive peers. Recheck when the dependency set or relevant compatibility changes, not at every workflow step.
