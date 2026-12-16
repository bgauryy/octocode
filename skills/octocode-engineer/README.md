# Octocode engineer

Ask your agent to design, restructure, review, or clean up code: package and crate boundaries, folder/file hierarchy, protocol contracts, separation of concerns, APIs, data structures, storage, concurrency, refactors, dead code, duplicate helpers, checker suppressions, unused dependencies, and agent residue.

The agent routes from [SKILL.md](SKILL.md) in one hop to the guide matching your task:

1. **Design / choose** — frames workload bounds and invariants, weighs the simplest viable option against its strongest rival across failure paths, and verifies critical-path cost.
2. **Restructure / split** — maps acyclic layer ranks (`to_rank <= from_rank`) and pure-core vs effect-shell boundaries, then migrates in reversible vertical slices.
3. **Review / audit** — traces contracts and data flows, ranks git hotspots with `hotspots.mjs`, and separates confirmed defects from `candidate` findings.
4. **Clean up / debt** — scans literal signals with `scan-signals.mjs`, proves zero live callers with `lspSearch`, removes debt in small batches, and escalates masked errors as SBAR blockers.

## When to use it

- "Split this monolith into a UI-free engine crate and a thin UI shell with clean ports."
- "Choose between a hash map, a B-tree index, and an inverted index for this lookup."
- "Where are the hotspots in this repository, and what do we modularize first?"
- "Remove dead exports, duplicate helpers, unused suppressions, and debug leftovers without breaking behavior."

For how existing code works or why it changed, use `octocode-research`. For a live runtime failure you can reproduce, use `octocode-debugging`. For a merge verdict on a pull request, use `octocode-pr-review`.

## Install

```sh
npx -y @octocodeai/octocode-mcp skill install octocode-engineer --platform codex --project-dir .
```

- `--platform` accepts `pi`, `cursor`, `claude`, `codex`, `opencode`, `copilot`, `gemini`, or `all` (`--global` installs user-wide; `--dry-run` previews).
- See the [skills overview](https://github.com/bgauryy/octocode/blob/main/skills/README.md) and [CLI guide](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_CLI.md).

## Requirements and scripts

Node.js runs the bundled scripts; `git` (read-only) powers `hotspots.mjs` and `scan-signals.mjs --diff`; [Octocode MCP](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_MCP.md) or CLI supplies `lspSearch`, `structureSearch`, `localSearch`, and `graphQuery`.

| Script / path | Purpose |
|---|---|
| `scripts/scan-signals.mjs` | Read-only scanner for dead-code, residue, suppression, test-gaming, and SBAR blocker signals (`--diff`, `--category`, `--list`; exit `1` = candidates printed, `2` = invalid args). |
| `scripts/hotspots.mjs` | Read-only git `commits × complexity` ranker (`--since`, `--complexity indent\|lines`, `--top`). |
| `scripts/render-report.mjs` | Renders saved Markdown reports under `<project>/.octocode/octocode-engineer/` into self-contained HTML. |

## Learn more

- [SKILL.md](SKILL.md), [output.md](output.md), and [references/](references/).
- [Octocode documentation](https://github.com/bgauryy/octocode/blob/main/docs/README.md) and [graph](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_GRAPH.md).
