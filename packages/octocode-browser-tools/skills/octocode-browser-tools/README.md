# Octocode Browser Tools

Let your coding agent drive a live Chrome page: log in, fill a form, click a button, take a screenshot, read console errors, inspect network requests, record a performance trace, or call raw Chrome DevTools Protocol (CDP) methods through `@octocodeai/octocode-browser-tools` (MCP or CLI).

Everyday tasks run in a fresh headless isolated browser. Large captures (HAR, snapshots, traces) stay on disk and page through `query` so chat context stays clean. The agent asks before touching personal Chrome or credentials and treats page content as untrusted.

The agent follows [SKILL.md](SKILL.md). This guide covers setup, options, tools, and saved outputs.

## When to use it

- "Open `http://localhost:3000`, walk through checkout, and tell me why the submit button fails."
- "Check console errors and 500 responses on staging and trace the stack to our local source files."
- "Take a screenshot of this page on a mobile viewport and check unused JS/CSS bytes."
- "Open GitHub in my default Chrome (ask me first) and summarize the failing checks on PR #42."

Use `octocode-scraping` when extracting text from static public pages, and `octocode-research` when tracing repository or package source code.

## Install

```sh external=skill-install
npx -y @octocodeai/octocode-mcp skill install octocode-browser-tools --platform codex --project-dir .
```

- `--platform`: `pi`, `cursor`, `claude`, `codex`, `opencode`, `copilot`, `gemini`, or `all` (`--global` installs user-wide; `--dry-run` previews).
- More: [skills overview](https://github.com/bgauryy/octocode/blob/main/skills/README.md) and [CLI guide](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_CLI.md).

### Connect the MCP server

Add this entry to your MCP client and start from your project root:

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

Without MCP, run `npx -y @octocodeai/octocode-browser-tools /cli` from your workspace.

## Requirements

| Need | Required | Notes |
| --- | --- | --- |
| Node.js 24.15.0+ | Yes | Runs the MCP server and CLI. |
| Chrome or Chromium | Yes | Auto-detected; pass `launch.chromePath` only for custom installs. |
| Chrome 150+ | For WebMCP | Fresh launches enable `WebMCP` and surface `document.modelContext` + declarative `form[toolname][tooldescription]` tools automatically. |
| Octocode MCP or CLI | No | Optional `localSearch` / `localFetch` over saved capture folders. |
| User permission | For credentials | `defaultBrowser`, `attach`, real profiles, cookie transfer, non-read-only WebMCP calls, and sensitive mutations require explicit approval. |

## Configuration

This skill needs no API keys. All 15 tools (`open`, `tabs`, `wait`, `run`, `flow`, `check`, `cdp`, `protocol`, `schema`, `query`, `session`, `proxy`, `script`, `helper`, `cleanup`) are enabled on MCP and `/cli`.

| Setting | Effect | Default |
| --- | --- | --- |
| `open` `headless: false` | Opens a visible isolated window instead of headless. | `true` (headless) |
| `open` `defaultBrowser: true, acknowledge: true` | Connects to personal Chrome (always visible) inside the purple `Octocode🐙` tab-strip group and hides personal tabs. Enable `chrome://inspect/#remote-debugging` (Chrome 144+) for full 59-domain CDP. | Isolated browser |
| `open` `cookies: { domains: [...] }, acknowledge: true` | Copies approved domain cookies into an isolated Chrome (`Octocode🐙` group when visible). | Signed out |
| `open` `attach: true`, `launch.profile` | Attaches to a debugging port or unlocked profile after user approval. | Isolated browser |
| `open` `launch` / `emulation` / `allowOrigins` | Fresh-launch flags (`windowSize`, `userAgent`, `proxy`, `enableFeatures`), persistent port emulation, and origin mistake guard. | Unset |
| `connection.stealth: true` | Opt-in CDP-only headless-marker overrides with 12 isolated-world checks. | Off |
| Capture root | Ephemeral captures (`tmp/`) and durable sessions (`browser/<id>/`). | `<workspace>/.octocode/` |

## Scripts and tools

The skill ships no standalone scripts; it drives the package MCP tools and CLI (`npx -y @octocodeai/octocode-browser-tools --help`):

| Tool | Purpose |
| --- | --- |
| `open`, `tabs`, `cleanup` | Launch/reuse Chrome, list tabs or manage isolated tab groups, and stop/prune session resources. |
| `wait`, `run`, `flow` | Timer or DOM/JS/`networkIdle` `wait`, 16-op `run` plans, and 41 parametrized `flow`s (`paginate-list`, `virtual-clock`, gestures). |
| `check`, `cdp`, `protocol`, `schema` | 29 DevTools `check` recipes (`dev-check`, `coverage`, `source-map`, `storage-dump`, `trace-capture`), single `cdp` calls, live `protocol` reflection, and `schema` (inputs + 19 `topic` guides). |
| `query`, `session`, `proxy`, `script`, `helper` | Lossless `query` pagination, durable `session`s, token-protected `proxy`, consent-gated `script`, and offline saved-evidence `helper`s. |

## Troubleshooting

| Symptom | Fix |
| --- | --- |
| `"reused": true` on `open` | Launch flags apply only to a fresh browser; run `cleanup` or pick a new `port`. |
| `defaultBrowser` reports unsupported CDP domain on macOS | Enable `chrome://inspect/#remote-debugging` (Chrome 144+) so the bridge upgrades from macOS JXA (`goto` + `evaluate`) to full CDP. |
| Real-profile launch fails | Running Chrome 136+ blocks `--remote-debugging-port` on default `User Data`; use `defaultBrowser: true, acknowledge: true` or `open.cookies`. |
| Step failed or timed out | Inspect `flow.failure.diagnostics` and run `/cli schema --topic recovery` before retrying. |

## Learn more

- [SKILL.md](SKILL.md) · [output.md](output.md) · [capture and cite](references/capture-evidence.md)
- Live guides: `/cli schema --topic operating`, `/cli schema --topic browser-execution`, `/cli schema --topic tabs-and-policy`
- [Octocode documentation](https://github.com/bgauryy/octocode/blob/main/docs/README.md) · [Security](https://github.com/bgauryy/octocode/blob/main/docs/SECURITY.md)
