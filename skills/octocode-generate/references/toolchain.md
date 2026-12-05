# Toolchain

Load only to choose missing lint, format, typecheck, test, build, hooks or CI tooling. Preserve working starter conventions. [Tool selection](toolchain-lint-test.md) covers lint lanes and tests; [package managers](package-managers.md) covers dependency resolution. `apply-template.mjs --list` lists capabilities: choose gaps, not a mandatory template set. `ci-js` renders the project's explicit gate scripts.

## Gates per ecosystem

Use the relevant ecosystem row; it is a candidate gate map. [Build quality](build-quality.md) owns applicability, coverage and runtime proof. Add missing required gates; explicitly record non-applicable ones and select the planned set with `--only`. Direct-source programs need no invented compile step. Local checks and CI use the same commands.

| Stack (marker) | format | lint | typecheck | test | build | Template |
|---|---|---|---|---|---|---|
| JavaScript (`package.json`) | `format:check` script | `lint` script | `typecheck` when typed | `test` script | `build` when compiling/bundling | `ci-js`; `node-ts` only for TypeScript; a lint lane only when missing |
| Deno (`deno.json`) | `deno fmt --check` | `deno lint` | `deno check` | `deno test -A` | `deno task build` | `deno` |
| Rust (`Cargo.toml`) | `cargo fmt --check` | `cargo clippy -- -D warnings` | compile | `cargo nextest run` | `cargo build` | `rust` |
| Python (`pyproject.toml`) | `ruff format --check` | `ruff check` | mypy, pyright or ty | pytest | `uv build` | `python` |
| Go (`go.mod`) | `gofmt -l` | golangci-lint, else `go vet` | compile | `go test -race` | `go build` | `go` |
| Dart, Flutter (`pubspec.yaml`) | `dart format --set-exit-if-changed` | `analyze --fatal-infos` (also types) | | `flutter test` | `flutter build <platform>` | `flutter` |
| .NET (`.slnx`, `.csproj`) | `dotnet format --verify-no-changes` (also analyzers) | | compile | `dotnet test` (needs a test project) | `dotnet build -warnaserror` | `dotnet` |
| JVM (`build.gradle.kts`, `pom.xml`) | Spotless or ktlint | Android lint, detekt or Checkstyle | compile | `test` | `assemble` / `package` | `gradle` |
| Swift (`Package.swift`) | `swift format lint --strict` (also lint); SwiftLint when configured | | compile | `swift test` | `swift build` | `swift` |
| Ruby (`Gemfile`) | RuboCop or Standard (also lint) | | Sorbet or Steep | `bin/rails test` or RSpec | | Rails generates CI |
| PHP (`composer.json`) | Pint or PHP-CS-Fixer | PHPStan/Larastan or Psalm (also types) | | `php artisan test`, Pest or PHPUnit | | |
| Elixir (`mix.exs`) | `mix format --check-formatted` | `mix credo` | Dialyzer | `mix test` | `mix compile --warnings-as-errors` | |

An Xcode project, a monorepo task or any other custom command: `verify-project.mjs <dir> --gate <gate>=<command>`.

## Rust, Python and Go

- Rust: `rust-toolchain.toml` pins stable with rustfmt and clippy. Add to Cargo.toml (`[workspace.lints]` in a workspace) `[lints.rust] unsafe_code = "forbid"` and `[lints.clippy] all = { level = "warn", priority = -1 }`. CI also runs `cargo deny check` (create `deny.toml` with `cargo deny init`).
- Python: uv manages Python, environments, locking and running. Ruff lints and formats. mypy is the stable type checker default; pyright works too; ty is 0.0.x, use it only by choice.
- Go: golangci-lint v2 (`version: "2"` config) from its release binaries, not `go install`.

## CI, dependencies and hooks

- Every template's workflow has `permissions: contents: read`, cancel-in-progress concurrency, and actions pinned to a commit SHA with the release in a comment, as GitHub's hardening guide recommends. Re-pin workflows a scaffolder generated ([research](research.md#recipe), step 7).
- The `dependabot` template writes `.github/dependabot.yml` with weekly updates for each detected stack and for GitHub Actions. Apply it after the manifests exist.
- CI installs from the one committed lockfile: the command per manager is in [package managers](package-managers.md).
- Hooks are optional and must stay fast: lefthook (any language) or husky + lint-staged.
