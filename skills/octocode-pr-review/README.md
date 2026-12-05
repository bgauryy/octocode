# Octocode PR Review

Ask your agent to review a GitHub pull request, or a branch prepared as one. It returns a merge verdict backed by the diff and the code that uses it.

The agent works in steps:

1. Pins the pull request, its head and base revisions and the contracts the diff touches.
2. Ranks changes by consequence: auth, persisted data, public APIs and execution configuration first.
3. Traces each changed contract to its consumers and to a reachable harmful outcome.
4. Tries to clear each suspect with its strongest rival, then runs the smallest applicable checks.
5. Returns `APPROVE`, `COMMENT` or `REQUEST_CHANGES` with findings and gaps.

Asking for a review covers reading source and running local checks. The agent returns the verdict in chat, and posts to GitHub or repairs code only when you ask. It runs remote PR code only in a checkout you provide or with your approval.

The agent follows [SKILL.md](SKILL.md). This page covers setup, configuration, what you get and where it is saved.

## When to use it

- "Review PR 1234 in acme/api and tell me if I can merge."
- "Review my branch against main as if it were a PR."
- "Check this PR's changes to the auth middleware and who depends on them."
- "Does the new test in this PR fail without the fix?"

For how code works or why it changed, use `octocode-research`. For a runtime failure you can reproduce, use `octocode-debugging`.

## Install

```sh
npx -y @octocodeai/octocode-mcp skill install octocode-pr-review --platform codex --project-dir .
```

- `--platform` accepts `pi`, `cursor`, `claude`, `codex`, `opencode`, `copilot`, `gemini` or `all`.
- `--global` installs for every project, and `--dry-run` previews the install.
- See the [skills overview](https://github.com/bgauryy/octocode/blob/main/skills/README.md) and the [CLI guide](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_CLI.md).

## Requirements

| Need | Required | Notes |
|---|---|---|
| Octocode MCP or CLI | Yes | Reads the pull request, its files and patches at the pinned head. See [Octocode MCP](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_MCP.md). |
| GitHub sign-in | For remote PRs | Check with `npx -y @octocodeai/octocode-mcp auth status` or `gh auth status`. See [authentication](https://github.com/bgauryy/octocode/blob/main/docs/AUTHENTICATION.md). |
| `gh` | For CI results and posting | The remote PR recipe reads check runs and statuses with `gh api`. Posting uses `gh pr review`. |
| Node.js | For the scripts | Runs everything in `scripts/`. |
| git | For `test-at-base.mjs` | It adds a temporary detached worktree at the base revision. |

## Configuration

This skill has no settings of its own and no `keys.mjs`; it uses Octocode's [configuration](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md) and your GitHub sign-in. The scripts read no environment variables. Options for `test-at-base.mjs`, set per run:

| Option | What it does | Default |
|---|---|---|
| `--base <rev>` | Base revision: the PR's `baseCommitSha`, or the merge base of a prepared branch. Required. | none |
| `--test <path>` | Test file or directory to carry into the base tree. Repeatable. Required. | none |
| `--cmd "<command>"` | Shell command that runs the tests. Required. | none |
| `--setup "<command>"` | Command run in the base tree first, such as an install or build. | none |
| `--head <rev>` | Refuse unless the checkout's HEAD is this revision. | not checked |
| `--repo <dir>` | Directory inside the checkout to run from. | the current directory |
| `--logs <dir>` | Folder for `setup.log`, `base.log` and `head.log`. | a new folder under `<checkout>/.octocode/tmp/octocode-pr-review/test-at-base/` |

## What you get

The answer leads with the verdict, the main risk and what was verified. Then come the most consequential findings, each with location, evidence, impact and fix, followed by material gaps.

| Verdict | When |
|---|---|
| `REQUEST_CHANGES` | A confirmed finding that violates a supported contract or causes security, data or consumer harm. |
| `COMMENT` | No proven blocker, but affected scope is unread or checks did not run. |
| `APPROVE` | No blocker, affected scope read and applicable checks passed. Non-blocking findings can remain. |

A saved report has the sections Answer, Scope, Findings, Evidence, Gaps and Checks. Findings go in a table with ID, Location, Finding and evidence, Impact, Severity (`Critical`, `High`, `Medium`, `Low`), Confidence (`high`, `medium`, `low`) and Fix. Each check has the result `passed`, `failed`, `skipped` or `unavailable`.

### Where files go

| Path | Contents |
|---|---|
| `<project>/.octocode/octocode-pr-review/<YYYY-MM-DD>-pr-<number>.md` | A saved report. Without a PR: `<YYYY-MM-DD>-review-<branch>.md`. A path you name wins. |
| `<project>/.octocode/tmp/octocode-pr-review/` | Intermediate files and `test-at-base.mjs` logs. Safe to delete. |

`<project>` is the repository root, else the current directory. To view saved reports as HTML, run `node <skill-folder>/scripts/render-report.mjs <project>/.octocode --open`. `<skill-folder>` is where `skill install` put the skill.

## Scripts

Each takes `--help`.

| Script | Purpose |
|---|---|
| `check-verdict.mjs` | Rejects `APPROVE` in a saved review when a finding is marked `(blocking)` or a check failed. Reads only. |
| `test-at-base.mjs` | Runs a test at the base revision and at head. A test that passes at base does not cover the change. |
| `render-report.mjs` | Renders saved Markdown output as one self-contained HTML report. |
| `residue-scan.mjs` | Finds leftover AI tool markers and placeholders in a draft. |

```sh
node <skill-folder>/scripts/check-verdict.mjs <report.md>
node <skill-folder>/scripts/test-at-base.mjs --base <rev> --test <path> --cmd "<command>"
```

## Troubleshooting

| You see | Fix |
|---|---|
| The PR is unreachable or sign-in is missing | Run `npx -y @octocodeai/octocode-mcp auth status` or `gh auth status`, then sign in. |
| `verdictConflict` from `check-verdict.mjs` (exit 1) | The report says `APPROVE` but has a `(blocking)` finding or a failed check. Change the verdict or the finding. |
| `check-verdict.mjs` exits 2 | The file is unreadable, lacks `status`, `## Findings` or `## Checks`, or a Result is not `passed`, `failed`, `skipped` or `unavailable`. |
| `test-at-base.mjs` exits 2 | Invalid arguments, repository, revision or test path. |
| `test-at-base.mjs` exits 1 | The worktree, setup or command failed to start. Read the JSON `error`. |
| `covers` is `false` | The test passes at base, so it does not cover the change. If base failed from missing setup, add `--setup` and read `base.log`. |

More: [remote PR recipe](references/remote-pr.md) and [evidence rules](references/evidence.md).

## Learn more

- [SKILL.md](SKILL.md): the steps the agent follows.
- [output.md](output.md): the findings table and saved reports.
- [references/analyze.md](references/analyze.md): proof by change type and the base-test script.
- [Octocode documentation](https://github.com/bgauryy/octocode/blob/main/docs/README.md) and [security](https://github.com/bgauryy/octocode/blob/main/docs/SECURITY.md).
