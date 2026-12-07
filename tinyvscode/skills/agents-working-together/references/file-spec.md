Load when choosing a board filename, creating or migrating a board manually, or checking section caps.

# File structure and naming

One shared workspace uses **one** coordination file so sessions across Claude, Cursor, Codex, and terminal tools share one live record.

## Naming hierarchy

| Situation | Path | Why |
|---|---|---|
| User names or attaches a file | Exact path given | Prevents split-brain boards when peers already watch that file |
| Visible shared board | `<workspace>/WORKBOARD.md` | Short, tab-completable, obvious in the tree |
| Git-clean local coordination | `<workspace>/.octocode/WORKBOARD.md` | Leaves `git status` untouched while shared on disk |
| Isolated monorepo package | `<subdir>/WORKBOARD.md` | Scopes claims and slots to one independent subproject |

Keep filenames ASCII `[A-Za-z0-9._-]` with no spaces, trailing spaces before `.md`, sentence-long titles, dates, or session IDs.

## Sections and line budgets (`<= 140` lines total)

Copy [WORKBOARD.template.md](../assets/WORKBOARD.template.md) when creating a board without the CLI. Lines 3–8 (`> **Agent rules`) stay intact at the top so peers without this skill learn the rules on first read:

| Section | Row shape | Retention rule |
|---|---|---|
| `# Workboard` + `> **Agent rules` | Title + 5 numbered rules | Static self-onboarding header (`8` lines) |
| `## Peers` | `\| <host>/<lane> \| <scope> \| <contact> \|` | Active sessions only; remove row when leaving |
| `## Slots` | `\| <kind> (used/max) \| <holders> \| <rule> \|` | Live capacity (`build` `2`, `bench` `1`, `regen` `1`); cleared on exit |
| `## Claims` | `\| <paths> \| <peer> \| HH:MM \| <intent> \|` | **Active file locks only.** Delete row on release (`0` `free` rows) |
| `## Inbox` | `\| mN \| <from> -> <to> \| <kind> \| <msg> \|` | **Open threads only.** Delete row on `resolve` (moves 1 line to `Log`) |
| `## Contracts` | `\| <owner> \| <signature/decision> \| <notes> \|` | Public APIs callers rely on + settled owner budgets |
| `## Lessons` | `\| <scope> \| <cause -> rule> \| <proof / peer> \|` | Verified non-obvious traps only, capped at **`<= 10` rows** |
| `## Queue` | `- [ ] <owner\|open>: <task + check>` | Remaining work; remove `[x]` items after final gates |
| `## Log` | `- HH:MM <peer>: <1-line delta + numbers>` | **Newest first, 1 line per event, max `20` lines** |

## Anti-bloat discipline

- Put multi-line logs, repro outputs, and screenshots under `.octocode/tmp/agents-working-together/` and cite only summary numbers on the board.
- Run `node <skill-folder>/scripts/workboard.mjs compact --file <board.md>` whenever an older board accumulates finished claims, dead slot PIDs, or more than `20` log lines.
