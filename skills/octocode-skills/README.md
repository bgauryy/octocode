# Octocode Skills

Find, create, improve, check, install and sync Agent Skills. The agent searches your installed skills and public sources for an existing owner, helps you write or shorten a skill from a template, audits skills with a structural checker, and installs or syncs a skill into your agent hosts. Installing and provider changes happen only with your authorization.

Start with [SKILL.md](SKILL.md), the collection's authoring standard; [output.md](output.md) has result formats. Scripts need only Node (`skill-sync.mjs --resolve-source` also runs `git ls-remote` when a URL's ref is ambiguous); each takes `--help`.

The agent follows [SKILL.md](SKILL.md). This page covers setup, configuration, what you get and where it is saved.

## When to use it

- "Is there already a skill for reviewing pull requests?"
- "Create a skill for our release checklist."
- "Audit this skill folder: do its triggers and links work when installed alone?"
- "Shorten this SKILL.md without losing safeguards."
- "Sync my local skill into Claude, Cursor and Codex."

For a README aimed at readers rather than a skill, use `octocode-documentation`. To set up Octocode itself, use `octocode-get-started`.

## Install

```sh
npx -y @octocodeai/octocode-mcp skill install octocode-skills --platform codex --project-dir .
```

- `--platform` accepts `pi`, `cursor`, `claude`, `codex`, `opencode`, `copilot`, `gemini` or `all`.
- `--global` installs for every project, and `--dry-run` previews the install.
- More: [skills overview](https://github.com/bgauryy/octocode/blob/main/skills/README.md) and [CLI guide](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_CLI.md).

## Requirements

| Need | Required | Notes |
|---|---|---|
| Node.js | Yes | The scripts need only Node. |
| `git` | Only for `skill-sync.mjs --resolve-source` | Runs `git ls-remote` when a URL's ref is ambiguous. |
| Octocode CLI (`octocode-mcp`) | For install | Installing fetched skills uses `npx -y @octocodeai/octocode-mcp skill install --add`; `skill list` and `skill info <name>` find bundled skills. |
| GitHub sign-in | No | Needed only to read private sources. See [authentication](https://github.com/bgauryy/octocode/blob/main/docs/AUTHENTICATION.md). |
| Display | For `render-report.mjs --open` | CI, or Linux with no display, keeps the page closed. |

## Configuration

This skill has no settings of its own and no API keys; it uses Octocode's [configuration](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md) when a skill it handles needs one. Settings it reads or changes:

| Setting | What it does | Default |
|---|---|---|
| `skill-sync.mjs --platforms <list>` | Hosts to sync: `top` (claude, cursor, codex), `all`, or comma-separated ids. | `top` |
| `skill-sync.mjs --project-root <dir>` | Also plans project-scope destinations under `<dir>`. | None |
| `skill-sync.mjs --name <skill-name>` | Destination folder name. | Source folder name |
| `skill-sync.mjs --approve` | Applies the symlink plan. Without it the run is a dry-run plan. | Plan only |
| `skill-sync.mjs --force` | Replaces an existing destination; only with `--approve`. | Off |
| `skill install --global`, `--project-dir <repo>`, `--path <dest>` | Install scope: user, project or custom destination. Use exactly one. | None |
| `skill install --mode symlink\|copy\|auto` | Link vendor folders to `<octocode-home>/skills/<name>`, copy, or use the platform default. | `symlink` |
| `skill-review.mjs --routes` | Show trigger labels, related skills and resource paths. With `--json`, each result includes `skill`, `description`, `labels`, `relatedSkills` and `routes`. | Off |
| `skill-review.mjs --commands`, `--tells`, `--sizes`, `--collections`, `--json` | Extra checks and output form. | Structural checks only |
| `OCTOCODE_HOME` | Home folder for Octocode; `config home` prints the actual one. | `~/.octocode` |

Check a value without printing secrets: `npx -y @octocodeai/octocode-mcp config check KEY` exits 0 when set and 1 when unset. Where a value can live is in [configuration](references/configuration.md). `skill-sync.mjs --list-vendors` prints each host's skill folders.

## What you get

The answer leads with **Ready** or **Needs work** for the checked scope, then findings or changes, evidence, checks run and unchecked areas. Reviews give each finding's location, trigger, impact, smallest repair and deciding check. Discovery returns source, revision, fit, host requirements and license. Install and sync return the destination plan, applied results and conflicts. File existence is not proof that a host activates the skill.

### Where files go

| Path | Contents |
|---|---|
| Your skill's own folder | Authored skills stay in their canonical folder. |
| `<project>/.octocode/octocode-skills/<YYYY-MM-DD>-<slug>.md` | A saved review, when you ask for one or want a handoff. You can name another path. |
| `<octocode-home>/skills/<name>` | Install target that vendor folders link to in the default `symlink` mode. |

To render saved reviews as HTML: `node <skill-folder>/scripts/render-report.mjs <project>/.octocode/octocode-skills --open`.

## Scripts

The agent runs these, and you can run them yourself. Each takes `--help`.

| Script | Purpose |
|---|---|
| `skill-review.mjs` | Checks a skill or a collection: structure, links, routes, optional script flags, writing tells and sizes. |
| `skill-sync.mjs` | Plans or applies symlinks of a local skill into host folders; also lists host folders and resolves a skill source. |
| `render-report.mjs` | Renders saved reviews as one self-contained HTML page. |
| `residue-scan.mjs` | Finds leftover tool markers and tracking parameters in a draft. |

## Troubleshooting

| You see | Fix |
|---|---|
| `link-escapes-skill` | A Markdown link points outside the skill folder, which a standalone install loses. Move the file in or link to a URL. |
| `skill-reference-unknown` | A backticked `octocode-...` name matches no known skill. Fix the name or say "when installed". |
| `command-flag-unknown` (with `--commands`) | A documented flag is missing from the script's `--help`. |
| `skill-review.mjs` exits 1 | At least one ERROR; warnings alone exit 0. |
| `--resolve-source` exits 1 | The URL's branch name has several readings; pick one of the `candidates` whose `remote` is `branch` or `tag`, or ask. |
| `--resolve-source` exits 2 | The source is not a GitHub source or a local skill folder. |
| `skill-sync.mjs` changes nothing | It is a plan until you pass `--approve`. |

More: [run checks](references/run-checks.md), [install](references/install.md) and [sync a local skill](references/sync-skill.md).

## Learn more

- [SKILL.md](SKILL.md): the steps the agent follows.
- [output.md](output.md): result formats and saved reviews.
- [find skills](references/find-skills.md), [write skills](references/write-skills.md), [check skills](references/check-skills.md), [template](references/template.md).
- [Octocode documentation](https://github.com/bgauryy/octocode/blob/main/docs/README.md).
