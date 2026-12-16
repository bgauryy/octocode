# Browser capture recipes

Run any of the 29 DevTools recipes with `check` (`{recipe, options, connection?}` on MCP and `/cli`) and inspect exact options with `/cli schema --command check --recipe <name> --json`. Artifacts land under `<workspace>/.octocode/octocode-browser-tools/tmp/`.

## Recipes (`check`, 29)

| Recipe | Purpose | Key options (`options`) |
| --- | --- | --- |
| `dev-check` | One-call URL load (auto-launches headless Chrome if needed) + console errors, source-mapped stacks, `4xx`/`5xx`, screenshot, WebMCP; the summary states the watched `monitoredMs` and unanswered `pending` requests ([request states](evidence-files.md#what-saves-what)); `settled` is true only when the wait condition held and every related source was observed throughout (else `unobserved` names each one), and shared workers whose requests are not all captured are listed in `sharedWorkersNotCaptured`; no phase (setup, the window, bodies, worker audits, source maps, cleanup) waits past `DEV_TIMEOUT_MS` from the check's start: setup or cleanup calls whose answers it does not have then are listed in `unanswered` (each with `by`, the consumer that sent it, and `waitedMs`; a call sent once something else spent the bound has `spentBy` instead of being reported as unanswered by Chrome: [capture gaps](evidence-files.md#what-saves-what)), source maps of the checked document still loading in `unresolvedSourceMaps` (each script once; on a reused tab, scripts of the previous document that Debugger replays are neither waited for nor listed); a setup call (Debugger, the capture's domains, related targets, navigation) unanswered there ends setup: the check returns what it has with `settled` false, that call in `unanswered`, and `setupUnfinished` stating that the page was not loaded or read (no screenshot, final URL or title, and no in-page WebMCP discovery: nothing is evaluated in the page; `[FINDING] DEV_CHECK_SETUP_UNFINISHED` in the reply's warnings); an unanswered WebMCP setup call is listed in `unanswered` too but leaves `settled` alone (WebMCP tools are not part of the network window); the screenshot and the page's final URL and title are read in the time left: none left, or no answer by then, leaves them out and `screenshotSkipped` / `pageNotRead` say why (`[FINDING] DEV_CHECK_SCREENSHOT_SKIPPED` / `DEV_CHECK_PAGE_NOT_READ`); a CDP connection that closes during the check is named once in `connectionClosed` with its phase (`[FINDING] CAPTURE_CONNECTION_CLOSED`), and what was captured before is kept; on a reused tab, entries Chrome replays from earlier loads are listed under `beforeWindow`, not counted | `DEV_URL` (required), `DEV_WAIT_UNTIL` (`load`\|`networkIdle`), `DEV_IDLE_MS`, `DEV_TIMEOUT_MS` (ceiling), `SHOT_FULL` |
| `page-snapshot` | `[PAGE]` title/URL + interactive/heading `e1…` refs (inlines same-process iframes; prints `FRAME_TARGET` for OOPIFs) + `page-snapshot.json` | `SNAPSHOT_OUTLINE`, `SNAPSHOT_ROOT` (`css\|eN\|rN`), `SNAPSHOT_MAX` (`60`), `SNAPSHOT_PAGE`, `SNAPSHOT_VIEWPORT`, `SNAPSHOT_TEXT`, `SNAPSHOT_URLS`, `SNAPSHOT_FIND` (text = case-insensitive substring, `/pattern/flags` = regex; prints only matches on role, name or loose static text; field values are never printed or saved, each under its ancestor path (landmarks, headings) with 1 item before and after, same `eN` refs as the full snapshot, so `act {ref}` works at once; `SNAPSHOT_MAX` matches per page, continuation `[NEXT]`; zero matches names what was searched; an invalid regex is refused; `page-snapshot.json` still holds every ref; combines with `SNAPSHOT_ROOT`/`SNAPSHOT_VIEWPORT`, not `SNAPSHOT_OUTLINE`), `SNAPSHOT_STDOUT=summary`, `SNAPSHOT_WAIT_*` |
| `page-screenshot` | Viewport, tiled full-page (`<= 8000 px`/tile), or element image + `screenshot-manifest.json` | `SHOT_FULL`, `SHOT_SELECTOR`, `SHOT_SCALE` (`0.25–1`), `SHOT_FORMAT` (`jpeg`\|`png`), `SHOT_QUALITY`, `SHOT_ANNOTATE` |
| `page-pdf` | Streamed `Page.printToPDF` → `page.pdf` | `PDF_LANDSCAPE`, `PDF_PRINT_BACKGROUND`, `PDF_SCALE` (`0.1–2`) |
| `page-html` | Document, frame, and pierced open/closed shadow HTML → `page.html`, `html-index.json` | `HTML_URL`, `HTML_SELECTOR`, `HTML_FRAMES`, `HTML_SHADOW` ([details](evidence-files.md#page-console-and-download-recipes)) |
| `page-archive` | Single-file MHTML snapshot → `page.mhtml` | `ARCHIVE_URL` |
| `page-resources` | Saved frame/network resource bodies → `resources/`, `resources-index.json` | `RESOURCES_URL`, `RESOURCES_TYPES`, `RESOURCES_MATCH`, `RESOURCES_BINARY` |
| `console-log` | Runtime console, uncaught exceptions, and browser `Log` entries → `console.jsonl`; entries from before the capture are marked `beforeWindow` and counted apart | `CONSOLE_MS` (required), `CONSOLE_URL`, `CONSOLE_LEVELS` |
| `downloads` | Authorized file download staging + SHA-256 verification → `downloads/`, `downloads-index.json` | `DL_URL`, `DL_MS`, `DL_ACKNOWLEDGE` (all required), `DL_CLICK_SELECTOR` |
| `live-har-monitor` | Redacted HAR 1.2 + timing + console errors (no bodies) → `live-network.har` | `MONITOR_URL`, `MONITOR_MS` (`30000`), `SLOW_MS`, `MAX_STDOUT_ITEMS`, `MONITOR_TIMEOUT_MS` (bound beyond the window, `30000`) |
| `network-body-har-fetch-check` | HAR + matched HTTP response bodies → `network-bodies.json`, `network-body.har` (`coverage.settled`, gaps as in [capture gaps](evidence-files.md#what-saves-what)) | `BODY_URL`, `BODY_MATCH`, `BODY_WAIT_MS` (`3000`), `BODY_TIMEOUT_MS` (bound beyond the window, `30000`) |
| `network-events` | Ordered WebSocket frames, SSE messages, and HTTP events → `network-events.jsonl`, `payloads/` | `NETEVENTS_MS` (required), `NETEVENTS_URL`, `NETEVENTS_MATCH`, `NETEVENTS_KINDS`, `NETEVENTS_TIMEOUT_MS` (bound beyond the window, `30000`) ([details](storage-and-network.md#network-events)) |
| `network-conditions` | Offline, latency/bandwidth throttling, URL blocking, and `Fetch` mocks → `network-conditions.json` | `NETCOND_URL` (required), `NETCOND_OFFLINE`, `NETCOND_LATENCY_MS`, `NETCOND_DOWN_KBPS`, `NETCOND_UP_KBPS`, `NETCOND_BLOCK_URLS`, `NETCOND_EXTRA_HEADERS`, `NETCOND_MOCKS` |
| `storage-dump` | Scoped `localStorage`, `sessionStorage`, `IndexedDB`, `CacheStorage`, SW, and cookies → `storage-dump.json` | `STORAGE_DUMP_URL`, `STORAGE_DUMP_INCLUDE_VALUES`, `STORAGE_DUMP_IDB_RECORDS` ([details](storage-and-network.md#storage-dump)) |
| `performance-measure-check` | Score `0–100` + LCP, CLS, interaction/input diagnostics (keeps headless painting) | `MEASURE_URL` or `MEASURE_EXISTING`, `PERF_WAIT_MS` |
| `network-measure-check` | Score `0–100` + slow/failed request findings across related frames/workers | `MEASURE_URL` or `MEASURE_EXISTING`, `NET_WAIT_MS`, `NET_SLOW_MS`, `NET_TIMEOUT_MS` (bound beyond the window, `30000`) |
| `storage-measure-check` | Score `0–100` + browser-wide cookie flags & page storage findings | `MEASURE_URL` or `MEASURE_EXISTING`, `STORAGE_WAIT_MS` |
| `coverage` | Precise V8 JS + Blink CSS unused-byte breakdown → `coverage.json`, `coverage-ranges.json` | `COVERAGE_URL`, `COVERAGE_MS`, `COVERAGE_JS`, `COVERAGE_CSS` ([details](coverage-trace-flags.md)) |
| `trace-capture` | Streamed Chromium trace for Perfetto/DevTools → `trace.json` | `TRACE_MS` (required), `TRACE_URL`, `TRACE_CATEGORIES` |
| `heap-snapshot` | Streamed V8 heap snapshot → `heap.heapsnapshot` | `HEAP_COLLECT_GARBAGE` |
| `script-sources` | Loaded JS and Wasm sources → `scripts.json`, `scripts/` | `SCRIPTS_URL`, `SCRIPTS_RELOAD`, `SCRIPTS_MATCH`, `SCRIPTS_INLINE` ([details](scripts-and-sourcemaps.md#script-sources)) |
| `source-map` | ECMA-426 regular & indexed VLQ source-map resolver → `source-map-index.json`, `sources/` | `SOURCEMAP_SCRIPT` (required), `SOURCEMAP_POSITIONS`, `SOURCEMAP_LIST_SOURCES`, `SOURCEMAP_SAVE_SOURCES` |
| `cdp-domain` | Parameterless getter dump + event stream for any installed domain | `CDPDOM_DOMAIN` (required), `CDPDOM_MODE`, `CDPDOM_MS`, `CDPDOM_METHODS`, `CDPDOM_URL` ([details](cdp-protocol.md#domain-dump-and-event-recording-check-cdp-domain)) |
| `webmcp-tools` | List or invoke W3C WebMCP page tools | `WEBMCP_ACTION`, `WEBMCP_TOOL`, `WEBMCP_INPUT`, `WEBMCP_FRAME`, `WEBMCP_WAIT_MS` |
| `dom-operations-check` | Single or batched trusted DOM action + `[VERIFY]`/`[DIFF]` readback | `DOM_REF`/`DOM_SELECTOR`/`DOM_ROLE`+`DOM_NAME`, `DOM_ACTION`, `DOM_VALUE`, `DOM_STEPS`, `DOM_WAIT_*` |
| `actionability-diagnostics` / `graph-actionability-check` | Classify empty/blocked/JS-shell pages or extract operable graph rows | `options: {}` on MCP (accepts `/raw` trailing flags `--url`, `--wait-ms`, `--selectors`, `--limit`) |
| `stealth-check` / `affiliates-stealth-check` | Detector-page verification with `connection.stealth: true` | `STEALTH_CHECK_URL`, `AFFILIATES_CHECK_URL` |

## Offline saved-evidence helpers (`helper`)

Call `query` directly for JSON/JSONL/byte paging, or invoke specialized offline readers with `helper` `{name, args}` (`snapshot-query`, `measure-query`, `har-pager`, `har-redact`, `api-replay`):

```bash
for c in performance network storage; do
  octocode-browser-tools /raw check "$c-measure-check" --port 9222 --target <id> --options '{"MEASURE_URL":"<url>"}'
  octocode-browser-tools /raw measure-query --latest --view findings
done
octocode-browser-tools /raw har-pager <run>/live-network.har --filter failures --format json
```

## Key operational rules

- **Per-target snapshot refs**: Snapshot `eN` refs are stored per target ID so switching tabs preserves each tab's refs; refresh after navigation.
- **Response bodies & HAR redaction**: `Network.getResponseBody` requires attaching before navigation (`BODY_URL`). Share only `har-redact` output (`--keep-bodies` requires manual secret review).
- **Unavailable data**: Missing evaluations or refused areas report explicit errors rather than inflating `0–100` measurement scores. Next: custom logic → [script-patterns.md](script-patterns.md); failures → [recovery.md](recovery.md).
