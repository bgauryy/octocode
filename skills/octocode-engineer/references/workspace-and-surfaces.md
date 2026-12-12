Load when splitting a repository into packages or crates, or separating production code from tests, dev scripts, benchmarks, scratch data, and documentation. For intra-package folders and files read [hierarchy and modularity](repository-layouts.md); for inter-package protocols read [boundaries and contracts](concepts-boundaries.md).

# Packages, crates and prod / test / dev / docs separation

## When to split a package or crate

Split into separate crates or workspace packages only when one of these boundaries differs; keep state machines that change in lockstep as modules inside one crate:

| Split axis | Example boundary | Verification |
|---|---|---|
| Dependency & compile isolation | UI-free engine crate (`#![forbid(unsafe_code)]`) vs GUI/windowing shell (`eframe`, Electron, DOM) | `cargo tree` / package graph proves core pulls zero UI or framework deps. |
| Contract vs runtime vs adapters | `core` schemas/limits → `config` contract generator → native engine → thin CLI / IDE / plugin launchers | Adapters contain wiring only, zero duplicated tool or business logic. |
| Runtime target or sandbox | Guest `wasm32` plugin / browser bundle vs native host supervisor | Target-specific `cfg` and manifest dependencies stay confined to their crate. |
| Privilege & secret scope | Credential/keychain store (`tiny-config`) vs untrusted parser or sandbox runner | Secrets (`Zeroizing`) resolve only at the authorized consumer boundary. |

## Separating production, testing, dev tooling and docs

| Surface | Owns | Hard boundary & check |
|---|---|---|
| **Production** (`src/`, `[lib]`, `package.json#files`) | Shipped domain, ports, protocols, and runtime adapters | Zero test fixtures, mocks, benchmark drivers, or `[dev-dependencies]`/`devDependencies` in release builds; gate optional inspection hooks behind off-by-default features (`#[cfg(any(test, feature = "..."))]`). |
| **Unit tests** (`#[cfg(test)]`, colocated `*.test.*`) | Fast, deterministic checks of private module invariants (frozen clocks, work counts, in-memory fakes) | Excluded from production builds/tarballs (`tsconfig.build.json`, `files` allowlist); zero process-global mutation or network calls. |
| **Integration, contract & shared fixtures** (`tests/`, private `test-utils/`) | Cross-crate/package contract suites, subprocess/socket protocol tests, recorded provider fixtures | `Fake*` harnesses and fixtures live in `tests/` or a `publish = false` `test-utils` workspace package — never exported on the default production API. |
| **Dev scripts, benches & scratch** (`scripts/`, `benches/`, `skills-dev/`, `examples/`) | Task runners, lint/size/RSS budget gates, repository automation, and developer skills | Excluded from shipped artifacts (`workspace.exclude`, `publish = false`); write ephemeral probe/test files only to RAII tempdirs or a gitignored workspace scratch folder (`<workspace>/.octocode/tmp/octocode-engineer/`), never `/tmp` litter or tracked folders. |
| **User docs vs Maintainer docs vs Agent rules** | User setup, CLI, and settings (`README.md`, `docs/`); internal architecture, invariants, and ADRs (`ARCHITECTURE.md`); agent contracts (`AGENTS.md`, `SKILL.md`) | One canonical owner per rule (link rather than copy); keep agent instructions out of user `README.md` and setup prose out of `SKILL.md`; validate links, anchors, and runnable commands in CI. |
