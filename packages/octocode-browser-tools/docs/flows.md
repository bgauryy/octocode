# Flows: named, parametrized plans

A flow is a reusable `run` plan with `{{param}}` placeholders, optional finite `repeat`, and `expects` guidance. `flow run` expands parameters, validates the concrete plan with the standard `run` validator before connecting, and runs it on the executor.

## Commands

| Call | Behavior |
| --- | --- |
| `flow list` | Returns `{areas, more, total, returned, invalid, catalog}`: whole descriptions for the first rows (input flows first) and, in `more`, the names of every other flow by area, so one call names the whole catalog. Follow `next.flows` (`query` on `catalog` `/flows`) for remaining rows and `next.invalid` for unreadable workspace files. `source` appears on workspace flows; built-ins omit it. |
| `flow show <name> [--params JSON]` | Read-only definition `{name, description, area, sensitive, source, params, expects, valid, missing, spliceable, plan}`. `valid` is `true` only when no required param (or `acknowledge` on `sensitive` flows) is missing and the expanded `plan` passes full validation. Secret values render as `[secret:name]`. |
| `flow run <name> --params JSON` | Validates params and the expanded plan before connecting, executes the plan, scrubs secret values from saved files and output, and appends `[FLOW] {"flow","expects"}`. |
| `flow save <name> --plan file\|-` | Saves a plain plan or a typed playbook envelope `{description?, sensitive?, ownTab?, expects?, params?, plan}` (`params.<key>`: `{kind?: "string"\|"number"\|"boolean", required?, default?, secret?, enum?, pattern?, min?, max?, description?}`) to `<workspace>/.octocode/octocode-browser-tools/flows/<name>.json` (mode `0600`). Refuses built-in collisions, invalid param specs, or overwriting an existing file. |

```bash
octocode-browser-tools /cli flow --action show --name login-form --params '{"userLabel":"User","userValue":"bob","passwordLabel":"Password","passwordValue":"pw","submitName":"Sign in","successText":"Welcome"}'
octocode-browser-tools /cli flow --action run --name extract-links --params '{"url":"https://example.com/"}' --connection '{"port":9222}'
```

Filter the saved catalog directly with `query`:

```json
{
  "file": "<catalog from flow list>",
  "pointer": "/flows",
  "where": [{ "path": "/area", "op": "eq", "value": "input" }],
  "select": ["/name", "/description", "/sensitive"]
}
```

## Expansion, validation, and splicing rules

- **Typed placeholders**: `{{key}}` works inside string values only (never object keys). A standalone placeholder (`"width": "{{width}}"`) substitutes the typed scalar (`number`, `boolean`, or `string`); embedded placeholders interpolate text.
- **Optional pruning**: Standalone optional placeholders inside `params` (or steps whose placeholders are all absent) are dropped cleanly (`url` omitted skips `goto`), and `$step` references rebase automatically. Half-supplied paired steps (`field2Label` without `field2Value`) fail before connecting.
- **Repetition**: `repeat: {param, offset?, steps}` appends `steps` `params[param] + offset` times (`paginate-list` uses `maxPages`).
- **Sensitive flows & secrets**: `sensitive: true` requires `acknowledge: true`. Parameters marked `secret: true` (inferred automatically on `flow save` for names matching `pass`, `secret`, `token`, `api key`, `credential`) have no default and are scrubbed (`raw`, JSON-escaped, URL-encoded → `[REDACTED]`) across the run folder, stdout, and stderr.
- **Plan fragments**: Connection-scoped overrides (`Emulation.*`, `Fetch.*`, permissions) end when the run closes. Virtual time is the exception: it stays on the tab until the tab closes. Given `url`, `virtual-clock` opens it in a tab of its own and closes it after the run (refusing a tab selector); without `url` it advances the selected tab, which keeps its page state and its paused clock. Every run that calls `Emulation.setVirtualTimePolicy` gets a `[NOTE]` saying so. Use `flow show` to copy `plan.steps` and `plan.observe.afterMs` into a larger `run` plan; offset any `{"$step": N, "pointer": "..."}` references by the number of preceding steps (`pointer` addresses the raw CDP result directly, such as `/root/nodeId`).

