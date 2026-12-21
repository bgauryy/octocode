# Octocode Browser Tools

Use Octocode Browser Tools (`@octocodeai/octocode-browser-tools`) to open a browser, run a sequence of actions and inspect the result. The MCP server, CLI and Node.js API share 15 tools. Chrome adds network, storage and debugging tools through the Chrome DevTools Protocol (CDP).

[Quick start](#quick-start) · [Tools](#tools-and-capabilities) · [Session modes](#how-a-session-works) · [Agent skill](#agent-skill) · [Benchmarks](#benchmarks)

## Quick start

Use **Node.js 24.15.0 or later**. For the default mode, install Chrome or Chromium. For other engines, see [Firefox setup](docs/firefox.md#how-firefox-is-found) or [Safari setup on macOS](docs/firefox.md#safari-macos-safaridriver).

Start in your project directory. The tools save captures under `.octocode/`. Add that directory to `.gitignore` before you capture sensitive pages.

### Connect an MCP client

For clients that use `mcpServers`, add this entry to the client configuration. The explicit `--mcp` flag starts the stdio server.

```json
{
  "mcpServers": {
    "octocode-browser-tools": {
      "command": "npx",
      "args": ["-y", "@octocodeai/octocode-browser-tools", "--mcp"]
    }
  }
}
```

Verify that the client lists 15 tools. Then try a read-only task.

> _"Open `https://example.org`, extract the main heading and links, and close the browser when done."_

### Run from the CLI

The first command prints help. The second runs a Chrome page check and prints JSON.

```sh
npx -y @octocodeai/octocode-browser-tools --help
npx -y @octocodeai/octocode-browser-tools check --recipe dev-check --options '{"DEV_URL":"https://example.org"}' --json
```

## Tools and capabilities

Start with `open`, batch related steps in `run`, then call `cleanup` with the same port. Use the [operating guide](docs/operating.md) to choose a tool for a specific task.

| Family | Tools | What they do | Guide |
| --- | --- | --- | --- |
| **Browser & tabs** | `open`, `tabs`, `cleanup` | Launch or reuse Chrome, Firefox (BiDi), macOS Safari, or remote CDP; manage `Octocode🐙` or private contexts; stop and prune sessions. | [Tabs & policy](docs/tabs-and-policy.md) · [Firefox & Safari](docs/firefox.md) |
| **Plans, waits & flows** | `wait`, `run`, `flow` | Timer or DOM/URL/JS `wait`; 16-op `run` plans (`act` with `cache`/`preview`/OOPIF refs/Shadow `>>>`, `extract`, `snapshot` `SNAPSHOT_FIND`, `webmcp`, `observe.network`); 59 `flow`s + typed `flow save`. | [Browser plans](docs/browser-execution.md) · [Flows](docs/flows.md) |
| **DevTools & live CDP** | `check`, `cdp`, `protocol`, `schema` | 29 DevTools recipes (`dev-check`, ECMA-426 `source-map`, `coverage`, `storage-dump`, `trace-capture`); live 59-domain CDP reflection and invocation (`PWA.*` pipe host); offline contract & 20 guide topics. | [Checks](docs/cdp-checks.md) · [CDP protocol](docs/cdp-protocol.md) · [All 59 domains](docs/cdp-domains.md) |
| **Evidence & sessions** | `query`, `session`, `proxy`, `script`, `helper` | SHA-256-pinned `query` pagination (rows or byte windows); durable `session`s; loopback token `proxy`; consent-gated `script`; offline evidence `helper`s. | [Evidence & storage](docs/evidence-files.md) · [MCP & CLI](docs/mcp-cli.md) |

- **WebMCP & agent discovery:** Fresh `open` launches enable `--enable-features=WebMCP`, auto-reporting tools from CDP `WebMCP`, `document.modelContext`, and `form[toolname][tooldescription]`. Invoke them with `{ op: "webmcp", name, input }` (non-read-only calls require `acknowledge: true`). The server instructions name the agent discovery files and point to `schema {topic: "web-research"}`, which lists them all (`/.well-known/{agent-card,mcp,agents,ard}.json`, `/llms.txt`, …) with the WebMCP consent, navigation and declarative-form rules.
- **Sandboxed execution & storage:** Captures live under `<workspace>/.octocode/octocode-browser-tools/tmp/sessions/<sessionKey>/`, auto-pruned after 3 days or on `cleanup { pruneDays }`. See [evidence-files.md](docs/evidence-files.md#where-everything-is-stored--cleanup) for the full layout.

## How a session works

| Workload | Browser mode |
| --- | --- |
| **UI checks, `localhost`, CI, public pages** | **Headless isolated** (`open { url }` — default background Chrome, auto-cleaned on exit). |
| **Signed-in personal Chrome (Passkeys, SSO)** | **Default Chrome** (`open { url, defaultBrowser: true, acknowledge: true }`) — visible purple **`Octocode🐙`** group, hides personal tabs, preserves browser on `cleanup`. |
| **Visual run or domain cookie import** | **Visible isolated** (`open { url, headless: false }`; add `cookies: { domains: [...] }, acknowledge: true` for approved cookies). |
| **Cloud / remote browsers** | **Remote CDP bridge** (`open { url, remote, acknowledge: true }` — secret URL stays off argv/disk; `cleanup` stops only the local bridge). |
| **Cross-browser checks** | **Firefox BiDi or macOS Safari** (`open { url, browser: "firefox" }` or `{ url, browser: "safari", headless: false }`). |

To retain Chrome across multiple MCP connections, start the server with `--mcp --browser-lifetime=host` and call `cleanup` when the host finishes (default `--browser-lifetime=server` stops launched isolated browsers on server exit).

## Agent skill

```sh external=skill-install
npx -y @octocodeai/octocode-mcp skill install octocode-browser-tools --platform codex --project-dir .
```

Supports `codex`, `claude`, `cursor`, `copilot`, `gemini`, `opencode`, `pi`, or `all` (`--global` for user-wide install). Source: [skills/octocode-browser-tools/SKILL.md](skills/octocode-browser-tools/SKILL.md) · [Operating guide](docs/operating.md)

## Node.js API

```js
import {
  chrome,
  closeChrome,
} from '@octocodeai/octocode-browser-tools/runtime';

await chrome.open({ url: 'https://example.org' });
closeChrome();
```

## Benchmarks

These results come from separate Chrome 158 runs. The agent trials include model decisions. The wire suite replays fixed JSON-RPC requests and estimates tokens from the messages.

| Suite | Browser Tools | Playwright MCP |
| --- | --- | --- |
| Core agent run, 8 scenarios (Browser Tools 0.1.0) | 34/34 checks, 61.3 s in MCP | 33/34 checks, 220.7 s in MCP |
| Sonnet run, 17 scenarios (Browser Tools 0.1.0) | 170/170 checks, 842.1 s, no host scripts | 170/170 checks, 629.6 s, 37 calls to `browser_run_code_unsafe` |
| Wire suite, 10 challenges (Browser Tools 0.2.0 and Playwright MCP 0.0.86) | 10/10 passed, 15 calls, 11.4 s, ~12,400 tokens | 9/10 passed, 32 calls, 15.8 s, ~886,800 tokens |

The wire suite covered large pages, frames, uploads, pointer gestures, WebMCP, network failures, cookie redaction and screenshots. The [comparison report](https://github.com/bgauryy/octocode/blob/b432b90b6c8c3f5a80e0f60774c61f1c5a17b1a3/packages/octocode-browser-tools/benchmark/COMPARISON.md) gives the full results and measurement limits.

[Agent tasks](https://github.com/bgauryy/octocode/blob/b432b90b6c8c3f5a80e0f60774c61f1c5a17b1a3/packages/octocode-browser-tools/benchmark/QUESTIONS.md) · [Wire challenges](https://github.com/bgauryy/octocode/blob/b432b90b6c8c3f5a80e0f60774c61f1c5a17b1a3/packages/octocode-browser-tools/benchmark/QUESTIONS.md#5-10-head-to-head-mcp-challenges) · [Fixture apps](https://github.com/bgauryy/octocode/blob/b432b90b6c8c3f5a80e0f60774c61f1c5a17b1a3/packages/octocode-browser-tools/benchmark/site.mjs) · [MCP driver](https://github.com/bgauryy/octocode/blob/b432b90b6c8c3f5a80e0f60774c61f1c5a17b1a3/packages/octocode-browser-tools/benchmark/mcp-driver.mjs)

## Develop

Run these checks from `packages/octocode-browser-tools` in a repository checkout with workspace dependencies installed. The npm archive omits development scripts and test fixtures.

```sh
yarn verify
node tools/verify-browser.mjs --run
```

[Browser verification suite](docs/browser-verification.md) · [Architecture](ARCHITECTURE.md)
