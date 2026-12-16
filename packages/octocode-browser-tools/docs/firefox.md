# Firefox (WebDriver BiDi) and Safari (W3C WebDriver)

Choose Firefox for headless checks or [Safari](#safari-macos-safaridriver) for a visible window on macOS. Chrome is the default and handles [CDP requests](#what-needs-chrome). Keep the same port for each command in a session.

## Try Firefox

Run these commands with the installed CLI. Firefox starts in an isolated profile. Check the URL in the tab list, then close the session.

```sh
octocode-browser-tools /cli open --browser firefox --port 9222 --url https://example.com
octocode-browser-tools /cli tabs --port 9222
octocode-browser-tools /cli cleanup --port 9222
```

## How Firefox is found

1. `OCTOCODE_FIREFOX_PATH`: the Firefox executable. On macOS the launcher resolves this path before starting Firefox. A missing file stops the launch.
2. macOS: `/Applications/Firefox*.app` (then `~/Applications`). Linux: `firefox` (then `firefox-esr`) on `PATH`. Windows: `Mozilla Firefox\firefox.exe` under Program Files, Program Files (x86) or `%LOCALAPPDATA%`.
3. Nothing found: the error names the variable and each location. No download and no npm dependency.

## What works on Firefox

| Tool | Firefox |
| --- | --- |
| `open` | `browser`, `port`, `url`, `headless` (default headless; `false` shows the window), `cookies: { from: { storageState } }` + `acknowledge: true`, and `emulation` (viewport, userAgent, timezone, locale, geolocation, colorScheme, reducedMotion). Reusing a live port navigates `url` in its tab. |
| `cleanup` | Stops Firefox and its host, removes the temporary profile and the port's records. |
| `tabs` | `list`, `groups`, `open` (`private: true` creates an isolated `browser.createUserContext`), `add`, and `close`; `connection.target`, `targetUrl`, and `group` + `groupIndex` select tabs. |
| `wait` | Timer, selector, role + name, ref, text, value, url, expression, `loadState: "load"`. |
| `check` | `dev-check`, `page-snapshot`, `page-screenshot`, `page-pdf`. |
| `flow` | `list`, `show`, `save`, plus `run` on `extension-install`, `extension-uninstall`, `save-storage-state`, `network-mock`, and any flow built from Firefox plan ops (`login-form`, `fill-form`, `extract-links`, `paginate-list`, `full-page-screenshot`). |
| `run` | Ops `goto`, `reload`, `history`, `act`, `wait`, `extract`, `evaluate`, `screenshot` (`SHOT_FULL`, `SHOT_SELECTOR`, `SHOT_FORMAT`, `SHOT_QUALITY`), `pdf`, `snapshot` (`SNAPSHOT_MAX`, `SNAPSHOT_PAGE`, `SNAPSHOT_URLS`, `SNAPSHOT_FIND`), plus `observe.network: true` (HAR 1.2 + console/exception/4xx/5xx findings), `routeFromHar` (`acknowledge: true`), and plan/step `dialog` (`accept`, `dismiss`, `{accept, promptText}`). |

`act` actions: `click`, `dblclick`, `rightclick`, `fill`, `type`, `press`, `hover`, `select`, `check`, `uncheck`, `focus`, `scroll`, `upload` (`input.setFiles`), plus `preview: true` (secret-redacted target/form preview without dispatching) and `cache` self-healing.

`snapshot` lists interactive and named elements from a page script as `e1..eN` (role, name, state) and saves `page-snapshot.json`. Each ref is the element's BiDi shared id, stored per port; acting by ref needs the snapshot of the same page and fails with "take a new snapshot" once the element is gone.

## Safari (macOS `safaridriver`)

Safari runs in a **visible automation window**. It rejects `headless: true`. Browser Tools uses `/usr/bin/safaridriver` unless you set `OCTOCODE_SAFARIDRIVER_PATH`.

1. If Safari hides the Develop menu, open **Safari → Settings → Advanced** and select **Show features for web developers**.
2. In **Develop → Developer Settings**, select **Allow remote automation**. This setting persists after cleanup. Apple's [WebDriver setup guide](https://developer.apple.com/documentation/safari-developer-tools/macos-enabling-webdriver) also covers the Terminal option.
3. Run the commands below. Look for the example URL in the tab list. Run `cleanup` even if the tab check fails.
4. If you enabled automation for this check alone, clear **Allow remote automation** when you finish.

```sh
octocode-browser-tools /cli open --browser safari --port 9223 --url https://example.com
octocode-browser-tools /cli tabs --port 9223
octocode-browser-tools /cli cleanup --port 9223
```

If Safari refuses the session, confirm the setting above and retry `open`. For a local form test, follow [live Safari verification](browser-verification.md#safari-on-macos).

### Supported Safari operations

- Use `open`, `tabs` (list only), `wait`, `run` and `cleanup`. Offline `flow` management (list, show, save), `query` and `schema` are also available.
- In a plan, use `goto`, `reload`, `history`, `act`, `wait`, `extract`, `evaluate` and `snapshot` with `SNAPSHOT_FIND`. Input options include `clear`, `upload`, `drag`, dialog handling, preview and caching.
- Capture a viewport or selected element as a PNG. Use `pdf` only when the installed driver supports printing.

## What needs Chrome

Choose Chrome for `cdp`, `protocol`, `script`, `proxy`, `webmcp`, `listen`, `waitEvent`, `readStream`, `wait` `networkIdle`, closed Shadow DOM / cross-origin OOPIF CDP attachment, `defaultBrowser`, `attach`, `remote`, `allowOrigins`, CDP `stealth`, and profiler/coverage/trace/heap `check` recipes.

## How Firefox BiDi relay works

Firefox allows one BiDi session per browser and keeps it for the browser's life, so a tool call cannot open its own session. `open` starts a detached host process (`src/engine/firefox/host.mts`) that launches Firefox with `--remote-debugging-port=<port>`, creates the session once and serves a loopback relay on a random port behind a random-token path. Each call connects to that relay. The port's session file (`cdp-session-<port>.json` in the workspace browser-state folder) records `browser: "firefox"`, the host and Firefox pids, the profile and the relay URL; `invocation.ts` reads it to send a call on that port to `src/engine/firefox/cli.mts` instead of the Chrome runner. Safari writes `safari-session-<port>.json` and routes calls to `src/engine/safari/cli.mts`.