| Validation feedback | Fix |
| --- | --- |
| `missing` / `Missing required param(s)` | Call `flow show` and pass the listed keys (including `acknowledge: true` for `sensitive` flows) in `params`. |
| `Unknown param` or type/bound/enum/pattern error | Match `params` types (`string \| number \| boolean`, `min`, `max`, `enum`, `pattern`); never pack JSON objects into scalar strings. |
| `valid: false` on expanded plan | Fix the reported plan constraint or supply/omit dependent optional steps together. |

## Built-in flows (59)

### Page workflows (6)

| Flow | Required params | Optional (default) | Behavior |
| --- | --- | --- | --- |
| `login-form` | `userLabel`, `userValue`, `passwordLabel`, `passwordValue` (secret), `submitName`, `successText` | `url` | Fills `textbox` fields by accessible name, submits, verifies `successText`, scrubs `passwordValue`. |
| `fill-form` | `field1Label`, `field1Value` | `url`, `field2..6` `Label`/`Value` pairs, `submitName`, `successText` | Fills up to 6 labelled fields (text, search, number, date/time, color) and optionally submits; a label shared with a heading, link or button resolves to the fillable field. |
| `extract-links` | none | `url`, `selector` (`a`) | Extracts `{text, href}` across matching elements. |
| `paginate-list` | `itemSelector`, `nextName` | `url`, `nextRole` (`link`), `maxPages` (`5`), `nextTimeoutMs` (`1500`) | Extracts each page and clicks `Next` with `optional: "break"` so final-page completion stops cleanly without duplicate reads. |
| `full-page-screenshot` | none | `url` | Captures tiled full-page screenshots (`SHOT_FULL=1`). |
| `console-network-audit` | `url` | none | Records `observe.network`, Runtime console/exceptions, snapshot, and screenshot on load. |

### Native input flows

All 8 input flows require `acknowledge: true` and accept optional `successText`. Coordinate flows use main-frame viewport CSS pixels without `act` hit testing. Non-secret flows end with a `snapshot`; `ime-input` omits the snapshot to prevent transformed secret leaks. Scope DOM steps to the target `frame` when needed.

| Flow | Required (plus `acknowledge`) | Optional (default) | Effect |
| --- | --- | --- | --- |
| `pointer-click` | `x`, `y` | `button` (`left`\|`right`\|`middle`\|`back`\|`forward`), `modifiers` (`0`) | Native pointer move, press, release (`Alt=1, Control=2, Meta=4, Shift=8`). |
| `wheel` | `x`, `y` | `deltaX` (`0`), `deltaY` (`0`), `modifiers` (`0`) | Native wheel delta (positive scrolls right/down). |
| `touch-tap` | `x`, `y` | `duration` | Native touch tap. |
| `touch-scroll` | `x`, `y` | `xDistance` (`0`), `yDistance` (`0`), `speed` | Native touch drag (positive distances scroll left/up). |
| `touch-pinch` | `x`, `y`, `scaleFactor` | `relativeSpeed` | Native pinch (`> 1` zooms in, `< 1` zooms out). |
| `ime-input` | `selector`, `text` (secret) | `selectionStart` (`0`), `selectionEnd` (`0`) | Focuses target, runs IME composition + commit (UTF-16 offsets). |
| `drop-file` | `x`, `y`, `file` | none | Native `dragEnter`/`dragOver`/`drop` of a local file; a drop the page does not handle opens the file in a tab, so select the intended tab with `connection.target` afterwards. |
| `select-options` | `selector`, `optionSelector` | none | Selects matching enabled `<option>` elements, fires `input`/`change`, and verifies exact selection (no shadow-root CSS). |

```json chrome=flow
{"action":"show","name":"pointer-click","params":{"x":120,"y":80,"button":"right","acknowledge":true}}
{"action":"show","name":"wheel","params":{"x":120,"y":80,"deltaY":400,"acknowledge":true}}
{"action":"show","name":"touch-tap","params":{"x":120,"y":80,"acknowledge":true}}
{"action":"show","name":"touch-scroll","params":{"x":120,"y":80,"yDistance":-400,"acknowledge":true}}
{"action":"show","name":"touch-pinch","params":{"x":120,"y":80,"scaleFactor":1.5,"acknowledge":true}}
{"action":"show","name":"ime-input","params":{"selector":"input[name=search]","text":"example","acknowledge":true}}
{"action":"show","name":"drop-file","params":{"x":120,"y":80,"file":"/absolute/file.txt","acknowledge":true}}
{"action":"show","name":"select-options","params":{"selector":"select[multiple]","optionSelector":"option[value='a'], option[value='b']","acknowledge":true}}
```

