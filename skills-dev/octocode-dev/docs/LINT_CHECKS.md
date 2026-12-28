# Lint checks and recorded answers

## Checks
`scripts/`=`skills-dev/octocode-dev/scripts/`.
- **oxlint**: `.oxlintrc.json` (type-aware, warnings denied). Legacy `.oxlintrc.baseline.json` (shrink-only): `scripts/oxlint-baseline.mjs` fails stale/unlisted (`--write` removes only). Core copies both; `dev verify` runs `core-lint-sync.mjs` (fails drift, skips sans sibling).
- **Workspace scripts**: `lint:oxlint`, `lint:own` (none in `mcp-to-cli`), `lint` (both), `verify:own` (`verify` sans oxlint), `test:coverage` (floors; `test:ci`). Typecheck: `tsgo --noEmit` (`tsconfig.base.json`). CI: `lint:ci`, `typecheck:ci`.
- **Clippy ratchet** (`dev lint:rust`, `scripts/rust-lint.mjs`, local; CI `-D warnings`): prod-only bans in `packages/octocode-native/clippy-ratchet.toml` (sleeps, `Vec::truncate`, child procs, HTTP clients, unbounded `fs::read`, non-atomic `fs::write`). `clippy-baseline.json` counts/crate: growth fails naming files, shrink stale until `--write`, `--adopt` adds lints; justify kept sites w/ `#[expect(clippy::disallowed_methods, reason = "...")]` (tests excluded). `clippy.toml` bans apply everywhere (`octocode_test_support::kept` for computed `'static` in tests). Single lints only, not wholesale `pedantic`/`nursery`.
- **Test-enforced**: `module_boundaries` (paths/layers), `no_error_code_is_spelled_as_a_string` (JSON strings).
- **Recorded answers**: mocks replay `test-utils/provider-answers`. `dev answers:record [id,...]` re-records live (`scripts/providers/recorded-plan.mjs`); refuses tokens, private repos, lost trimmed field paths, extra reqs.
- **Tape** (`dev tape`): local cache for GH/registry/git-clone (`.octocode/octocode-dev/tape`, gitignored, owner-readable; omits creds/rate-limits/5xx). `dev tape -- <command>` caches misses; `--offline` fails miss; `--refresh` re-fetches; `--log <file>` logs `recorded|live <status> <method> <url>`; `--shapes [text]` lists endpoints/fields.
