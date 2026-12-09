# `agents-working-together`

Agent Skill and zero-dependency Node.js CLI for coordinating concurrent coding agents through one compact `WORKBOARD.md` file (`<= 140` lines) with active path claims, FIFO build/bench slots, directed messages, and lessons.

## Install

Requires Node.js `20` or newer (`node:*` built-ins only; no `npm install` needed):

```bash
ln -s /path/to/tinyvscode/skills/agents-working-together ~/.cursor/skills/agents-working-together
```

## Commands

```bash
node scripts/workboard.mjs --help
node scripts/workboard.mjs init --file ./WORKBOARD.md --workspace my-project
node scripts/workboard.mjs status --file ./WORKBOARD.md --peer cursor/ui --paths "crates/tiny-app/src/panels.rs"
node scripts/workboard.mjs claim --file ./WORKBOARD.md --peer cursor/ui --paths "crates/tiny-app/src/panels.rs" --why "Split bottom panel"
node scripts/workboard.mjs slot --file ./WORKBOARD.md --peer cursor/ui --kind build --max 2 -- cargo test -p tiny-app
node scripts/workboard.mjs release --file ./WORKBOARD.md --peer cursor/ui --note "Tests green"
node scripts/workboard.mjs validate --file ./WORKBOARD.md
```