### Emulation, permissions, inspection, and audit fragments (31)

| Area | Flow | Params (default) | Saved output / effect |
| --- | --- | --- | --- |
| emulation | `emulate-device` | `width`, `height`; `deviceScaleFactor` (`1`), `mobile` (`false`), `touch` (`false`), `userAgent` | Overrides viewport, DPR, touch (`pointer: coarse`), and optional UA for the run. |
| emulation | `emulate-media` | `colorScheme` (`light`\|`dark`\|`no-preference`), `reducedMotion` (`reduce`\|`no-preference`) | Overrides CSS media features. |
| emulation | `cpu-throttle` | `rate` (`>= 1`) | Slows JS/layout CPU by `rate`. |
| emulation | `emulate-geolocation` | `latitude`, `longitude`; `accuracy` (`10`), `acknowledge` | Overrides `navigator.geolocation` (sensitive). |
| emulation | `emulate-timezone-locale` | `timezone`, `locale`, `acknowledge` (required with `timezone`) | Overrides timezone and locale. |
| emulation | `virtual-clock` | `budget` (`>= 1`); `url` (http(s): a throwaway tab of its own; omit to advance the selected tab), `policy` (`pauseIfNetworkFetchesPending`\|`advance`), `initialVirtualTime`, `waitTimeoutMs` (`10000`) | Fast-forwards timers, rAF, and `Date.now()` by `budget` ms (`saved/virtual-time.json`). |
| emulation | `network-mock` | `pattern`; `status` (`200`), `body` (base64), `trigger`, `ms` (`5000`), `acknowledge` | Fulfills first matching request through `Fetch`, then disables `Fetch` (`events-paused.jsonl`). |
| emulation | `block-urls` | `pattern`, `acknowledge` | Blocks matching URLPattern for the run. |
| permissions | `grant-permission` | `permission` (`geolocation`\|`notifications`\|`clipboardReadWrite`\|`clipboardSanitizedWrite`\|`midi`\|`sensors`), `origin`, `acknowledge` | Grants permission without UI prompt. |
| permissions | `clipboard-read` | `origin`, `acknowledge` | Grants clipboard permission and returns `navigator.clipboard.readText()`. |
| permissions | `clipboard-write` | `text`, `origin`, `acknowledge` | Grants clipboard permission and writes `text` safely via `Runtime.callFunctionOn` (`saved/clipboard-write.json`). |
| permissions | `webauthn-authenticator` | `protocol` (`ctap2`), `transport` (`internal`), `acknowledge` | Adds virtual passkey authenticator (`cdp-2.json` → `authenticatorId`). |
| input | `handle-dialog` | `accept` (`true`), `promptText`, `trigger`, `ms` (`5000`) | Evaluates `trigger` and answers the resulting JS dialog. |
| inspection | `css-styles` | `selector` | `saved/css-styles.json` (computed), `saved/css-matched.json` (rules). |
| inspection | `accessibility-tree` | none | `saved/ax-tree.json` (full AX tree). |
| inspection | `page-metrics` | none | `saved/metrics.json` (JS heap/layout metrics) + `cdp-3.json` (DOM counters). |
| inspection | `security-info` | `origin` (`https`) | `saved/security.json` (TLS/certificate chain). |
| inspection | `event-listeners` | `selector` | `saved/event-listeners.json` (type, capture, script location). |
| inspection | `dom-snapshot` | `computedStyle` (`display`) | `saved/dom-snapshot.json` (DOM, layout boxes, paint order, string table). |
| inspection | `indexeddb-dump` | `origin`, `pageSize` (`100`), `acknowledge` | `saved/idb-databases.json`, `idb-database.json`, `idb-data.json` (first store page; use `check storage-dump` for full inventory). No database: ends cleanly after the listing. |
| inspection | `cache-storage-dump` | `origin`, `pageSize` (`100`), `acknowledge` | `saved/cache-names.json`, `cache-entries.json` (first cache page). No cache: ends cleanly after the listing. |
| inspection | `service-worker-state` | `ms` (`3000`) | `events-registrations.jsonl`, `events-versions.jsonl`, `events-errors.jsonl`. |
| inspection | `system-info` | none | `saved/system-info.json` (GPU, model, switches; auto-routed to `browser` scope). |
| inspection | `storage-quota` | `origin` | `saved/storage-quota.json` (usage, quota, breakdown). |
| inspection | `save-storage-state` | `acknowledge` | Writes `0600` `saved/storage-state.json` (all cookies incl. `HttpOnly`) and `saved/local-storage-state.json` (importable via `open.cookies.from.storageState`). |
| inspection | `layer-tree` | `ms` (`3000`) | `events-layers.jsonl` (forces paint frame in headless). |
| audits | `web-vitals-a11y` | `url` | `saved/web-vitals-a11y.json` (`ttfbMs`, `domContentLoadedMs`, `loadMs`, `lcpMs`, `cls`, plus missing-alt/unlabeled-control/unnamed-button/title/lang findings) and `saved/web-vitals-metrics.json`. |
| audits | `audits-window` | `ms` (`3000`) | `events-issues.jsonl` (DevTools Issues). |
| audits | `bfcache-audit` | `awayUrl` (`about:blank`), `ms` (`1500`) | Navigates away and `history` `back`; records `Page.backForwardCacheNotUsed` in `events-bfcache.jsonl` (enable `BackForwardCache` feature in headless). |
| audits | `animation-timeline` | `ms` (`3000`) | `events-started.jsonl`, `events-updated.jsonl`, `events-canceled.jsonl`. |
| audits | `media-events` | `ms` (`3000`) | `events-events.jsonl`, `events-properties.jsonl`. |

