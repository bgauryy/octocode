---
name: agents-working-together
description: "Load this skill first when asked to coordinate multiple agents through one shared Markdown file, such as 'work together and use this file for management', or before editing, building, or reviewing in a workspace with active peers. Manages one lean workboard with embedded rules, active claims, resource slots, peer inbox messages, code reflections, and verified lessons."
---

# Agents working together

Coordinate concurrent sessions through **one** lean Markdown workboard (`<= 140` lines) whose top header embeds its own rules so every peer follows the protocol even without this skill installed.

## Resolve the one board file

1. **Explicit path wins**: When the prompt names or attaches a file (`"work together and use @path.md for management"`), use that exact path. Do not create a second board.
2. **Existing board next**: Check `<workspace>/WORKBOARD.md` then `<workspace>/.octocode/WORKBOARD.md`.
3. **Default name**: Create `WORKBOARD.md` (or `.octocode/WORKBOARD.md` when `git status` must stay clean), ASCII `[A-Za-z0-9._-]` with no spaces or timestamps. Layout details: [file structure and naming](references/file-spec.md).

## Turn workflow

Run [workboard.mjs](scripts/workboard.mjs) for lock-safe updates (JSON stdout; exits `0` ok, `1` conflict/validation failure, `2` bad args; `--help` lists flags), or patch single rows matching [WORKBOARD.template.md](assets/WORKBOARD.template.md):

1. **Orient and read inbox**: Initialize if missing, check active claims, slots, and unread `## Inbox` items for `<host/lane>`:
   ```bash
   node <skill-folder>/scripts/workboard.mjs init --file <board.md> --workspace <name>
   node <skill-folder>/scripts/workboard.mjs status --file <board.md> --peer <host/lane> --paths <csv>
   ```
2. **Claim disjoint paths and acquire resource slots**: Lock files before editing; wrap heavy builds, tests, or quiet benchmarks in a slot (or the repository's native slot tool) per [slots and build protocols](references/protocols.md):
   ```bash
   node <skill-folder>/scripts/workboard.mjs claim --file <board.md> --peer <host/lane> --paths <csv> --why "<intent>"
   node <skill-folder>/scripts/workboard.mjs slot --file <board.md> --peer <host/lane> --kind build -- <cmd>
   ```
3. **Message, reflect on peers, and capture lessons**: Send directed `question`/`blocker`/`handoff`/`review` items, resolve handled threads with a check receipt, and store verified traps per [messages, reflection, and lessons](references/reflection-and-learnings.md):
   ```bash
   node <skill-folder>/scripts/workboard.mjs msg --file <board.md> --from <host/lane> --to <peer> --kind review --msg "<file:line>: <risk -> check>"
   node <skill-folder>/scripts/workboard.mjs resolve --file <board.md> --id <mN> --peer <host/lane> --note "<verified fix>"
   node <skill-folder>/scripts/workboard.mjs learn --file <board.md> --peer <host/lane> --scope <path> --lesson "<cause -> rule>" --proof "<check>"
   ```
4. **Release and validate** (`compact` when an older board exceeds caps):
   ```bash
   node <skill-folder>/scripts/workboard.mjs release --file <board.md> --peer <host/lane> --paths <csv> --note "<delta + numbers>"
   node <skill-folder>/scripts/workboard.mjs validate --file <board.md>
   ```

Return the board path, peer ID, released/held claims, slot-gated check numbers, resolved or posted inbox items, and recorded lessons. Done when claims and slots are released and `validate` exits `0`.
