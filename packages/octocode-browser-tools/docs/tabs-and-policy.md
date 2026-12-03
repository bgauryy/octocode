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