### Extension, PWA, and persistent host flows (area `apps`, 14)

Unpacked Chrome extensions (`Extensions.*`), installable web apps (`PWA.*` over the `--remote-debugging-pipe` host), and across-call persistent target state (`block-urls-persist`, `logpoint-*`, `screencast-*`) run on an isolated Chrome launched by `open` (Firefox also runs `extension-install` and `extension-uninstall` natively over BiDi `webExtension`). State-changing flows are `sensitive` and require `acknowledge: true`.

| Flow | Required params | Effect |
| --- | --- | --- |
| `extension-install` | `path` (absolute unpacked directory), `acknowledge` | `Extensions.loadUnpacked`; `saved/extension.json` holds the extension `id`. |
| `extension-list` | none | `Extensions.getExtensions`; `saved/extensions.json` lists `id`, `name`, `version`, `path`, `enabled`. |
| `extension-reload` | `path`, `acknowledge` | One `Extensions.loadUnpacked` on the already loaded path: reloads in place (same id, `chrome.storage` kept, new manifest version listed). A broken manifest fails the run and leaves the loaded extension untouched. |
| `extension-uninstall` | `id`, `acknowledge` | `Extensions.uninstall`. |
| `extension-action` | `id`, `tab`, `acknowledge` | `Extensions.triggerAction` on the `tab` target id (from `cdp Target.getTargets {filter:[{type:"tab"}]}`: pick the entry with `embedderData.tabActive`). |
| `pwa-state` | `manifestId` | `PWA.getOsAppState` over Chrome's pipe host; `saved/pwa-state.json` holds `badgeCount` and `fileHandlers`. |
| `pwa-install` | `manifestId`, `acknowledge` (`installUrlOrBundleUrl` optional) | `PWA.install` over Chrome's pipe host. |
| `pwa-uninstall` | `manifestId`, `acknowledge` | `PWA.uninstall` over Chrome's pipe host. |
| `pwa-launch` | `manifestId`, `acknowledge` (`url` optional) | `PWA.launch` over Chrome's pipe host; `saved/pwa-launch.json` holds `targetId`. |
| `block-urls-persist` | `acknowledge` (`url` pattern optional; omit to clear) | Persistent `Fetch` URL blocker held across later `run` calls and reloads (`saved/blocked.json`). |
| `logpoint-set` | `urlRegex`, `lineNumber` (0-based), `expression` | Non-pausing `[LOGPOINT]` conditional breakpoint across reloads; resolves original source-mapped `.ts` lines (`saved/logpoint.json` -> `breakpointId`, `logFile`). |
| `logpoint-clear` | `breakpointId` | Removes a persistent logpoint set by `logpoint-set`. |
| `screencast-start` | none (`maxFrames` default `120`) | Records `Page.startScreencast` frames across later `run` calls (`saved/screencast.json`). |
| `screencast-stop` | none | Stops recording and writes `manifest.json` + self-contained `player.html` (`saved/screencast.json`). |

Downloads use `plan.observe.downloads: true` (returning top-level `downloadedFiles`) or `check downloads` so download paths remain confined to the run folder.
