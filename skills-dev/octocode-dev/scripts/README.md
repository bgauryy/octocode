# Scripts

[dev.mjs](dev.mjs) (`--help`). Tests: `dev test:scripts` (`*.test.mjs`, `providers/*.test.mjs`).

| Script | Task or use |
|---|---|
| [gates](gates.mjs), [dedupe](dedupe-deps.mjs) | `gates`, `deps:dedupe` |
| [contracts](contracts-regen.mjs), [core-build](core-build.mjs) | `contracts:regen` (locked, builds core) |
| [lint-sync](core-lint-sync.mjs), [oxlint](oxlint-baseline.mjs) | `verify`/`check`; `--write` prunes |
| [rust-lint](rust-lint.mjs), [rust-quality](rust-quality.mjs) | `lint:rust`, `rust:tools`, `fuzz:smoke`, `fuzz`, `miri`, `llvm-lines` |
| [health](workspace-health.mjs) | `build`, `test`, `verify`, `health:*`, `check-outputs` |
| [docs-verify](docs-verify.mjs), [pinned-links](docs-pinned-links.mjs), [vocabulary](check-vocabulary.mjs) | `docs:verify`; [exceptions](vocabulary-exceptions.json) |
| [research-guidance](check-research-guidance.mjs) | doc/skill CLI examples |
| [setup](dev-setup.mjs), [resolution](dev-resolution-contract.mjs), [prepublish](prepublish.mjs) | `setup`, `prepublish` (`--package <name>`) |
| [tool-inventory.mjs](tool-inventory.mjs) | `<tool> [--json]`, `--schema-diff <old>`, `--sizes` ([audit](../docs/TOOL_QUALITY.md#audit-a-tool-end-to-end)) |
| [GitHub benchmark](../../../packages/octocode-benchmark/SKILL.md) | [Paired local runs](../../../packages/octocode-benchmark/README.md) with default Octocode MCP and direct gh CLI |
| [pin](pin.mjs), [walk](walk.mjs) | `dev pin`; `dev walk <tool> '<json>'` |
| [e2e](e2e.mjs), [e2e/](e2e/) | `dev e2e [--bin <p>] [--tier local\|github\|all] [--only <t>] [--offline\|--live]` |
| [freshness](artifact-freshness.mjs) | native version + fingerprint |
| [brew](brew-formula.mjs), [lsp-lock](lsp-lock.mjs) | `brew:formula`, `lsp:lock` |
| [release-channels.mjs](release-channels.mjs) | `channels` ([promotion](../../../packages/octocode-native/docs/PUBLISHING.md#after-promotion)) |
| [package-build.mjs](package-build.mjs) | `node scripts/package-build.mjs docs\|stage <outDir>` (`docs/` vs skills+docs; `octocode-mcp` build/prepack) |
| `profile/profile.py` | `profile` (gitignored) |
| [providers/tape.mjs](providers/tape.mjs) | `dev tape [--offline\|--refresh] [--log <f>] -- <cmd>`, `--shapes [t]` ([docs](../docs/LINT_CHECKS.md)) |
| [record](providers/record.mjs) | `answers:record` ([plan](providers/recorded-plan.mjs)) |

Root: `../../..` (`../../../..` in `lib/`).
