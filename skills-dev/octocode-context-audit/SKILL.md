---
name: octocode-context-audit
description: "Load before estimating agent startup context, duplicate instructions, Claude usage or MCP schema overhead. Include static measurements that must avoid starting servers."
---

# Context audit

For static or no-startup requests use `--no-probe`. It can identify duplicate skill names and measure file text. Unprobed live MCP schemas are unknown, never zero. Explain what an authorized probe adds. For advice skip execution. Under a word limit aim for half. Count the entire reply and remove repetition.

Run the [audit script](scripts/context-audit.mjs):

```bash
node skills-dev/octocode-context-audit/scripts/context-audit.mjs --workspace <repo> --no-probe
```

- `--workspace` defaults to cwd. Keep `--no-probe` for risky startups. Otherwise each stdio server must finish `initialize` and all `tools/list` pages in 20 s or count as unmeasured (`high`).
- `--days N` selects workspace transcripts by mtime (default 30). Use `--all-projects` only on request.
- Find `context-audit.json` under a fresh `<workspace>/.octocode/octocode-context-audit/<date>-audit-*/`. `--out DIR` risks overwriting a baseline. Use `--json` for stdout, `--html` for `context-audit.html` or `--render <context-audit.json>` to reuse data.

## What it measures

Sizes are characters against `BUDGET` (`scripts/lib/audit-common.mjs`); tokens ≈ characters ÷ 4, not billing.

| Surface | Read from | Flags |
|---|---|---|
| Instructions | Workspace `AGENTS.md`, `CLAUDE.md`, `CLAUDE.local.md`, `GEMINI.md`, `.cursorrules`, Copilot and `.cursor/rules` files; `~/.claude/CLAUDE.md`, `~/.codex/AGENTS.md`, project `MEMORY.md` | Files and always-loaded total over budget (nested files count only in their directory; nested repositories and `.claude/worktrees` skipped) |
| Skills | `~/.claude/skills`, `.claude/skills`, `.agents/skills` | Long descriptions, broken links, one name from several sources |
| MCP | `~/.claude.json` (user, project), `.mcp.json`, `~/.cursor/mcp.json` | Instructions, tool descriptions, schemas and server totals over budget |
| Usage | Claude Code transcripts | Uncalled servers, tools and skills; error rates; shell reads outnumbering research calls. Skipped for Cursor servers and `.agents` skills, and on malformed lines or read failures |

## Act on it

1. Start with `high`. Short inactivity cannot justify deletion. Check routing with `octocode-agentic` and installs with `octocode-skills`.
2. Rerun into a fresh `--out`. Compare size and finding changes via `node skills-dev/octocode-context-audit/scripts/context-audit.mjs --compare <before.json> <after.json>`.
3. Lead with `N findings (high H, medium M, low L)` and report path. Cover every high finding, action and pending user decision (deletion, install). Give counts, sizes and tool names. Never quote prompts or transcripts.

| Finding (severity, area) | Size (~tokens) | Owner file | Repair or reason to keep | Before → after |
|---|---|---|---|---|

After changing a collector, budget or output, run `node --test skills-dev/octocode-context-audit/scripts/tests/*.test.mjs`.
