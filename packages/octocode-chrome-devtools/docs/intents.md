# Choose a browser tool

Use `run` for page interactions. For specialized captures, add `check` to your MCP preset or use the typed CLI. [Capture recipes](cdp-checks.md) · [Tool availability](../README.md#tools-and-presets)

## Debug

| Goal | Start here | Next evidence |
|---|---|---|
| A saved failed request or error | `query` by HAR status/URL, or Octocode `localSearch` on the returned artifact | Read the matching row/body/span; reuse existing evidence before recapturing. |
| Browser error to local code change | `dev-check` or `console-log`, then selected script metadata and `source-map` | Verify the mapped source against the local checkout and LSP callers, change/test it, replay the browser failure. [Exact route](scripts-and-sourcemaps.md#from-a-browser-error-to-local-code) |
| List scripts before source download | `run` with `listen Debugger.scriptParsed` | Query `/params/url`, then retrieve only the chosen source. [Metadata route](scripts-and-sourcemaps.md#list-before-fetching-source) |
| List requests, inspect one in detail | `live-har-monitor`; bodies: `network-body-har-fetch-check`; WebSocket/SSE: `network-events` | Filter the inventory, then read the selected complete row/body/payload. [Scopes](storage-and-network.md#request-inventory-then-detail) |
| Worker or service-worker behavior | `Target.getTargets` or `service-worker-state` | Use the observed target's own session; page capture does not imply worker capture. [Ownership](cdp-protocol.md#workers-and-connection-ownership) |
| Stored data and cookies | `storage-dump` for the selected page | Inspect completeness/errors; choose requested records/values deliberately. [Inventory scopes](storage-and-network.md#storage-dump) |
| Page health, performance, memory or coverage | Measurement recipes, trace or heap capture around the suspect action | Compare equivalent states; clear cache only for an intended cold-load measurement. |

## Inspect

For many ambiguous saved records or images, load `clasify-screen`: exact fields and local text search first, then optional semantic scouting by reference. Give `clasify` a search as its `source` with `predicates` to find useful passages; ask typed questions over resources for positive-only resource decisions. Preserve unknown scope and verify deciding evidence.

- **security**: TLS, mixed content, CSP/security headers, cookie flags by name.
- **websocket**: URL, frame counts, redacted samples (not in HAR).
- **workers / service-worker**: `Target.getTargets` lists browser targets; select the observed target within the authorized task scope, then inspect it through its owning session.
- **intercept**: every paused request must continue, fail, or fulfill, or the page hangs.
- **screenshot**: `page-screenshot` (`cdp-checks.md`). **a11y / supply-chain**: report missing names and focus risks; list third-party origins, integrity, source maps.

## Storage and consent

`storage-measure-check` → `helper` `{name: "measure-query", args: ["--view","cookies"]}` (or `keys`, `findings`). Names, counts, and flags only unless values are approved. Consent: report banner selectors; click accept/reject only when asked.

## Automate

- `run` with `snapshot` → `act` against the observed ref/role/name → task-specific `after` and a focused read. `fill` replaces text; `type` sends keys for handlers/autocomplete. A verification mismatch or no visible effect is a failure to prove the outcome, not proof that the input never applied. Inspect before retrying. Refresh refs after navigation or relevant DOM changes. [Input types and limits](browser-execution.md#user-input-and-event-coverage)
- A known multi-step sequence fits one `run` plan; scripts are for custom logic the plan does not express.
- One meaningful mutation per step; confirm with a targeted check, not a new full snapshot. Listeners miss past events, so re-read current state.
- **WebMCP**: every fresh `open` launch enables it on Chrome 150+; a reused browser keeps its own flags. Before DOM clicks, run `webmcp-tools` with `WEBMCP_ACTION=list`, then `invoke` a suitable tool with `WEBMCP_TOOL` and `WEBMCP_INPUT`. `WEBMCP_NO_TOOLS` is common; fall back to DOM. A fresh launch reports `WebMCP` in `enableFeaturesConfigured`; an unflagged reused browser reports `WEBMCP_NO_TOOLS` because its pages cannot register tools, so run `cleanup` or use another port. Mutating tools need the same authorization as DOM actions.
- For an `octocode-scraping` corpus, CDP validates its graph actions and returns URLs/data to that corpus.

## Auth

- **login / user-auth**: visible Chrome (`open --url <url>`); the user signs in. Never automate passwords or MFA unless approved. Confirm success from a deterministic post-login URL or cookie name.
- **real profile** (`--profile`): warn that CDP can read cookies, tokens, and storage. Google Chrome 136+ refuses it (`launch-stealth.md`); Chromium and Chrome for Testing work.
- **cookie bridge**, preferred source order: same visible port (no transfer) → `--from-storage-state <jar>` → `--from-port <cdp>` → `--from-profile` (browser fully quit, approved; not Google Chrome 136+; `--chromePath` picks the browser). Values are never printed. The transfer keeps domain/host-only scope, path, expiry, flags and partition keys, reads the target back, and exits nonzero with `COOKIE_REJECTED` / `COOKIE_NOT_STORED` names when a cookie did not land. `--urls` keeps cookies that domain-match those hosts. Exports use the Playwright storage-state shape (mode 0600).

```bash
octocode-chrome-devtools /raw cookies --i-understand-secrets --confirm-domains app.example.com --from-port 9333 --to-port 9222 --urls "https://app.example.com"
octocode-chrome-devtools /raw cookies --i-understand-secrets --confirm-domains app.example.com --from-port 9333 --export-storage-state .octocode/octocode-chrome-devtools/tmp/auth.json --dry-run
```

Typed MCP and `/cli` input for the same transfers (`acknowledgeSecrets: true` is required; `confirmDomains` needs at least one domain for `from.port` and `from.profile`; there is no `args` field):

```json chrome=cookies
{"from":{"port":9333},"to":{"port":9222},"confirmDomains":["app.example.com"],"urls":["https://app.example.com"],"acknowledgeSecrets":true}
{"from":{"port":9333},"confirmDomains":["app.example.com"],"exportStorageState":".octocode/octocode-chrome-devtools/tmp/auth.json","dryRun":true,"acknowledgeSecrets":true}
{"from":{"storageState":".octocode/octocode-chrome-devtools/tmp/auth.json"},"to":{"port":9222},"acknowledgeSecrets":true}
```
Attachment requires a Chrome instance already exposing a remote-debugging endpoint. An ordinary Chrome session must be relaunched with remote debugging before attachment. After injecting, run the smallest check on `--to-port` with `--keep-tab`.

## Environment

- **emulate**: launch flags for window/proxy, then CDP Emulation (viewport, DPR, UA, locale, timezone, geolocation, network) before navigation. **inject**: `Page.addScriptToEvaluateOnNewDocument`, local code only. **monitor**: bounded duration, emit deltas.

Next: run the chosen check (`cdp-checks.md`) or write a script (`script-patterns.md`).
