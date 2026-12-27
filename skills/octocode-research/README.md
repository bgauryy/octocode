# Octocode Research

Ask your agent how code works or why it changed. The answer cites exact lines, commits or package versions, so you can check each claim.

The agent works in steps:

1. Frames the question, the code and revision to read, and the evidence that can settle it.
2. Picks the source: your local checkout, GitHub or a package registry.
3. Traces behavior from entry point to output and callers, reading the deciding lines.
4. Tries to disprove each important finding with its strongest rival.
5. Answers with the conclusion and confidence first, then each claim beside its source.

The agent follows [SKILL.md](SKILL.md). This page covers setup, configuration, what you get and where it is saved.

## When to use it

- "How does request routing work in this repo?"
- "Why did this function change? Find the commit and the pull request."
- "Who calls `parseConfig`, and what breaks if I change its return type?"
- "Which version of this dependency added the option, and is it affected by a known CVE?"

For dependency paths, cycles or graph-wide impact, use `octocode-graph`. For a reproducible runtime failure, use `octocode-debugging`. For a merge verdict on a pull request, use `octocode-pr-review`.

## Install

```sh
npx -y @octocodeai/octocode-mcp skill install octocode-research --platform codex --project-dir .
```

- `--platform` accepts `pi`, `cursor`, `claude`, `codex`, `opencode`, `copilot`, `gemini` or `all`.
- `--global` installs for every project, and `--dry-run` previews the install.
- See the [skills overview](https://github.com/bgauryy/octocode/blob/main/skills/README.md) and the [CLI guide](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_CLI.md).

## Requirements

| Need | Required | Notes |
|---|---|---|
| Octocode MCP server or CLI | Yes | The skill's search, read, symbol and history tools come from Octocode. See [Octocode MCP](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_MCP.md). |
| Node.js | For the scripts | `render-report.mjs` and `residue-scan.mjs` run on Node. |
| GitHub sign-in | For GitHub sources | Use `npx -y @octocodeai/octocode-mcp auth login`. See [authentication](https://github.com/bgauryy/octocode/blob/main/docs/AUTHENTICATION.md). Local code needs no sign-in. |

## Configuration

This skill has no settings of its own. It uses Octocode's [configuration](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md) and ships no `keys.mjs`. A missing credential or capability is reported as a gap. The agent does not change settings on its own, enable beta tools or replace credentials.

For each setting, the first place that sets it wins:

1. The process environment, or the `env` block of your MCP client.
2. The workspace `.env`: `<project>/.octocode/.env`.
3. Your home `.env`: `<home>/.env`, where `<home>` is `OCTOCODE_HOME` (default `~/.octocode`).
4. The workspace `.octocoderc`, then the home `.octocoderc`.
5. The setting's default.

API keys (GitHub tokens, Tavily, Exa, Serper, DeepSeek, ScrapingAnt) are read in a different order: process environment, then home `.env`, then workspace `.env`, so a repository cannot replace your key. A workspace file cannot set a home-only value: the classification key `OCTOCODE_TYPESAFE_KEY`, `classification.apiHost` or `github.apiUrl`. Provider keys live in `.env` files, not `.octocoderc`.

Check and change values with the Octocode CLI:

```sh
npx -y @octocodeai/octocode-mcp config home            # the Octocode home folder
npx -y @octocodeai/octocode-mcp config check KEY       # exit 0 if set, 1 if not; never prints the value
npx -y @octocodeai/octocode-mcp config list            # every setting: value, source, default
npx -y @octocodeai/octocode-mcp config set KEY --stdin # a secret; keeps it out of shell history
npx -y @octocodeai/octocode-mcp config unset KEY       # fall back to the next source
```

Both `config set` and `config unset` update your home `.env`; full rules: [configuration reference](references/configuration.md).

## What you get

The answer leads with the conclusion and its confidence. Each claim sits beside its exact source link. Material coverage gaps and a next check follow when needed.

| Result | Also includes |
|---|---|
| Decision | Verdict, risk, verification |
| Root cause | Underlying cause, broken contract, fix and verification |
| Refactor | Scope, preserved invariants, changes, verification commands with exit codes |

A saved report uses the status `Confirmed`, `Likely`, `Refuted` or `Open`, with the sections Answer, Scope, Evidence, Gaps and Checks.

### Where files go

| Path | Contents |
|---|---|
| `<project>/.octocode/octocode-research/<YYYY-MM-DD>-<slug>.md` | A saved report. A path you name wins. |
| `<project>/.octocode/tmp/octocode-research/` | Intermediate files. Safe to delete. |

`<project>` is the repository root, else the current directory. To view saved reports as HTML, run `node <skill-folder>/scripts/render-report.mjs <project>/.octocode --open`. `<skill-folder>` is where `skill install` put the skill.

## Scripts

Each takes `--help`.

| Script | Purpose |
|---|---|
| [`plan-reads.mjs`](scripts/plan-reads.mjs) | Plans exact GitHub reads from pinned spans without making network calls. |
| [`rank-sources.mjs`](scripts/rank-sources.mjs) | [Preview, rank and resume](references/rank-sources.md) across papers and code. Check the strongest support and counterexample separately, even when both point to the same source. |
| `render-report.mjs` | Renders saved Markdown output as one self-contained HTML report, or lists reports. |
| `residue-scan.mjs` | Finds leftover AI tool markers, tracking parameters and placeholders in a draft. |

### Plan pinned GitHub reads

Run from the skill directory. Supply inclusive line pairs in `want`. Only include `verified` lines you can still cite from this exact file at this commit. Omit `verified` when uncertain.

```sh
node scripts/plan-reads.mjs <<'JSON'
{"files":[{"owner":"BurntSushi","repo":"ripgrep","commitSha":"e50df40a1967708b9781486b1c017e48040bceb0","path":"README.md","want":[[3,8],[15,15]],"verified":[[5,6]]}]}
JSON
```

The result is an array of [`ghGetFileContent` inputs](references/tool-flow-carry.md#batch-pinned-reads). Run each separately. Here one call requests lines 3–4, 7–8 and 15. An empty array means your verified lines cover every request.

When several queries in one call share a repository and commit, the call carries the owner, repository and SHA once. Pass the entire call to the tool.

To split a large plan, supply `maxQueries` per call and `maxRanges` per file query alongside `files`, using limits from the running tool. The planner applies only the limits you provide. Check actual replies for missing lines and errors. Follow continuations unchanged.

## Troubleshooting

| You see | Fix |
|---|---|
| A tool reply says a credential or capability is missing | Treat it as a gap. Set the key with `config set KEY --stdin` if you want it filled. |
| `lspSearch` refuses fetched code with `errorCode: "policy"` | Language servers can run repository code, so Octocode blocks them on fetched trees. Search the text or AST, or check out the code locally. See [carry across sources](references/tool-flow-carry.md). |
| A reply has `next` | The result has more pages. In the CLI, add `--all-pages` to follow every page. |
| A GitHub tool fails to authenticate | Run `npx -y @octocodeai/octocode-mcp auth status`, then `auth login`. |

## Learn more

- [SKILL.md](SKILL.md): the steps the agent follows.
- [output.md](output.md): the answer format and saved reports.
- [references/](references/): tool routes, evidence rules, proof rules and report formats.
- [Octocode documentation](https://github.com/bgauryy/octocode/blob/main/docs/README.md), [tools](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_TOOLS.md) and [graph](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_GRAPH.md).
