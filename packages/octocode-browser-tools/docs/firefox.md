# Firefox (WebDriver BiDi)

`open {browser: "firefox"}` launches an isolated Firefox and serves a core subset of the tools over WebDriver BiDi. Firefox removed the Chrome DevTools Protocol, so everything that is CDP-shaped stays Chrome-only. `chrome` is the default browser.

```bash
octocode-browser-tools /cli open --browser firefox --port 9222 --url https://example.com
octocode-browser-tools /cli cleanup --port 9222
```

## How Firefox is found

1. `OCTOCODE_FIREFOX_PATH`: the firefox executable. A path that does not exist is an error, not a fallback.
2. macOS: `/Applications/Firefox*.app` (then `~/Applications`). Linux: `firefox` (then `firefox-esr`) on `PATH`. Windows: `Mozilla Firefox\firefox.exe` under Program Files, Program Files (x86) or `%LOCALAPPDATA%`.
3. Nothing found: the error names the variable and each location. No download and no npm dependency.

## What works

| Tool | Firefox |
| --- | --- |
| `open` | `browser`, `port`, `url`, `headless` (default headless; `false` shows the window). Reusing a live port navigates `url` in its tab. |
| `cleanup` | Stops Firefox and its host, removes the temporary profile and the port's records. |
| `tabs` | Lists Firefox browsing contexts (`id`, `title`, `url`); `connection.target` takes one of those ids, `connection.targetUrl` a unique URL substring. |
| `wait` | Timer, selector, text, url, expression, `loadState: "load"` (as a one-step `run`). |
| `snapshot`, `screenshot` | Options `SNAPSHOT_MAX`, `SNAPSHOT_PAGE`, `SNAPSHOT_URLS`; `SHOT_FULL`, `SHOT_SELECTOR`, `SHOT_FORMAT`, `SHOT_QUALITY`. |
| `run` | Ops `goto`, `reload`, `history`, `act`, `wait`, `extract`, `evaluate`, `screenshot`, `pdf`, `snapshot`. |

`act` actions: `click`, `dblclick`, `rightclick`, `fill`, `type`, `press`, `hover`, `select`, `check`, `uncheck`, `focus`, `scroll`. A target is `ref`, `selector`, `role` + `name` (exact accessible name through BiDi's accessibility locator, then a unique case-insensitive substring), or `name` alone, with `nth`. Clicks, hover and typing are real BiDi input events; `fill` sets the value and fires `input` and `change`.

`snapshot` lists interactive and named elements from a page script as `e1..eN` (role, name, state) and saves `page-snapshot.json`. Each ref is the element's BiDi shared id, stored per port; acting by ref needs the snapshot of the same page and fails with "take a new snapshot" once the element is gone. Frames are not entered.

Replies, evidence files, `files`, summaries and stop-at-first-failing-step (`optional` skips) match Chrome's. `extract` always writes `extract-N.json`; `evaluate` and `extract` accept `save`. Screenshots are jpeg by default (`SHOT_FORMAT: "png"`), PDFs come from `browsingContext.print`. Only `http(s)` and `about:blank` URLs load.

## What needs Chrome

Everything else fails at once with one message that lists what Firefox supports, and nothing is faked:

- Tools: `cdp`, `protocol`, `check` recipes, `script`, `flow`, `proxy`, tab groups (`tabs` actions other than list), `dev-check`.
- Plan: `cdp`, `protocol`, `listen`, `waitEvent`, `readStream`, `webmcp` ops; `observe`, `routeFromHar`, `enable`, `dialog`, `traceEvents`, `commandMs`; step `frame` and `session`; `wait` with `networkIdle`; `act` with `holdMs`, `toRef`, `toSelector`, `cache`, and the `inspect` action.
- `open` fields: `launch` (Chrome flags, stealth, proxy), `cookies`, `defaultBrowser`, `attach`, `remote`, `group`, `noSandbox`, `allowOrigins`, `emulation`, `acknowledge`.
- Connection selectors other than `port`, `target`, `targetUrl`.

## How it works

Firefox allows one BiDi session per browser and keeps it for the browser's life, so a tool call cannot open its own session. `open` starts a detached host process (`src/engine/firefox/host.mts`) that launches Firefox with `--remote-debugging-port=<port>`, creates the session once and serves a loopback relay on a random port behind a random-token path. Each call connects to that relay. The port's session file (`cdp-session-<port>.json` in the workspace browser-state folder) records `browser: "firefox"`, the host and Firefox pids, the profile and the relay URL; `invocation.ts` reads it to send a call on that port to `src/engine/firefox/cli.mts` instead of the Chrome runner. Firefox runs outside the Node permission sandbox that wraps Chrome's runner.
