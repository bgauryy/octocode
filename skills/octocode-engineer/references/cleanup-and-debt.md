Load when removing dead code, duplicate helpers, checker suppressions, unused dependencies, test debt, or stale comments/instructions, or when auditing agent residue.

# Cleanup, technical debt and SBAR blockers

## Five-step cleanup loop

1. **Scope & baseline:** Record authorized scope, concurrent edits, and baseline test/lint results before editing (skip baseline runs for report-only audits).
2. **Scan literal candidates:** Run `node <skill-folder>/scripts/scan-signals.mjs [paths] --diff <base>` ([scan-signals.mjs](../scripts/scan-signals.mjs); omit `--diff` for whole paths; `--list` shows signals; exit `1` means candidate rows printed).
3. **Prove absence or equivalence:** Verify zero live consumers with `lspSearch` references (`includeDeclaration: false`), `package.json#exports`, public barrels, CLI/plugin registries, configuration, and persisted wire contracts (an empty text search never proves dead code). Unify duplicates under **one canonical owner** only when semantics, invariants, errors, and change pressure match.
4. **Batch & separate blockers:** Apply proven removals in small reversible batches and regenerate derived files at their owner; keep functional defects out of cleanup batches (below) and defer uncertain items with their settling check. Flag auth, deletion, billing, and public API changes for human review.
5. **Replay checks:** Re-run affected tests, typechecks, and linters; undo or revise any batch that introduces a failure or drops a check.

## SBAR blockers — report, never delete

Deleting these hides broken behavior; escalate in SBAR (`masked failure & location -> intended contract -> affected consumers -> repair`):

- **Error masking (`--category error-masking`):** `empty-catch`, `log-only-catch` without rethrow, `empty-fallback` (`?? []`, sample data on failure), unchecked side effects, `not-implemented-stub` (`todo!`, `pass`), or unbounded retry loops.
- **Test gaming & CI erosion (`--category test-gaming,ci-threshold,weak-oracle`):** `always-true-equality`, `fake-success-exit`, `test-detection` in production code, `grader-patching`, `skipped-test`/`focused-test` hiding a break, lowered `coverage-threshold`, or `ignored-failure` (`continue-on-error`, `|| true`). Strengthen weak oracles (`existence-only-assertion`, zero-assertion tests, fix tests that pass pre-fix in an isolated worktree) rather than deleting them.
- **Supply chain & secrets (`--category supply-chain,credential`):** Registry-absent packages (`artifactSearch` `resolve` → `notFound`), absent methods in locked versions, redacted `credential` hits (report for rotation), `placeholder-credential`, `mutable-ref` (`latest`, `*`), or `insecure-setting` (TLS verify off, `0777`).

## Suppressions, dependencies, test debt and text hygiene

- **Checker suppressions (`--category suppression`):** Convert to self-reporting forms (`#[expect]`, `@ts-expect-error`, ESLint `--report-unused-disable-directives`, ruff `RUF100`, `nolintlint`), test across targets/features, delete unneeded ones, and require an inline `reason` on survivors; never raise complexity thresholds to silence lints.
- **Dependencies:** Use ecosystem analyzers (`graphQuery` `issues` `detectors: ["undeclared-dependency"]`, `cargo shear`, `knip`) and `workspace:*` for internal packages; move test-only packages to dev dependencies and keep CLI/script-referenced tools.
- **Tests, comments & instructions:** Remove `*-2` iteration tests or mirror mocks only after proving behavioral equivalence against public outcomes; keep invariant/safety comments, drop line narration and superseded `todo-marker` rows after consumer checks, and deduplicate `AGENTS.md` instructions without altering trust or permission boundaries.
