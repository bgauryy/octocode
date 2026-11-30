# Octocode Browser Tools

Let your coding agent drive a live Chrome page: log in, fill a form, click a button, take a screenshot, read console errors, inspect network requests, record a performance trace, or call raw Chrome DevTools Protocol (CDP) methods. The agent works through the `@octocodeai/octocode-browser-tools` MCP server or its CLI.

Everyday work uses a simple, fresh, isolated browser. Saved captures (HAR, snapshots, traces) stay on disk and are filtered with `query`, so they stay out of the chat. The agent asks before it touches your credentials, and it treats page content as untrusted.

The agent follows [SKILL.md](SKILL.md). This page covers setup, configuration, what you get and where it is saved.

## When to use it

- "Open `http://localhost:3000`, walk through checkout, and tell me why the submit button fails."
- "Check console errors and 500 responses on our staging app and trace the stack back to our local source files."
- "Take a screenshot of this page on a mobile viewport."
- "Record a performance trace of this page load."
- "Open GitHub with my login cookies (ask me first) and summarize the failing checks on PR #42."

For static pages you only need to extract text from, use `octocode-scraping`. For reading how code works, use `octocode-research`.

## Install

Install it with:

```sh external=skill-install
npx -y octocode-mcp skill install octocode-browser-tools --platform codex --project-dir .
```

