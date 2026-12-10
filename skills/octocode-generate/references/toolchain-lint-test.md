Load when choosing a JavaScript or TypeScript lint and format lane, the `typecheck` script, test tools for any ecosystem, or build, packaging and unused-code tools. [Toolchain](toolchain.md) holds the gates per ecosystem, the templates and the version check.

# Toolchain: lint, typecheck, test and build

## Lint and format (JavaScript and TypeScript)

| Lane | Template | Use when | Watch |
|---|---|---|---|
| Framework default | none | The scaffolder set it up: Next.js (ESLint or Biome), Vite React (Oxlint), NestJS (Oxlint + Prettier), Expo (`expo lint`), SvelteKit (`--add eslint prettier`) | Keep its versions and add only the missing pieces: `format-prettier` for `format:check`, a `typecheck` script. Upgrading its linter can break its config's plugins |
| ESLint 10 + typescript-eslint 8 + Prettier 3 | `lint-eslint` | You need ESLint plugins (React hooks, a11y, framework rules) | Flat config only. typescript-eslint declares `typescript <6.1`: pin TypeScript to `check-versions.mjs`'s `fixPeer` (the latest 6.x) |
| Oxlint + Oxfmt | `lint-oxc` | Speed in large repositories; type-aware rules through `oxlint-tsgolint`, which tracks TypeScript 7 | Oxfmt is 0.x: pin it exactly. Oxlint skips files its ignore rules exclude, including a parent `.gitignore` |
| Biome 2 | `lint-biome` | One tool and one config for lint, format and import sorting | Pin exactly; fewer plugin rules than ESLint. Use `rules.preset`; `rules.recommended` is deprecated |
| Vite+ | via `vp create` | A Vite app that wants one CLI (`vp check` = format + lint + types) | Add the gate scripts the [Vite+ row](stacks-web.md#spa-and-content-sites) names |

## TypeScript

Resolve TypeScript and compiler-API consumers together; do not upgrade a starter past its peers. Inspect the actual project graph: a root with `"files": []` and `references` needs a build-mode check or explicit referenced-project checks; `tsc --noEmit` at that root can check nothing. Confirm the installed compiler supports the chosen flags and generate framework route/types first when required. The plain Node.js template is strict and uses erasable syntax with rewritten `.ts` imports; preserve framework-specific configs. See [build quality](build-quality.md) for coverage and current framework guidance.

## Test

| Need | Tool |
|---|---|
| Unit and integration | Keep the starter's runner. Plain Node.js can use `node --test`; use Vitest when its integration is needed. In a Vite app keep `test` options in `vite.config.*` or explicitly merge that config to preserve plugins/aliases |
| Components | Vitest + Testing Library with `happy-dom` or `jsdom`; Vitest browser mode for real browsers |
| End to end | Playwright |
| HTTP mocking | MSW |
| React Native | jest-expo (Expo) or the template's Jest |
| Other ecosystems | `cargo nextest` (+ `cargo test --doc` for libraries), pytest, `go test -race`, `flutter test`, xUnit, JUnit through Gradle, Swift Testing, Minitest or RSpec, Pest, ExUnit |

Test observable feature outcomes and consequential failure paths through public seams. One test may cover several PRD checks; reuse it as the main-flow smoke check when it proves that path. Avoid a duplicate test merely to match a document row. Integration tests follow [integrations](integrations.md); add end-to-end tests for critical journeys or when requested. The first real tests arrive with the first feature; missing required test coverage blocks completion.

## Build, package and unused code

Apps use the framework build. TypeScript libraries can use tsdown (ESM + `.d.ts`), with `publint` and `@arethetypeswrong/cli` for packaging checks; choose export formats from consumer needs. Add Turborepo or Nx only when the workspace needs task coordination. Unused-code tools such as knip or `cargo machete` provide leads; confirm consumers before removal. Follow [build quality](build-quality.md) for bundle budgets, packed-consumer checks, build-cache correctness and production runtime proof.
