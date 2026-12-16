# Tab groups, attach, and the origin allowlist

`tabs` (`action: "list"` default, or `"groups" | "open" | "add" | "close"`) manages tabs and tab groups; `open` owns browser launch, `defaultBrowser`, `attach`, `allowOrigins`, `noSandbox`, and persistent `emulation`. Per-port state lives in `<workspace>/.octocode/octocode-browser-tools/tmp/browser-state/cdp-session-meta-<port>.json` (mode `0600`, atomic).

## Tab groups (`tabs`)

Everyday work needs only plain `open` (no tab group). On `open`, `group` (`"Octocode🐙"`) applies to credentialed or personal-Chrome sessions; on `tabs`, `action: "open"` defaults to `private: true` (`Target.createBrowserContext`, isolating cookies and storage per group like incognito), whereas `private: false` places tabs in the default context with a Chrome tab-strip pill (purple for `'Octocode🐙'`).

| Action | Fields | Behavior |
| --- | --- | --- |
| `list` | `port?` | Lists open tabs on the port (`targetId`, `url` origin+path, `title`, `group?`, `groupIndex?`, `private?`). |
| `groups` | `port?` | Reconciles with `Target.getTargets` and lists groups `{name, private, tabCount, tabs: [{targetId, url, title?, alive}]}`. |
| `open` | `name?`, `urls?`, `private?`, `background?`, `newWindow?` | Creates a group (and private `BrowserContext` when `private !== false`) plus one tab per URL (`http(s)` or `about:blank`). Refuses duplicate names or off-allowlist URLs. |
| `add` | `name`, `urls`, `background?` | Appends tabs inside the group's context. |
| `close` | `name`, `tab?` | Closes one `tab` (`targetId`) or disposes the entire group and private context. |

Select a grouped tab in other tools with `connection: { port, group: "<name>", groupIndex: 0 }`. Tabs outside groups are untouched; `cleanup` disposes remaining private contexts.

## Which tab a call acts on

Without `target`, `group` or `newTab`, a call uses the tab `open --url` selected while it exists. Otherwise `connection.targetUrl` matches the targets whose URL contains it, pages first: a service worker or frame sharing a matching page's URL is not a candidate, and is chosen by URL only when no page matches (or by its `target` id from `tabs`). A call with no selector takes the one open page. Chrome's own pages (`chrome://`, `chrome-untrusted://`, `chrome-search://`, `chrome-extension://`, `devtools://`, such as the new tab page) count only when no web page is open: they need consent to open, so they are never a default task tab. An ambiguous selection fails with `TARGET_AMBIGUOUS` and `candidates`: every matching tab (`id`, `type`, `title`, query-stripped `url`), each with `next`, the same call with `connection.target` set to that tab. A `targetUrl` that matches no target fails with `TARGET_NOT_FOUND` and the same `candidates` shape, listing the tabs a call without that selector could pick (with `targetType`, the targets of that type).

## Default user browser and attach

### Default browser (`defaultBrowser: true`)

Chrome 136+ blocks external `--remote-debugging-port` on its default `User Data` directory, and Chrome 146+ Device Bound Session Credentials (DBSC) bind short-lived session refresh to the live browser's hardware key. With user consent:

1. Call `open` with `{ defaultBrowser: true, acknowledge: true, port: 9223, url: "https://app.example.com", allowOrigins: ["https://app.example.com"] }`.
2. `defaultBrowser: true` is **always visible (`headless: false` enforced)** and **always isolates agent tabs inside the purple `'Octocode🐙'` tab-strip group**.
3. `default-browser-bridge.mts` connects automatically across three tiers:
   - **`DevToolsActivePort` (`chrome://inspect/#remote-debugging`, Chrome 144+)**: holds one persistent upstream WebSocket (`bridgeMode: "devtools-active-port"`) so Chrome prompts **Allow** once and exposes full 59-domain CDP + purple **`Octocode🐙`** grouping.
   - **Bundled MV3 Extension (`extension/`)**: connects outbound to `/octocode-extension` (`chrome-extension://` origin required) with `chrome.debugger`, `chrome.tabGroups`, and `chrome.scripting`.
   - **macOS Chrome Scripting (`macos-jxa://`)**: zero-setup fallback (`bridgeMode: "macos-automation"`) supporting `Page.navigate`, `Runtime.evaluate`, and purple **`Octocode🐙`** tab-strip grouping; active non-eval CDP domains (`DOM.*`, `Accessibility.*`, `Input.*`, `Page.captureScreenshot`) fail fast with an instruction to enable `chrome://inspect/#remote-debugging`.