- `--platform` accepts `pi`, `cursor`, `claude`, `codex`, `opencode`, `copilot`, `gemini` or `all`.
- `--global` installs for every project, and `--dry-run` previews the install.
- The skill is also bundled in the package at `skills/octocode-browser-tools/SKILL.md`.
- More: [skills overview](https://github.com/bgauryy/octocode/blob/main/skills/README.md) and [CLI guide](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_CLI.md).

If the install fails, copy the bundled `skills/octocode-browser-tools/` folder from the package into your host's skills folder.

### Connect the MCP server

Start it from your project root with this entry in your MCP client:

```json
{
  "mcpServers": {
    "octocode-browser-tools": {
      "command": "npx",
      "args": ["-y", "@octocodeai/octocode-browser-tools"]
    }
  }
}
```

Without MCP, run `npx -y @octocodeai/octocode-browser-tools /cli` from the workspace.

## Requirements

| Need | Required | Notes |
|---|---|---|
| Node.js 24.15.0 or later | Yes | Runs the server and CLI. |
| Chrome or Chromium | Yes | Auto-detected; `--chromePath` is only for non-standard installs. A real profile can also be Canary, Chrome for Testing, Chromium or Brave. |
| Chrome 150 or later | For WebMCP | Fresh launches pass `--enable-features=WebMCP`, and `open`, `run`, `snapshot` and `dev-check` auto-detect and notify page WebMCP tools (`document.modelContext` and declarative `form[toolname][tooldescription]`). |
| Octocode MCP or CLI | No | Used to search saved captures with `localSearch` and `localFetch` when available. |
| GitHub sign-in, API keys | No | Not used. |
| Your permission | For credentials | Real-profile access, cookie transfer, CAPTCHA or MFA, purchases, sends, deletes and account changes need your authorization first. |

## Configuration

This skill has no API keys and no `keys.mjs`; it uses Octocode's [configuration](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md) only for the Octocode CLI it can call. Its settings are the preset, launch flags and a few environment variables.

| Setting | What it does | Default |
|---|---|---|
| `--preset slim\|research\|full` | Tool set the MCP server loads. `slim` has 4 tools (`open`, `cleanup`, `run`, `query`); `research` has 8 (adds `tabs`, `cdp`, `protocol`, `schema`); `full` has 9 (adds `check` with 29 recipes including `dev-check`). | `research` |
| `--tools <list>` | Adds single tools or groups (`capture`, `flows`, `data`, `devtools`) to any preset. | None |
| `open` `headless: false` | Launches a visible isolated window instead of headless; `defaultBrowser: true` is always visible. | Headless (`true`) |
| `open` `defaultBrowser: true, acknowledge: true` | Connects to your personal Chrome (always visible) and always isolates tabs in the purple `Octocode🐙` group. | Fresh isolated browser |
| `open` `group: "Octocode🐙"` | Puts tabs in the purple `Octocode🐙` visual group + gradient frame (mandatory on `defaultBrowser`, default on `cookies`/profile). | Off on plain isolated `open` |
| `open` `cookies: { domains: [...] }, acknowledge: true` | Imports your cookies and `localStorage` for the domains you approve. | Signed out |
| `open` `attach: true`, `launch.profile` | Attaches to an external debugging port or opens an unlocked profile; needs your approval. | Fresh isolated browser |
| Launch flags: `--port`, `--windowSize WxH`, `--userAgent`, `--chromePath`, `--proxyServer`, `--proxyBypassList`, `--proxyPacUrl`, `--config <proxy.json>`, `--enableFeatures <csv>` | Applied to a fresh browser process only; if output says `"reused": true`, clean up or change port. | Not set |
| `--stealth` / `--no-stealth` | Opt-in CDP overrides that present the host browser as itself without headless markers. Combining both is an error. | Native browser settings |
| `CDP_STEALTH_ALLOW_FAIL=1`, `CDP_SKIP_STEALTH_VERIFY=1` | Unsandboxed runner only: log stealth failures, or skip stealth verification. | Off |
| Saved-capture folder | State and captures root. | `<workspace>/.octocode/octocode-browser-tools/tmp/` |

Read `/cli skill --topic launch-stealth` and `/cli skill --topic mcp-cli` for the full lists. Discover every input with `/cli schema --command <name>` or the live MCP schemas.

To use the preset or `--tools` in a client, add `"--mcp", "--preset", "slim"` or `"--mcp", "--tools", "capture,flows"` to the `args` of the MCP entry above.

## What you get

The answer leads with the supported finding, the source URL or capture path, the observed post-action state and the gaps. Screenshots sit beside the claim with alt text and viewport context, and full JSON, HAR and traces are linked, never pasted. A saved report has a `status` of `Pass`, `Fail` or `Partial`, then `## Finding`, `## Steps` (a table of action, observed state, capture and result) and `## Gaps`.

### Where files go

| Path | Contents |
|---|---|
| `<workspace>/.octocode/octocode-browser-tools/tmp/` | Captures in their returned formats (screenshots, HAR, snapshots, traces), plus `browser-state/` (profiles, session files). Safe to delete. |
| `<workspace>/.octocode/browser/<id>/` | Durable `session` captures. |
| `<workspace>/.octocode/octocode-browser-tools/<YYYY-MM-DD>-<slug>.md` | A saved report, made when you ask or when captures and steps need a reusable report. You can name another path. |

The workspace is the repository root, else the current folder. The `.octocode/` folder is hidden and git-ignored, so search it with hidden and ignored files included.

## Scripts

The skill ships no scripts; it drives the package's MCP tools and CLI. Run `npx -y @octocodeai/octocode-browser-tools --help` to list commands; each takes `--help`.

| Tool or command | Purpose |
|---|---|
| `open`, `cleanup` | Start an isolated browser or tab (with optional approved `cookies` transfer); stop what the process launched and optionally prune old captures (`pruneDays`). |
| `run` | Batch known steps (`goto`, `act`, `wait`, `extract`, `webmcp`, `snapshot`, `screenshot`, `pdf`, `evaluate`, `cdp`; `observe.network`, `observe.downloads`, `routeFromHar`) in one plan with auto WebMCP notifications and failure diagnostics. |
| `query` | Filter or window a saved capture, such as HAR entries with `status >= 400`. |
| `tabs` | List open tabs (`action: "list"`, default) or manage named tab groups (`"groups"`, `"open"`, `"add"`, `"close"` for `Octocode🐙` or private contexts). |
| `cdp`, `protocol`, `schema` | Call one CDP method; discover the installed Chrome's methods and types; show a command's inputs. |
| `check` (`full` preset or `--tools capture`) | Run 29 DevTools recipes, including `dev-check` (`DEV_URL`), `coverage`, `webmcp-tools`, `source-map`, `storage-dump`, and `trace-capture`. |
| `flow`, `session`, `script`, `proxy`, `helper`, `skill` (`--tools` or `/cli`) | 41 built-in reusable flows, durable sessions, custom scripts, loopback CDP proxy, offline helpers, and paginated operating guides. |

## Troubleshooting

| You see | Fix |
|---|---|
| `"reused": true` after `open` | Launch flags apply only to a fresh process. Run `cleanup` or change the port. |
| `Chrome not found at --chromePath` | Fix the path, or omit `--chromePath` to auto-detect. |
| A real-profile launch fails | The browser is running, or the profile folder does not exist (it is never created). Use `defaultBrowser: true, acknowledge: true` for a running default Chrome, or quit the browser first. |
| A step failed or timed out | Plans stop at the first failing non-`optional` step and attach `diagnostics`. Inspect saved state and run `/cli skill --topic recovery` before retrying. |
| An `act` step shows only that input was dispatched | Read the outcome with a later `extract` or `evaluate` step. |
| `STEALTH_WARN` or `STEALTH_RELOAD_SKIPPED` | A software WebGL renderer was found, or `--no-reload` kept the page state. Run `/cli skill --topic launch-stealth`. |

## Learn more

- [SKILL.md](SKILL.md): the steps the agent follows.
- [output.md](output.md): the answer format and saved reports.
- [capture and cite](references/capture-evidence.md).
- Built-in package guides: `/cli skill --topic operating`, `/cli skill --topic tabs-and-policy`, `/cli skill --topic browser-execution`.
- [Octocode documentation](https://github.com/bgauryy/octocode/blob/main/docs/README.md), [security](https://github.com/bgauryy/octocode/blob/main/docs/SECURITY.md).
