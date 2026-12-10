Load when selecting the starter/toolchain, after scaffolding, and before final verification. Covers lint, types, bundling, packaging and CI across deliverables. [Toolchain](toolchain.md) selects ecosystem commands; this page checks what those commands actually prove.

# Prove source checks and delivered artifacts

## Inspect coverage before trusting gates

Inspect the manifest, task graph, ignores, tsconfig references, test discovery and build config using [Octocode](octocode-quality.md). Compare `verify-project.mjs <target> --list` with that scope. A generic `check` script does not satisfy missing format/lint/type gates; inspect it and map each covered gate explicitly with scripts or `--gate <gate>=<command>`.

Decide applicability before running checks. Directly executed JavaScript may need no compile/bundle or typecheck step; verify its real entry point and tests instead. Record reasons for omitted gates and use `--only <gates>` for the applicable set. Never add a no-op build or omit a required failing gate to report success. `--list` proves discovery, not execution.

Keep one compatible lint/format lane from the starter unless requirements justify changing it. Confirm application sources, tests and relevant workspace packages are included; generated/vendor/build output can be excluded intentionally. Check framework/hooks/accessibility rules where needed. Do not weaken rules, suppress diagnostics, skip files or raise warning limits just to turn a failing check green.

Keep lint, type analysis and production build distinct unless an inspected command genuinely runs all of them. Vite transpilation does not typecheck, and Next.js builds do not automatically lint. Choose type commands for the actual project graph and generated types, not a single universal tsconfig invocation. For workspaces, ensure the root command reaches every required package and respects dependency order.

## Select and verify the artifact

| Deliverable | Bundling/build choice | Evidence from what ships |
|---|---|---|
| Web application | Retain the framework's supported bundler and target/runtime settings. Split heavy optional features when measurements justify it. | Inspect initial/route chunks and duplicated dependencies; verify asset/base URLs, dynamic imports, CSS/fonts and server/client boundaries in production preview. Tie size/loading budgets to the target device/network; a suppressed size warning is not an optimization. |
| Library/package | Choose required module formats, entry points, declarations, assets and external/peer dependencies from consumer needs. | Pack locally using the ecosystem's documented command, inspect included files, then consume the artifact in an isolated fixture. Verify exports/types/styles and supported runtime/import modes; workspace source aliases must not conceal missing shipped files. No registry publication. |
| API/server/CLI | Choose bundled or unbundled delivery from runtime, startup and native-dependency needs; keep runtime assets with the entry point. | Start the built entry or binary, exercise documented routes/commands and failure exits, and verify required runtime dependencies/resources are available outside the source tree. |
| Mobile/desktop/extension/game | Use the platform/framework's target build and asset pipeline. Do not substitute a successful web build for a requested native target. | Inspect the requested target's package/assets/permissions and run available device, simulator or host checks; distinguish unsigned/debug/export proof from release packaging and signing. |
| Monorepo | Reuse its task runner and declared package graph; cache only with correct inputs, outputs and env dependencies. | Required package builds run in dependency order; consumers resolve produced exports and the runtime artifact includes shared packages. Name targets or toolchains not exercised. |

Inspect shipped files and client bundles for accidental private configuration, test fixtures and unintended dependencies. Check source-map policy and environment substitution against the deployment target; keep secrets out of client code. Use an analyzer or compiler manifest to locate actual cost before changing imports or chunking. For a JS library, use the applicable packaging checks from [lint, test and build tools](toolchain-lint-test.md#build-package-and-unused-code).

## Verify in order

1. **Scaffold baseline:** after approved setup, confirm actual tool versions (`detect-workspace.mjs <target>` can probe them), inspect generated commands/config and add missing planned gates. Establish what works before adding product behavior; run only baseline-applicable checks and add real acceptance tests with their features.
2. **First usable journey:** connect UI/command, validation, auth/data and feedback; run its meaningful tests and inspect affected consumers with Octocode. Continue through the planned features without repeating unrelated suites.
3. **Final artifact:** format changes, run full applicable lint/type/test/build gates, then exercise the produced package or production-equivalent runtime. Apply relevant [web](web-quality.md#prove-the-build), [visual](design.md#review-the-rendered-ui), [backend](backend-quality.md) or [terminal](terminal-quality.md) checks; record PRD acceptance outcomes.
4. **Reproducible handoff:** CI and local verification use the same pinned toolchain, package manager, lockfile and commands. Verify a locked install in an isolated permitted environment when claiming install reproducibility; inspect cache keys/outputs. Do not claim CI ran from reading its YAML or publish/deploy to test a build.

Record command, scope/target, build identity and pass/fail/not-run evidence in PRD Validation or the split plan. Keep temporary consumers/archives under `<workspace>/.octocode/tmp/octocode-generate/`; clean up what you created. Missing platforms, credentials or preview tools remain unchecked scope; required unverified outcomes prevent completion.

## Sources to verify at the selected version

Vite [TypeScript/static analysis](https://vite.dev/guide/features#transpile-only) and [production/library build](https://vite.dev/guide/build); Next.js [installation and lint scripts](https://nextjs.org/docs/app/getting-started/installation); TypeScript [project references](https://www.typescriptlang.org/docs/handbook/project-references.html). Sources inspected 2026-12-04; other ecosystems use their official build/package documentation and the catalogs above.
