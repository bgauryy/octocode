# Octocode Scraping

Ask your agent to extract text, prices, tables or links from public web pages, or to crawl a site. It fetches the pages into a saved session on disk, searches that session, and answers with rows that cite the saved source.

The agent works in steps:

1. Pins the facts you want, the allowed scope and the output format.
2. Fetches one URL over direct HTTP by default (`fetch.mjs`). It adds a local-browser render or a paid hosted provider only when the evidence needs it.
3. Inspects and searches the session (`corpus-inspect.mjs`, `corpus-find.mjs`).
4. Answers with verified source spans, or reports the gaps.

The agent follows [SKILL.md](SKILL.md). This page covers setup, configuration, what you get and where it is saved.

## When to use it

- "Get the name and price of every product on this listing page."
- "Crawl the docs site and find every page that mentions rate limits."
- "Extract the table on this page as CSV and cite where each row came from."
- "Page two of that session is missing text; find it in the browser capture."

For claims about code or packages, use `octocode-research`. For live browser work, such as clicks and logins, the agent uses `octocode-chrome-devtools` and feeds the capture back into the session.

## Install

```sh
npx -y octocode-mcp skill install octocode-scraping --platform codex --project-dir .
```

- `--platform` accepts `pi`, `cursor`, `claude`, `codex`, `opencode`, `copilot`, `gemini` or `all`.
- `--global` installs for every project, and `--dry-run` previews the install.
- See the [skills overview](https://github.com/bgauryy/octocode/blob/main/skills/README.md) and the [CLI guide](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_CLI.md).

## Requirements

| Need | Required | Notes |
|---|---|---|
| Node.js | Yes | Runs the scripts in `scripts/`. |
| ScrapingAnt API key (`SCRAPING_ANT`) | No | Only for the hosted provider and for the `markdown`, `extended` and `extract` modes. Direct and local-browser fetches need no key. |
| A local Chrome with remote debugging | No | For `--provider cdp` (local render) and the [browser handoff](references/browser-scraping.md). The `octocode-chrome-devtools` skill owns the live browser; this skill keeps the corpus. |
| `clasify` tool and a TypeSafe key | No | Lets the agent triage large captures by meaning ([classify captures](references/classify-captures.md)). |
| GitHub access | No | The scripts do not use GitHub. |

## Configuration

All settings are optional. `scripts/keys.mjs` lists these keys. Its scripts here read only `SCRAPING_ANT`, through `getKey` (`provider-usage.mjs`, `fetch.mjs`). The others appear in the list because the same lookup serves other skills.

| Setting | What it does | Default |
|---|---|---|
| `SCRAPING_ANT` | ScrapingAnt API credential used by this skill. Enables `--provider scrapingant` and the non-`html` modes. | not set |
| `TAVILY_API_KEY` | Tavily search credential, used by `octocode-brainstorming`. Not read by this skill's scripts. | not set |
| `EXA_API_KEY` | Exa search credential, used by `octocode-brainstorming`. Not read by this skill's scripts. | not set |
| `SERPER_API_KEY` | Serper search credential, used by `octocode-brainstorming`. Not read by this skill's scripts. | not set |
| `DEEPSEEK_API_KEY` | DeepSeek search credential, used by `octocode-brainstorming`. Not read by this skill's scripts. | not set |
| `GH_TOKEN` | GitHub CLI token. Not read by this skill's scripts. | not set |
| `GITHUB_TOKEN` | GitHub Actions token. Not read by this skill's scripts. | not set |
| `OCTOCODE_TYPESAFE_KEY` | TypeSafe classification key. A nonblank value exposes `clasify` and the read-tool classifiers in MCP and the CLI; without one, a CLI `clasify` call says where to get a key. | not set |
| `OCTOCODE_HOME` | Folder that holds your home `.env`. | `~/.octocode` |
| `CI`, `DISPLAY`, `WAYLAND_DISPLAY` | Read by `render-report.mjs`: the page stays closed in CI, or on Linux without a display. | not set |
| `TMPDIR` | Where the `--provider cdp` fetch writes its temporary page body (mode `0600`). | the system temp folder |

Per-run flags matter more than persistent settings. The main ones, from `fetch.mjs --help`:

| Flag | What it does |
|---|---|
| `--provider scrapingant\|direct\|cdp` | Route. `direct` is the default; a non-`html` `--mode` implies `scrapingant` and fails early without the key. |
| `--mode html\|markdown\|extended\|extract` | Output mode. `--extract-properties <text>` goes with `extract`. |
| `--max-credits <n>` | Hosted credit cap for the run. The agent passes it on every hosted run, after you approve the spend. |
| `--crawl --max-pages <n>` | Same-host crawl. Add `--follow pagination`, `--sitemap`, `--delay-ms <n>` or `--span-hosts` (linked hosts; needs your authorization). |
| `--allow-private-host` | Exempts only the `--url` origin from the private, local and link-local host refusal; for a local dev server you name. |
| `--session <id> [--append]` | Resumes a session or adds pages to it. |
| `--out <dir>` | Output folder, under `<project>/.octocode/`. |
| `--no-raw`, `--max-raw-bytes`, `--max-text-bytes`, `--chunk-bytes` | Capture limits. |
| `--cdp-port`, `--cdp-wait-ms`, `--wait-for`, `--wait-text` | Local-browser readiness. `--cdp-stealth` is an experiment; native is the default. |
| `--browser`, `--proxy-type`, `--proxy-country`, `--block-resource` | Hosted-provider options. |

### Where settings live

For each key, the first place that sets it wins:

1. The process environment, or the `env` block of your MCP client.
2. Your home `.env`: `~/.octocode/.env`, or `$OCTOCODE_HOME/.env`.
3. The workspace `.env`: `<project>/.octocode/.env`, where `<project>` is the folder you run in.

A workspace file only fills a key you have not set globally, and never sets a home-only value, so a cloned repository cannot swap in its own key. Run the scripts from the project root. Full rules: [configuration](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md) and [shared handling](references/configuration.md).

### Set a key

Run these from your project root. `<skill-folder>` is the folder where `skill install` put the skill.

```sh
node <skill-folder>/scripts/keys.mjs set SCRAPING_ANT --stdin              # paste or pipe the key; saved to ~/.octocode/.env
node <skill-folder>/scripts/keys.mjs set SCRAPING_ANT --stdin --workspace  # saved to <project>/.octocode/.env instead
node <skill-folder>/scripts/keys.mjs list SCRAPING_ANT                     # set or missing, and where from
node <skill-folder>/scripts/provider-usage.mjs --check                     # offline: reports only whether SCRAPING_ANT is set
node <skill-folder>/scripts/provider-usage.mjs                             # plan and remaining credits from ScrapingAnt
```

The Octocode CLI does the same with `npx -y octocode-mcp config set SCRAPING_ANT --stdin`. Use `config check` to test whether a key is set and `config unset` to remove it. `keys.mjs` never prints a value.

### Get a key

| Setting | Sign up |
|---|---|
| `SCRAPING_ANT` | [app.scrapingant.com](https://app.scrapingant.com/) (API docs: [docs.scrapingant.com](https://docs.scrapingant.com/)) |
| `TAVILY_API_KEY` | [app.tavily.com](https://app.tavily.com/) |
| `EXA_API_KEY` | [dashboard.exa.ai](https://dashboard.exa.ai/) |
| `SERPER_API_KEY` | [serper.dev](https://serper.dev/) |
| `DEEPSEEK_API_KEY` | [platform.deepseek.com/api_keys](https://platform.deepseek.com/api_keys) |
| `OCTOCODE_TYPESAFE_KEY` | [docs.typesafe.ai](https://docs.typesafe.ai/introduction) |
| `GH_TOKEN`, `GITHUB_TOKEN` | no URL in `keys.mjs`; see [authentication](https://github.com/bgauryy/octocode/blob/main/docs/AUTHENTICATION.md) |

ScrapingAnt bills by credit, so check its pricing page. How the credit cap works: [providers](references/providers.md#scrapingant).

## What you get

The answer leads with the result and its confidence (verified: span read; partial; inferred), each claim beside its source URL and saved file path. Coverage and blocked or unread scope follow. A saved report has the status `Complete`, `Partial` or `Blocked` and the sections Answer, Pages covered, Blocked or unread and Session.

### Where files go

| Path | Contents |
|---|---|
| `<project>/.octocode/octocode-scraping/tmp/<sessionId>/` | A session: `AGENT_INDEX.json`, `sources.jsonl`, `pages/`, `text/`, `extracts/`, `graph/`, `reports/` and `raw/` (audit only). Layout: [corpus](references/corpus.md#layout). |
| `<project>/.octocode/octocode-scraping/<date>-<slug>.md` | A saved report, made when you ask or when records and coverage need one. A path you name wins. |
| `<project>/.octocode/tmp/octocode-scraping/` | Scratch such as classifier requests. |

To view saved reports as HTML, run `node <skill-folder>/scripts/render-report.mjs <project>/.octocode --open`.

## Scripts

Each takes `--help`.

| Script | Purpose |
|---|---|
| `keys.mjs` | Lists, checks and saves keys; never prints a value. |
| `fetch.mjs` | Fetches a page or crawls a site into a session (direct, local browser or ScrapingAnt). |
| `provider-usage.mjs` | Reports ScrapingAnt plan and credits; `--check` only tests that the key is set. |
| `corpus-inspect.mjs` | Lists pages, workflows, ranked links and warnings; `--format coverage-md` makes the coverage table. |
| `corpus-find.mjs` | Searches a session with paged, bounded results. |
| `corpus-run.mjs` | Runs a regular expression over session files or a Chrome DevTools run. |
| `dom-find.mjs` | Finds forms, buttons, tables, metadata, JSON-LD, canonical links and code blocks. |
| `resource-list.mjs` | Lists links, assets, scripts, feeds and contacts found in a session. |
| `graph-navigate.mjs` | Walks the site graph by node, edge kind or risk. |
| `source-query.mjs` | Pages through the bytes of one source file. |
| `har-ingest.mjs` | Adds a HAR file or a Chrome DevTools run to a session. |
| `redact-secrets.mjs` | Masks credentials in saved text before you share it. |
| `render-report.mjs` | Renders saved reports as one self-contained HTML page; `--check` validates a report; `--manifest` lists saved reports. |
| `residue-scan.mjs` | Finds leftover tool markers, tracking parameters and placeholders in a draft. |

## Troubleshooting

| You see | Fix |
|---|---|
| `missingKey` (exit 1) | `SCRAPING_ANT` is not set where the script looked. Save it as above, or use a keyless route. |
| `creditCap` with `stopped: true` | The `--max-credits` cap stopped the run. `spentThisRun` and `unfetchedUrls` show what is left; more spend needs your approval, then rerun with `--session <id> --append`. |
| Hosted `403` or `423` | Stop hosted calls; check the status, key, credits and the site's access policy. |
| `422` | Read `providerRequest` and fix or drop the option it shows. |
| `refusedHost` (exit 2) | The host is private, local or link-local. For a local server you named, rerun with `--allow-private-host`. |
| `sessionExists` (exit 2) | Add `--append`, or omit `--session` for a fresh session. |
| `sessionIncomplete` (exit 1) | Keep the session files and start a fresh session. |
| Thin 200 or a JavaScript shell | Follow `next.route` to the [browser handoff](references/browser-scraping.md). |
| Robots disallow | The page is skipped and reported; robots are never bypassed. |
| `429` or `503` with `Retry-After` | Direct HTTP waits briefly; if still blocked the delay is reported. |

More in [recovery](references/recovery.md#failures) and [script output](references/script-output.md).

## Learn more

- [SKILL.md](SKILL.md): the steps the agent follows.
- [output.md](output.md): the answer format and saved reports.
- [references/](references/): providers, site graph, corpus layout, browser handoff and recovery.
- [Octocode documentation](https://github.com/bgauryy/octocode/blob/main/docs/README.md).

## For maintainers

This folder's private `package.json` builds `scripts/keys.mjs` from `@octocodeai/config` (`yarn build`). Edit `src/` or the package, never the built file. Run the tests with `yarn test`.
