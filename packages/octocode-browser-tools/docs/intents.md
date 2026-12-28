# Choose a browser tool

Use `run` for multi-step interactions, `wait` for timers or in-browser conditions, `flow` for parametrized templates, and `check` for DevTools captures. [Capture recipes](cdp-checks.md) · [Tools and capabilities](../README.md#tools-and-capabilities)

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
| Native gestures, PWA, persistent debug, or pagination | `flow` (`list` → `show` → `run`) | 59 built-ins including `paginate-list`, `virtual-clock`, `pwa-*`, `logpoint-*`, `screencast-*`, `save-storage-state`, and `web-vitals-a11y` ([flows.md](flows.md)). |

## Auth and browser mode choice

Pick the narrowest browser mode that satisfies authentication and visibility:

| Mode | Call | When to use |
| --- | --- | --- |
| **Headless isolated (default)** | `open` `{ url }` (`headless: true` default) | Everyday `localhost`, CI, public pages, `dev-check`, responsive/coverage/trace audits, and virtual WebAuthn. Quiet background, no tab group. |
| **Visible isolated** | `open` `{ url, headless: false }` | Watch live UI transitions or let the user sign in once inside a clean disposable window. Use `tabs` (`action: "open"`, `private: true`) for multi-account `BrowserContext`s. |
| **Cookie-seeded isolated + `'Octocode🐙'`** | `open` `{ url, cookies: { domains, from: "default" }, acknowledge: true }` | Ask user first; imports **only** approved domain cookies into an isolated Chrome (grouped in purple `'Octocode🐙'` when visible). Does not carry Chrome 146+ DBSC hardware keys or extensions. |
| **Default user Chrome + `'Octocode🐙'`** | `open` `{ url, defaultBrowser: true, acknowledge: true, allowOrigins }` | Ask user first; always visible inside purple `'Octocode🐙'`, hides personal tabs, and preserves your browser on `cleanup`. Use for DBSC hardware sessions, Passkeys/TouchID, or SSO extensions (enable `chrome://inspect/#remote-debugging` for full 59-domain CDP). |
| **Remote / cloud browser** | `open` `{ url, remote, acknowledge: true }` | Ask user first; connects to a dedicated remote CDP endpoint (`ws(s)://` or `http(s)://`) behind a local loopback bridge without writing secret URLs to argv or disk; `cleanup` stops only the local bridge ([tabs-and-policy.md](tabs-and-policy.md#remote-browser-remote)). |
| **Isolated Firefox** | `open` `{ url, browser: "firefox" }` | Runs `tabs` (incl. private `userContext` groups), `wait`, `check` (`dev-check`, `page-snapshot`, `page-screenshot`, `page-pdf`), `flow`, `observe.network`, `routeFromHar`, `cookies` (`storageState`), `emulation`, and `run` ops over WebDriver BiDi ([firefox.md](firefox.md)). |
| **macOS Safari** | `open` `{ url, browser: "safari", headless: false }` | Drives visible macOS Safari through `/usr/bin/safaridriver` (`tabs`, `wait`, `cleanup`, and `run` ops including `snapshot` + `SNAPSHOT_FIND`, `act.preview`, `dialog`, and `act.cache`; [firefox.md](firefox.md#safari-macos-safaridriver)). |

Standalone cookie transfer examples (`acknowledge: true` required; values are never printed). A browser on `--from-port`, `--to-port` or `cookies.from.port` must be one this package launched or one `open` attached with consent (`{ port, attach: true, acknowledge: true }`); any other is refused ([tabs-and-policy.md](tabs-and-policy.md#attach-attach-true)):

```bash
octocode-browser-tools /raw cookies --i-understand-secrets --confirm-domains app.example.com --from-port 9333 --to-port 9222 --urls "https://app.example.com"
octocode-browser-tools /raw cookies --i-understand-secrets --confirm-domains app.example.com --from-port 9333 --export-storage-state .octocode/octocode-browser-tools/tmp/auth.json --dry-run
```

```json chrome=open
{"port":9222,"url":"https://app.example.com","cookies":{"from":{"port":9333},"domains":["app.example.com"]},"acknowledge":true}
{"port":9222,"cookies":{"from":{"port":9333},"domains":["app.example.com"],"exportStorageState":".octocode/octocode-browser-tools/tmp/auth.json","dryRun":true},"acknowledge":true}
{"port":9222,"cookies":{"from":{"storageState":".octocode/octocode-browser-tools/tmp/auth.json"}},"acknowledge":true}
```
