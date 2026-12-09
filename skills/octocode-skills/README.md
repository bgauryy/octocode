# Octocode Skills

Find, create, improve, audit, rate, install, and sync Agent Skills (`SKILL.md`). The agent routes in one hop from [SKILL.md](SKILL.md) to author concise lobby-map skills, audit structure and agent ergonomics with `skill-review.mjs`, search local and public skill sources safely, and install or symlink skills into agent hosts with your authorization.

## When to use it

- "Is there already a skill for reviewing pull requests?"
- "Create a concise skill for our release checklist."
- "Audit and rate this skill folder: are its routes 1-hop and standalone-ready?"
- "Install or symlink my local skill into Claude, Cursor, and Codex."

For human-facing READMEs or guides, use `octocode-documentation`. To set up Octocode itself, use `octocode-get-started`.

## Install

```sh
npx -y octocode-mcp skill install octocode-skills --platform codex --project-dir .
```

- `--platform` accepts `pi`, `cursor`, `claude`, `codex`, `opencode`, `copilot`, `gemini`, or `all` (`--global` user scope; `--mode symlink|copy|auto`; `--dry-run` preview).
- More: [skills overview](https://github.com/bgauryy/octocode/blob/main/skills/README.md) and [CLI guide](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_CLI.md).

## Requirements and scripts

Node.js runs the bundled scripts; `npx -y octocode-mcp` provides `skill list`, `skill info`, `skill install`, and `ghCloneRepo` ([authentication](https://github.com/bgauryy/octocode/blob/main/docs/AUTHENTICATION.md) is needed only for private GitHub repositories).

| Script / command | Purpose |
|---|---|
| `scripts/skill-review.mjs` | Checks frontmatter, 50-line budgets, 1-hop reachability, standalone link containment (`link-escapes-skill`), documented script flags (`--commands`), writing tells (`--tells`), and byte budgets (`--sizes`). Exit `1` on errors; `0` on warnings only. |
| `scripts/render-report.mjs` | Renders saved Markdown reviews under `<project>/.octocode/octocode-skills/` into a standalone HTML viewer (`--open`). |
| `npx -y octocode-mcp skill install` | Previews (`--dry-run`) and installs or symlinks (`--mode symlink`) local or fetched skills across agent hosts. |

## Troubleshooting

| You see | Fix |
|---|---|
| `link-escapes-skill` | A relative Markdown link leaves the skill folder and breaks standalone installs — bundle the file or use an `https://` URL. |
| `skill-reference-unknown` | A backticked `octocode-...` name matches no skill in the run — fix the name or add `"when installed"`. |
| `command-flag-unknown` (`--commands`) | A flag shown in Markdown is missing from the script's `--help` output. |

## Learn more

- [SKILL.md](SKILL.md), [output.md](output.md), and [references/](references/).
- [Octocode documentation](https://github.com/bgauryy/octocode/blob/main/docs/README.md).
