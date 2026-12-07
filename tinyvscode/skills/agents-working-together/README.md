# agents-working-together

Agent Skill and zero-dependency CLI for coordinating multiple coding agents (Claude Code, Cursor, Codex, terminal sessions) through **one lean Markdown workboard** (`<= 140` lines) with self-contained rules, active file claims, FIFO resource slots, directed peer inbox messages, code reflections, and verified lessons.

## When to use it

Point two or more concurrent sessions at one repository and prompt:

```text
Work together and use WORKBOARD.md for management.
```

Because `WORKBOARD.md` embeds a 5-rule `> **Agent rules` block at the top, every peer learns the claim, slot, inbox, reflection, and lesson rules on its first read — even sessions without this skill installed.

## Installation

```bash
ln -s /path/to/tinyvscode/skills/agents-working-together ~/.cursor/skills/agents-working-together
```

## Requirements

- **Node.js `>= 20`** for atomic CLI updates and FIFO resource slots (`scripts/workboard.mjs` uses `node:*` built-ins only; zero `npm` packages).
- Agents without shell access can still edit individual rows matching `assets/WORKBOARD.template.md`.

## Naming and defaults

| Setting / Path | Default | Purpose |
|---|---|---|
| `<workspace>/WORKBOARD.md` | Default `--file` | Shared root board visible to humans and agents |
| `<workspace>/.octocode/WORKBOARD.md` | Optional `--file` | Git-clean local board when `git status` must stay untouched |
| `build` / `bench` / `regen` slots | `2` / `1` / `1` | Concurrency caps in `## Slots` + `<board>.slots/` |
| `--max-lessons` | `10` | Maximum verified rows retained in `## Lessons` |
| `--max-log` | `20` | Maximum newest-first entries retained in `## Log` |
| `--max-lines` | `140` | Total Markdown line ceiling verified by `validate` |

## CLI commands (`scripts/workboard.mjs`)

```bash
node scripts/workboard.mjs --help
node scripts/workboard.mjs init --file ./WORKBOARD.md --workspace my-project
node scripts/workboard.mjs status --file ./WORKBOARD.md --peer cursor/ui --paths "crates/tiny-app/src/panels.rs"
node scripts/workboard.mjs claim --file ./WORKBOARD.md --peer cursor/ui --paths "crates/tiny-app/src/panels.rs" --why "Split bottom panel"
node scripts/workboard.mjs slot --file ./WORKBOARD.md --peer cursor/ui --kind build --max 2 -- cargo test -p tiny-app
node scripts/workboard.mjs slot --file ./WORKBOARD.md --peer cursor/ui --kind bench --max 1 --quiet -- cargo bench
node scripts/workboard.mjs msg --file ./WORKBOARD.md --from cursor/ui --to claude/lsp --kind review --msg "src/lsp/mod.rs:42: empty range needs min-width wave"
node scripts/workboard.mjs resolve --file ./WORKBOARD.md --id m1 --peer claude/lsp --note "Added 1-char minimum wave + unit test"
node scripts/workboard.mjs learn --file ./WORKBOARD.md --peer cursor/ui --scope Cargo.toml --lesson "Uniform opt-level=s preserves cross-crate LTO" --proof "9.3 MB release binary"
node scripts/workboard.mjs release --file ./WORKBOARD.md --peer cursor/ui --note "148/148 tests green"
node scripts/workboard.mjs compact --file ./WORKBOARD.md --max-log 20 --max-lessons 10
node scripts/workboard.mjs validate --file ./WORKBOARD.md --max-lines 140 --max-log 20 --max-lessons 10
```

Run the test suite:

```bash
node --test scripts/tests/workboard.test.mjs
```

## Troubleshooting

- **Exit code `1` (`Target paths overlap active peer claims`):** Another peer holds a parent folder, child file, or brace-grouped path in `## Claims`. Work on unclaimed files or wait for `free`.
- **Benchmark or startup test fails under load:** Run under `slot --kind bench --max 1 --quiet -- <cmd>` so execution waits until all `build` slots have `0` active holders.
- **`approval` inbox item refuses peer resolution:** `kind = approval` requires human authorization (`--human`) so peers cannot self-approve ceiling or policy changes.

## Links

- Agent Skills specification: [`https://agentskills.io/specification`](https://agentskills.io/specification)
