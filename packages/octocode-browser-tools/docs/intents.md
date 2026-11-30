# Choose a browser tool

Use `run` for page interactions, `wait` for timers or in-browser conditions, and `check` for specialized captures (all enabled on MCP and `/cli`). [Capture recipes](cdp-checks.md) · [Unified 15-tool surface](../README.md#unified-15-tool-surface)

## Debug

| Goal                                         | Start here                                                                                  | Next evidence                                                                                                                                                                                |
| -------------------------------------------- | ------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| A saved failed request or error              | `query` by HAR status/URL, or Octocode `localSearch` on the returned artifact               | Read the matching row/body/span; reuse existing evidence before recapturing.                                                                                                                 |
| Browser error to local code change           | `dev-check` or `console-log`, then selected script metadata and `source-map`                | Verify the mapped source against the local checkout and LSP callers, change/test it, replay the browser failure. [Exact route](scripts-and-sourcemaps.md#from-a-browser-error-to-local-code) |
| List scripts before source download          | `run` with `listen Debugger.scriptParsed`                                                   | Query `/params/url`, then retrieve only the chosen source. [Metadata route](scripts-and-sourcemaps.md#list-before-fetching-source)                                                           |
| List requests, inspect one in detail         | `live-har-monitor`; bodies: `network-body-har-fetch-check`; WebSocket/SSE: `network-events` | Filter the inventory, then read the selected complete row/body/payload. [Scopes](storage-and-network.md#request-inventory-then-detail)                                                       |
| Worker or service-worker behavior            | `Target.getTargets` or `service-worker-state`                                               | Use the observed target's own session; page capture does not imply worker capture. [Ownership](cdp-protocol.md#workers-and-connection-ownership)                                             |
| Stored data and cookies                      | `storage-dump` for the selected page                                                        | Inspect completeness/errors; choose requested records/values deliberately. [Inventory scopes](storage-and-network.md#storage-dump)                                                           |
| Page health, performance, memory or coverage | Measurement recipes, trace or heap capture around the suspect action                        | Compare equivalent states; clear cache only for an intended cold-load measurement.                                                                                                           |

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

## Auth and browser mode choice

Pick the narrowest browser mode that satisfies authentication and visibility:

- **Headless isolated (`open` `{ headless: true }`)**: unified Chrome headless for `dev-check`, public pages, responsive/a11y/coverage/trace audits, and virtual-authenticator passkeys (`webauthn-authenticator` flow). No tab group needed.
- **Visible fresh isolated (`open` `{ url }`, default)**: clean profile per port until `cleanup`, zero access to personal Chrome, and ideal when watching UI transitions or letting the user sign in once inside a disposable window. Use `group` (`private: true`) only to isolate multiple accounts in separate `BrowserContext`s on one port.
- **Cookie-seeded isolated + `'Octocode🐙'` (`open` `{ cookies: { domains, from: "default" }, acknowledge: true }`)**: ask the user first, copy **only** approved `domains` into a fresh isolated Chrome before initial navigation, and group tabs in Chrome's purple `'Octocode🐙'` pill. Best blast-radius isolation when standard/CHIPS cookies suffice. Does **not** carry hardware-bound Device Bound Session Credentials (DBSC, Chrome 146+) or browser extensions.
- **Default user Chrome + `'Octocode🐙'` (`open` `{ defaultBrowser: true, acknowledge: true, allowOrigins }`)**: ask the user first. Bridges Chrome 144+'s `chrome://inspect/#remote-debugging` (`DevToolsActivePort`) onto a persistent single-WebSocket loopback endpoint so Chrome prompts **Allow** once, `Browser.close` is refused, and `cleanup` stops only the local bridge (`userBrowserPreserved: true`). Choose this when a site requires **DBSC hardware refresh**, hardware Passkeys/TouchID, SSO/corp extensions, or the user's live open session.
- **Standalone cookie bridge (`cookies`)**, source order when moving cookies explicitly: same visible port (no transfer) → `from.default` (`.octocode/storage-state.json` → `DevToolsActivePort` → unlocked `Default` profile) → `from.storageState` → `from.port` → `from.profile` (browser quit, non-branded Chromium/Chrome for Testing). Values are never printed; transfer preserves domain/host-only scope, path, expiry, flags, and partition keys, verifies storage, and reports `COOKIE_REJECTED` / `COOKIE_NOT_STORED` by name.
- **Plans vs flows vs checks**: use `run` for one-off UI sequences; use `flow` (`flows.md`) for intricate native gestures (`ime-input`, `drop-file`, `touch-*`, `wheel`, `select-options`), secret-scrubbed logins (`login-form`), composable CDP setups (`webauthn-authenticator`, `network-mock`, `emulate-*`), or saved project sequences (`flow save`); use `check` (`cdp-checks.md`) for HAR, coverage, trace, heap, storage, or closed-shadow HTML captures.

```bash
octocode-browser-tools /raw cookies --i-understand-secrets --confirm-domains app.example.com --from-port 9333 --to-port 9222 --urls "https://app.example.com"
octocode-browser-tools /raw cookies --i-understand-secrets --confirm-domains app.example.com --from-port 9333 --export-storage-state .octocode/octocode-browser-tools/tmp/auth.json --dry-run
```

Typed MCP and `/cli` input for cookie transfers through `open.cookies` (`acknowledge: true` is required; `domains` needs at least one domain unless importing from `storageState`):

```json chrome=open
{"port":9222,"url":"https://app.example.com","cookies":{"from":{"port":9333},"domains":["app.example.com"]},"acknowledge":true}
{"port":9222,"cookies":{"from":{"port":9333},"domains":["app.example.com"],"exportStorageState":".octocode/octocode-browser-tools/tmp/auth.json","dryRun":true},"acknowledge":true}
{"port":9222,"cookies":{"from":{"storageState":".octocode/octocode-browser-tools/tmp/auth.json"}},"acknowledge":true}
```

Attachment requires a Chrome instance already exposing a remote-debugging endpoint. An ordinary Chrome session must be relaunched with remote debugging before attachment. After injecting, run the smallest check on `--to-port` with `--keep-tab`.

## Environment

- **emulate**: launch flags for window/proxy, then CDP Emulation (viewport, DPR, UA, locale, timezone, geolocation, network) before navigation. **inject**: `Page.addScriptToEvaluateOnNewDocument`, local code only. **monitor**: bounded duration, emit deltas.

Next: run the chosen check (`cdp-checks.md`) or write a script (`script-patterns.md`).