4. **Loopback & personal-tab protection**: `/json/*` HTTP routes reject non-loopback `Host`/`Origin` headers and cross-site `Sec-Fetch-Site` requests; `/json/list`, `tabs`, `run`, and `Target.closeTarget` expose **only** **`Octocode🐙`** tabs (`octoTabIds`); `Browser.close` is refused; and `cleanup` stops only the local bridge (`userBrowserPreserved: true`).

### Attach (`attach: true`)

`open` with `{ port, attach: true, acknowledge: true }` connects to an existing Chrome HTTP+WS debugging listener on `port` without launching Chrome or scanning other ports. Replies report `attached: true`, `browserVersion`, `profile` (`isolated` | `headless isolated` | `unknown`), `openTabCount`, and query-stripped `openTabs` (origin + path). Both contract and `/raw` engine layers refuse `attach` without `acknowledge: true`.

Consent is per browser launch and covers every later route on the port. Each `BROWSER_READY` reply records the browser it reported (`browserEndpoint`, the `/devtools/browser/<id>` path) in the port's session metadata. Runner commands (`run`, `check`, `script`, `cdp`, `snapshot`, `screenshot`, `protocol`, with or without a tab selector such as `connection.targetUrl`), `tabs`, `proxy`, cookie transfer (`open.cookies.from.port`, `/raw cookies --from-port` and `--to-port`) and `cleanup`'s disposal of tracked group contexts act on a browser only when this package launched it or `open` reported that same launch; any other listener is refused with the attach instruction, on the typed tools and `/raw` alike (`cleanup` skips the disposal and reports `disposedContexts: 0`). The cookie `acknowledge` stays a second, separate gate. A browser restarted on the port draws a new id and needs consent again.

The approval names one launch, and the connection is checked against it: the runner (cold and warm) compares the browser answering `/json/version` with the approved launch before it selects a tab and again after it opens the tab socket (or, when selection fails, before it reports why), and the `proxy` daemon connects through the approved `/devtools/browser/<id>` socket. A browser that took the port after the check (restart, port takeover) gets no command and none of its tabs is printed: the call fails with `not the one the consent check approved` only, closes a tab it opened there, and is safe to repeat.

