# Choose a browser tool

Use `run` for multi-step interactions, `wait` for timers or in-browser conditions, `flow` for parametrized templates, and `check` for DevTools captures. [Capture recipes](cdp-checks.md) · [Unified 15-tool surface](../README.md#unified-15-tool-surface)

## Task routing

| Goal | Start here | Follow-up |
| --- | --- | --- |
| Read or filter an existing capture | `query` (JSON/JSONL/HAR) or `octocode-mcp localSearch` | Fetch only matching rows/lines before recapturing ([evidence-files.md](evidence-files.md)). |
| Triage page load, console, `4xx`/`5xx` | `check` `dev-check` (`DEV_URL`) | Map minified stacks with `source-map` and verify local callers ([scripts-and-sourcemaps.md](scripts-and-sourcemaps.md#from-a-browser-error-to-local-code)). |
| List loaded scripts without full bundles | `run` with `listen Debugger.scriptParsed` | Filter `/params/url` with `query`, then fetch one script ([metadata route](scripts-and-sourcemaps.md#list-before-fetching-source)). |
| Inspect HTTP, bodies, or WS/SSE | `live-har-monitor`, `network-body-har-fetch-check`, or `network-events` | Filter `/log/entries` or JSONL, then inspect payloads ([storage-and-network.md](storage-and-network.md#request-inventory-then-detail)). |
| Inspect workers or service workers | `cdp` `Target.getTargets` (`scope: "browser"`) or `flow` `service-worker-state` | Attach to the worker's flattened session in one `run` ([cdp-protocol.md](cdp-protocol.md#workers-and-connection-ownership)). |
| Inspect origin storage & cookies | `check` `storage-dump` (redacted by default) | Check `complete` and `errors` before claiming absence ([storage-and-network.md](storage-and-network.md#storage-dump)). |
| Audit unused JS/CSS, traces, or heap | `check` `coverage`, `trace-capture`, `heap-snapshot`, or `*-measure-check` | Page findings with `query` or `helper` `measure-query` ([coverage-trace-flags.md](coverage-trace-flags.md)). |
| Drive UI forms, frames, or WebMCP | `run` (`goto`, `act`, `wait`, `extract`, `webmcp`) | Check auto-reported `webmcpTools` first; verify actions with task-specific `after` ([browser-execution.md](browser-execution.md#user-input-and-event-coverage)). |
| Native touch/pinch/IME/drop or pagination | `flow` (`list` → `show` → `run`) | 41 built-ins including `paginate-list`, `virtual-clock`, and `webauthn-authenticator` ([flows.md](flows.md)). |

## Auth and browser mode choice

Pick the narrowest browser mode that satisfies authentication and visibility:

| Mode | Call | When to use |
| --- | --- | --- |
| **Headless isolated (default)** | `open` `{ url }` (`headless: true` default) | Everyday `localhost`, CI, public pages, `dev-check`, responsive/coverage/trace audits, and virtual WebAuthn. Quiet background, no tab group. |
| **Visible isolated** | `open` `{ url, headless: false }` | Watch live UI transitions or let the user sign in once inside a clean disposable window. Use `tabs` (`action: "open"`, `private: true`) for multi-account `BrowserContext`s. |
| **Cookie-seeded isolated + `'Octocode🐙'`** | `open` `{ url, cookies: { domains, from: "default" }, acknowledge: true }` | Ask user first; imports **only** approved domain cookies into an isolated Chrome (grouped in purple `'Octocode🐙'` when visible). Does not carry Chrome 146+ DBSC hardware keys or extensions. |
| **Default user Chrome + `'Octocode🐙'`** | `open` `{ url, defaultBrowser: true, acknowledge: true, allowOrigins }` | Ask user first; always visible inside purple `'Octocode🐙'`, hides personal tabs, and preserves your browser on `cleanup`. Use for DBSC hardware sessions, Passkeys/TouchID, or SSO extensions (enable `chrome://inspect/#remote-debugging` for full 59-domain CDP). |

Standalone cookie transfer examples (`acknowledge: true` required; values are never printed):

```bash
octocode-browser-tools /raw cookies --i-understand-secrets --confirm-domains app.example.com --from-port 9333 --to-port 9222 --urls "https://app.example.com"
octocode-browser-tools /raw cookies --i-understand-secrets --confirm-domains app.example.com --from-port 9333 --export-storage-state .octocode/octocode-browser-tools/tmp/auth.json --dry-run
```

```json chrome=open
{"port":9222,"url":"https://app.example.com","cookies":{"from":{"port":9333},"domains":["app.example.com"]},"acknowledge":true}
{"port":9222,"cookies":{"from":{"port":9333},"domains":["app.example.com"],"exportStorageState":".octocode/octocode-browser-tools/tmp/auth.json","dryRun":true},"acknowledge":true}
{"port":9222,"cookies":{"from":{"storageState":".octocode/octocode-browser-tools/tmp/auth.json"}},"acknowledge":true}
```
