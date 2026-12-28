# Octocode Hypothesis

Ask “Using only these papers, what remains unexplained?” or “What experiment would separate process startup costs from cache reuse?” You get the closest precedent, the gap and rival predictions. A proposal stops before testing. For an authorized test, the agent records the protocol before collecting outcomes.

For action alternatives, use `octocode-brainstorming`. Either skill works alone. See the [agent instructions](SKILL.md) and [worked example](references/hypothesis-example.md).

## Install

```sh
npx -y @octocodeai/octocode-mcp skill install octocode-hypothesis --platform codex --project-dir .
```

`--platform` accepts `pi`, `cursor`, `claude`, `codex`, `opencode`, `copilot`, `gemini` or `all`. Add `--global` to install for every project. Requirements: Node.js. Optional: `pdftotext`, to check quotes in PDFs, and GitHub sign-in (`npx -y @octocodeai/octocode-mcp auth login`).

## Add search keys (optional)

Without keys, the agent uses its own web tools. Each key you add brings another search engine, and searches run on all of them at once.

| Key | Get one |
|---|---|
| `TAVILY_API_KEY` | [app.tavily.com](https://app.tavily.com/) |
| `EXA_API_KEY` | [dashboard.exa.ai](https://dashboard.exa.ai/) |
| `SERPER_API_KEY` | [serper.dev](https://serper.dev/) |
| `DEEPSEEK_API_KEY` | [platform.deepseek.com/api_keys](https://platform.deepseek.com/api_keys) |

Save a key one of these ways. Humans and agents use the same commands; an agent asks you to paste the value and never prints it.

| Where | How | Applies to |
|---|---|---|
| Home `.env` (recommended) | `npx -y @octocodeai/octocode-mcp config set TAVILY_API_KEY --stdin`, then paste the key | All projects |
| Project `.env` | Add the line `TAVILY_API_KEY=...` to `<project>/.octocode/.env` | This project, if the key is not in your home `.env` |
| MCP client config | `"env": {"TAVILY_API_KEY": "..."}` in the Octocode server entry | That client |
| One command | `TAVILY_API_KEY=... node <skill-folder>/scripts/search.mjs --query "..."` | That run |

Your home `.env` is `~/.octocode/.env`, or `$OCTOCODE_HOME/.env` when that variable is set. Without the CLI, `node <skill-folder>/scripts/keys.mjs set TAVILY_API_KEY --stdin` writes the same file; add `--workspace` to write the project `.env` instead. Keep `.octocode/.env` out of version control.

If one key is set in several places, the first wins: process environment, then home `.env`, then project `.env`. A project can therefore never replace your own key. Run commands from the project root, so the scripts find `.octocode/.env`.

Check which keys are set, and where each comes from, without showing values:

```sh
node <skill-folder>/scripts/keys.mjs list TAVILY_API_KEY EXA_API_KEY SERPER_API_KEY DEEPSEEK_API_KEY
```

To remove a key from the home `.env`, run `npx -y @octocodeai/octocode-mcp config unset TAVILY_API_KEY`.

`<skill-folder>` is where `skill install` put the skill, for example `.agents/skills/octocode-hypothesis`.

### Proxy endpoints (advanced)

To send a vendor's requests through your own gateway, set `TAVILY_BASE_URL`, `EXA_BASE_URL`, `SERPER_BASE_URL` or `DEEPSEEK_BASE_URL`. Set these only in the process environment or your home `.env`, for example with `npx -y @octocodeai/octocode-mcp config set EXA_BASE_URL https://gateway.example.com`. A project `.env` cannot set them, so a cloned repository cannot redirect your key. Each vendor's default URL, request fields and costs: [search APIs](references/search-apis.md).

## What you get

- **The result** distinguishes untested predictions, invalid tests, inconclusive results and claims supported or contradicted under the tested conditions.
- **Hypothesis generation** compares an idea with the closest previous work, explains the remaining gap and proposes a check that separates rival predictions. Ask for ideas only to stop before testing.
- **Research sources** include [scientific papers, web articles and implementation evidence](references/hypothesis-research.md). The skill can use Octocode Research for code and history when installed. A supplied-only request stays within the supplied material.
- **Hypothesis testing:** competing explanations, discriminating predictions, controls, falsifiers and explicit inconclusive outcomes; surviving alternatives remain visible.
- **Proof protocols:** the [menu](references/proof-protocols.md#protocol-menu) selects formal proof, reproducible demonstration, causal/statistical testing or independent corroboration according to the claim. Each argument states its evidence, assumptions and limits.
- **Working files:** `<project>/.octocode/tmp/octocode-hypothesis/<run>/` holds the plan, preserved protocol snapshots, source ledgers, raw POC results and downloads. Safe to delete after the result no longer needs them.
- **Saved report:** `<project>/.octocode/octocode-hypothesis/<date>-<slug>.md`, when you ask for one. View your saved reports as HTML with `node <skill-folder>/scripts/render-report.mjs <project>/.octocode --open`.

## Troubleshooting

| You see | Fix |
|---|---|
| `missingKey` | No key was found. Save one as above, or run from the project root. |
| `keyRejected` | The key is wrong or revoked. Save a new one. |
| `quotaExceeded` | That vendor is out of credits. Top up; the others keep working. |
| `rateLimited` | Wait `retryAfterSeconds`, then retry with fewer queries. |
| DeepSeek HTTP 400 | The query, with its filters, is over 128 characters. Shorten it. |
| A quote is `blocked` or `fetch-failed` | The site refused the fetch. With an Exa or Tavily key, the verifier retries through that vendor's copy of the page. |

More: [search errors](references/research-keys.md), [Octocode configuration](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md).

## Scripts

Each script takes `--help`.

| Script | What it does |
|---|---|
| `check-model.mjs` | Find a [propositional counterexample](references/argument-checks.md) or enumerate [pure Nash equilibria](references/strategic-thinking.md) in a supplied model. |
| `keys.mjs` | Lists, checks and saves the search keys. |
| `search.mjs` | Searches every configured vendor and merges the results. Literal flag queries work as `--query '--no-install'` or `--query=--lang=ts`. |
| `read-page.mjs` | Finds phrases on a page, so quotes are copied exactly. Search CLI flags with `--grep '--no-install'` or `--grep=--lang=ts`; values are literal, including `--help`. |
| `verify-claims.mjs` | Checks that each quote is on its page. |
| `fetch-asset.mjs` | Shows a download plan, then saves PDF or data evidence once approved. |
| `research-tree.mjs` | Validate protocols and results, and list unresolved claims. Add `--routes` to the planner to preview grouped queries without contacting providers. |
| `render-report.mjs`, `residue-scan.mjs` | Render reports as HTML; find tool leftovers in a draft. |

Maintainers: this folder's `package.json` builds `scripts/keys.mjs` from `@octocodeai/config` (`yarn build`). Edit `src/keys.mjs`, not the built file. Run `yarn test` to test.