Another browser's DevTools endpoint counts as that browser. A page loaded from `http://127.0.0.1:<port>/json…` shares that endpoint's origin and can open its page sockets, so a call on an approved browser that names a loopback URL (`127.0.0.0/8`, `localhost`, `*.localhost`, `[::1]`, `0.0.0.0`) served by a browser this workspace may not act on is refused before anything runs: `goto`, `newTab`, `cdp` params and `evaluate` text in plans (inline, file or stdin), `open` `url`, `tabs` URLs, `dev-check` `DEV_URL`, recipe options and the source of a `script` module. Loopback servers that are not a browser (dev servers) stay reachable. Run code in the sandbox reaches only the connected browser's port over the network: `fetch`, `WebSocket` and sockets to any other loopback port are refused (the browser's own pipe host, which keeps persistent CDP state for a Chrome `open` launched, stays reachable), and the pin (a port number or its decimal text) cannot be moved or widened once set. The URL check reads the call's text, so the document itself is checked too: before each `run` step that runs page JS (every op except `goto`, `history`, `reload`, `listen`, `waitEvent`, `readStream` and `protocol`; a `cdp` op when its method runs code: `Runtime.evaluate`, `callFunctionOn`, `compileScript`, `runScript`, `Debugger.evaluateOnCallFrame`, `setScriptSource`, `Page.addScriptToEvaluateOnNewDocument`), and when `script`, `check`, `snapshot` or `screenshot` selects its tab, a page or frame on a loopback host and another port that answers `/json/version` as a browser is refused with `DEVTOOLS_ENDPOINT_PAGE` (one probe per host and port per run, bounded at 2 s like the runner's own liveness check; a dev server answers no browser and stays usable). A `run` can still `goto` such a tab away. Not covered: JS that navigates and runs again inside one step (a `wait` expression that sets `location`, a `goto`'s `after` wait), a navigation that commits between the check and the step's first command, and the commands a `script` sends itself after selection.

The consent record is the workspace's session meta file. It is not tamper-proof: anything that can write the workspace can also reach the DevTools port directly, so the check is an agent policy, not an operating-system boundary. `check` with `recipe: "dev-check"` and no tab selector still runs only in an isolated Chrome this package launches; to check an attached browser, pass `connection.newTab` (or `target`, `targetUrl`, `group`).

### Remote browser (`remote`)

`open` with `{ port, remote, acknowledge: true }` attaches to a browser on someone else's machine (a cloud provider such as Browserbase, Browser Use Cloud, Steel, Hyperbrowser or Kernel, or any Chrome reachable over CDP). `remote` is a `ws://` or `wss://` browser WebSocket URL, or an `http(s)://host:port` DevTools endpoint resolved through `/json/version`. Ask the user first: the provider receives every page, cookie and typed input of the session. `acknowledge: true` is required, and `remote` cannot combine with `headless`, `noSandbox`, `cookies`, `attach`, `defaultBrowser`, `group`, `proxy` or `launch`.

The loopback bridge on `port` (default as for `open`; token-protected like `defaultBrowser`) holds one upstream WebSocket and presents the remote browser as a local port, so `tabs`, `run`, `cdp`, `check` and `flow` work unchanged. The remote browser is dedicated to the agent: every page target is visible and usable (no personal-tab filter, no tab group). A remote browser is treated as dedicated: browser-level methods (cookies, targets and the like) pass through, except `Browser.close`, which is refused. For an `http(s)` endpoint the credentials (query, userinfo) are sent only to the host and port you named; a `/json/version` that points its WebSocket elsewhere is refused, so pass the `ws(s)://` URL directly. A second `open` with the same URL and port reuses the bridge (`reused: true`); a different URL on the port replaces it. `cleanup --port <port>` stops the bridge only; the remote browser keeps running.

The URL usually carries an API key, so it never appears in argv (it travels on stdin to the engine and the bridge), is never written to disk (the bridge state file keeps a SHA-256), and replies, errors and logs show only `scheme://host/path`.

## URL schemes that need consent

Refused on `open.url`, plan `goto`, `newTab`, `tabs` URLs, and unacknowledged `Page.navigate` / `Target.createTarget` / `Network.loadNetworkResource` calls: `file:`, `chrome:`, `chrome-untrusted:`, `devtools:`, `chrome-extension:`, `view-source:`, `javascript:`, and `about:` other than `about:blank` (`data:` and `about:blank` remain allowed; raw `cdp` requires `acknowledge: true`). Full table: [cdp-protocol.md](cdp-protocol.md#safety-policy).

## Origin allowlist (`allowOrigins`)

`open` with `allowOrigins: ["https://app.example.com", "https://api.example.com"]` stores allowed origins for that port (`about:blank` is always allowed):

- Pre-flight check refuses off-list URLs on `open`, `tabs`, `newTab`, `goto`, `after.url`, `Page.navigate`, and `Target.createTarget` before touching Chrome.
- Mid-run check inspects `Page.frameNavigated`, `Page.getFrameTree`, child OOPIF targets, and opened windows on every step, failing on off-origin redirects.
- Scope: catches accidental agent typos and redirects; it is **not** a hostile-page sandbox (between-call navigations and raw `script` sockets are outside it).

## `noSandbox` and persistent `emulation`

- **`noSandbox: true`**: Passes `--no-sandbox --disable-setuid-sandbox` for container environments without user namespaces; open trusted pages only.
- **Persistent `emulation`**: `open` with `emulation` (`width`, `height`, `deviceScaleFactor`, `mobile`, `touch`, `userAgent`, `colorScheme`, `reducedMotion`, `timezone`, `locale`, `geolocation` requiring `acknowledge: true`, `cpuThrottle`, or `{reset: true}`) persists per port and re-applies automatically before every runner call until `{reset: true}` or `cleanup`. Connection-only grants like `Browser.grantPermissions` still belong inside a single `run`.
