Load when deciding whether a skill step belongs in `scripts/` or prose, or when pruning bloated scripts from a skill.

# Code over prose — and pruning unneeded scripts

Prose owns **judgment** (choosing options, scoping risk, interpreting evidence). Scripts own **recurring exact mechanics** that host tools do not already provide. Every script adds bundle weight, CLI surface, and maintenance cost — keep only scripts that pay rent on real agent runs.

| Write & keep a script when the step… | Keep in prose / host tools (delete the script!) when it… |
|---|---|
| Scans, lints, or validates multi-rule repository or skill invariants in one fast pass (`skill-review.mjs`, `scan-signals.mjs`) | Duplicates an existing CLI or MCP tool (`octocode-mcp skill install`, `lspSearch`, `graphQuery`, `knip`, `cargo shear`) |
| Aggregates git/corpus data with exact math an agent cannot eyeball (`hotspots.mjs`) | Forces the agent to dump tool replies or JUnit/LCOV files to disk only to diff or union a handful of items |
| Walks multi-page API cursors, enforces SSRF/network guards, or renders standalone HTML (`render-report.mjs`) | Solves a rare offline curve-fit or textbook equation that fits in a 1-line formula |

## Rules for scripts that earn their place

1. **Zero external runtime setup:** Place ESM code in `scripts/<verb-noun>.mjs` using Node built-ins (or dependencies pre-bundled by the skill's private `package.json`) so standalone installs work immediately. Read keys only through bundled `keys.mjs` (`getKey`).
2. **Self-describing CLI & exit codes:** Support `--help` listing usage, every flag, output shape, side effects, and exit codes (`0` ok, `1` check/finding failure, `2` invalid input). Emit structured JSON on stdout, never print secrets, write temporary files only under `<workspace>/.octocode/tmp/<skill-name>/`, and cover behavior in `scripts/tests/*.test.mjs`.
3. **Route from Markdown without restating code:** Document the exact invocation command and how to interpret exit codes in `SKILL.md` or its 1-hop `references/*.md` guide; `skill-review.mjs --commands` flags unrouted scripts (`script-usage-missing`) and undocumented flags (`command-flag-unknown`).
