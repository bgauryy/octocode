# Evidence files: put page data in a file, then search it

Captures stay in the run folder. The reply's `evidence` path names the JSON manifest, not a directory; `files` lists artifact paths relative to the workspace. Search those files or their containing run folder before reading content. Keep the workspace unchanged when resolving a returned relative path.

`check` is available in the full MCP preset, with `--tools check`, or through `/cli`. Discover a recipe's exact option names with `schema --command check --recipe <name> --json`; typed `check` inputs put these names under `options`.

## What saves what

| Data | Call | File in the run folder |
|---|---|---|
| Network traffic (HAR) | `check live-har-monitor` | `live-network.har` (Cookie and Set-Cookie header names stay with values redacted; `_cookies` lists cookie names, domain, path and block reasons, never values), `network-summary.json`, `resource-timing.json`, `events.ndjson` |
| Response bodies and HAR | `check network-body-har-fetch-check` | `network-bodies.json`, `network-body.har` |
| WebSocket, SSE, HTTP events | `check network-events` | `network-events.jsonl`, `network-events-coverage.json`, `payloads/<n>.txt\|.bin` |
| Storage, cookies, IndexedDB | `check storage-dump` | `storage-dump.json` |
| Page controls and text | `snapshot` step or `check page-snapshot` | `page-snapshot.json`, `page-nodes.txt`, `page-text.txt` |
| DOM tree | `script` template run | `dom-snapshot.json` |
| Page or element HTML | `check page-html` | `page.html`, `selector-<n>.html`, `frame-<n>.html` |
| Whole page archive | `check page-archive` | `page.mhtml` |
| Every resource body | `check page-resources` | `resources/<n>-<name>`, `resources-index.json` |
| Scripts and source | `check script-sources` | `scripts.json`, `scripts/` |
| Source maps | `check source-map` | `source-map-index.json`, map files |
| Console messages | `check console-log` | `console.jsonl` |
| Browser downloads (authorized by the user) | `check downloads` | `downloads/<file>`, `downloads-index.json` |
| Listened CDP events | `listen` + `waitEvent` steps | `events.ndjson` |
| A CDP domain: getters and events | `check cdp-domain` | `domain-<Domain>.json`, `domain-<Domain>/<method>.json` (results over 64 KB), `domain-<Domain>-index.json`, `domain-<Domain>.jsonl` |
| Any step result | `cdp` / `extract` steps; `evaluate` | `cdp-<n>.json`, `extract-<n>.json`; with `save?: name`: `saved/<name>` (HTML stays HTML) |
| Coverage, trace, heap, PDF | `check coverage` / `trace-capture` / `heap-snapshot` / `page-pdf` | `coverage.json`, `trace.json`, `heap.heapsnapshot`, `page.pdf` |

Plan step `save?: name` (on `evaluate`, `cdp`, `extract`) writes that step's raw result to `saved/<name>`: a file name only (letters, digits, `.`, `_`, `-`), unique in the plan. A string stays as is; an object is pretty JSON; a `cdp` step saves its `result`. A `cdp` step whose result has a top-level base64 `data` string (`Page.captureScreenshot`, `Page.printToPDF` without a stream) and `save` ending in `.png`, `.jpg`, `.jpeg`, `.webp`, `.pdf` or `.bin` writes the decoded bytes (mode 0600; a non-base64 `data` fails the step); `Page.captureSnapshot` with `save: 'page.mhtml'` writes the MHTML text. Any other name keeps the pretty JSON; the step's `cdp-<n>.json` still holds the payload.

## Page, console and download recipes

Each recipe loads its URL after its listeners attach (or reads the current page), writes whole files (mode 0600), lists them in an index, and prints counts plus the first `MAX_STDOUT_ITEMS` rows (default 10); stdout never carries page content. Every file named in an `[ARTIFACT]` line exists; a recipe's trailing note (`<path> (note)`) never reaches the reply: `files` holds pure workspace-relative paths, and `screenshot-manifest.json` lists its tiles the same way (relative to the workspace). A missing or refused Chrome method prints a `[FINDING]` and exits non-zero.

| Recipe | Files | Behavior |
|---|---|---|
| `page-html` | `page.html`, `frame-<n>.html`, `selector-<n>.html`, `html-index.json` | `page.html` is the whole document with its doctype. `frames`: one file per other frame (same-process and out-of-process). `selector`: one file per match, all matches; no match is a finding and exit 1. `shadow`: open shadow roots are serialized inline as declarative `<template shadowrootmode>` (needs `element.getHTML`); without it shadow content is absent. Index rows: `{file,url,frame,bytes,sha256,selector?}`. |
| `page-archive` | `page.mhtml`, `archive-index.json` | `Page.captureSnapshot` MHTML (Chrome writes `From`/`Subject` headers before `MIME-Version`). A refusal (experimental method, some headless builds) is a finding and exit 1. |
| `page-resources` | `resources/<n>-<name>`, `resources-index.json` | Documents, stylesheets, scripts, images, fonts, media from the resource tree of every frame. xhr/fetch bodies need `url`: Network is listened to before the load. `types` and `match` (URL substring) narrow; binaries (base64 bodies) are saved only with `binary`, otherwise counted in `skippedBinary` and noted. Index rows: `{n,url,type,mime,bytes,sha256,file,source:'resourceTree'|'network',frame}`. A resource Chrome never cached (a 404 image, a cross-origin iframe document) keeps a row with `error` and a `[FINDING] PAGE_RESOURCE_UNAVAILABLE`. |
| `console-log` | `console.jsonl` | One event per line: `{ts,level,source,type?,text,url,line,column,stack?}` from `Runtime.consoleAPICalled`, `Runtime.exceptionThrown` (level `error`, source `exception`) and `Log.entryAdded` (browser messages such as failed loads). `levels` filters (`warn` is `warning`). The file holds every selected event for the whole `ms` window. |
| `downloads` | `downloads/<file>`, `downloads-index.json` | Requires `DL_ACKNOWLEDGE: true` to record the user's authorization; ask only when that authorization is missing. `DL_URL` and `DL_MS` are required; `DL_CLICK_SELECTOR` clicks an observed control after navigation. Downloads go to `downloads/` (mode 0700) under a sanitized `suggestedFilename` (collisions get a numeric prefix); index rows contain `url`, `suggestedFilename`, `file`, `bytes`, `sha256`, `state` and any `error`. Require state `completed`, a saved `file`, and no `error` before using the bytes. No download, cancellation, timeout or a save failure fails the recipe. Default download behavior is restored afterwards. The recipe does not open or execute downloaded files. |

Limits: console events from out-of-process iframes need attach before they fire; a cross-origin iframe document is not cached by Chrome, so `page-resources` can only report it.

## Capture once, then search

Saving HAR, script source, HTML or traces is a capture; it does not require a browser download. Use `downloads` when the site sends a file attachment or an observed control starts a download. Listeners must attach before the event being diagnosed: use `MONITOR_URL`, `BODY_URL` or `SCRIPTS_URL` for a fresh load. Existing-page captures cannot reconstruct earlier network events, and lazy scripts require the interaction that loads them.

| Need | Typed `check` input shape |
|---|---|
| Network metadata for one load | `{"recipe":"live-har-monitor","options":{"MONITOR_URL":"<observed-url>","MONITOR_MS":5000}}` |
| Matching response bodies | `{"recipe":"network-body-har-fetch-check","options":{"BODY_URL":"<observed-url>","BODY_MATCH":"<observed-url-fragment>","BODY_WAIT_MS":5000}}` |
| Script source, including inline scripts | `{"recipe":"script-sources","options":{"SCRIPTS_INLINE":true}}` |
| An authorized file download | `{"recipe":"downloads","options":{"DL_URL":"<observed-url>","DL_MS":15000,"DL_ACKNOWLEDGE":true}}` |

Add `connection: {port, target}` from the selected browser. These durations are example observation windows, not proof that the application finished. Inspect pending requests, unreadable scripts and incomplete download rows; retain that scope in the answer. Add `DL_CLICK_SELECTOR` only when the observed page needs a click to start its download. [Script capture boundaries](scripts-and-sourcemaps.md#script-sources)

1. Locate artifacts from `files`. When the inventory is incomplete, copy `next.artifacts` unchanged, or filter the manifest's `/artifacts` array in a new `query`. Its rows contain `label` and `path`.
2. For JSON/JSONL arrays, filter with `query` before paging. HAR entries live under `/log/entries`; script inventory is the root array in `scripts.json`. Keep each source index/pointer so a projected hit can be read in full.
3. For a literal in source, HTML, text or logs, use Octocode `localSearch` with `matchString` and `view: "files"` to locate files, then search the selected file for line anchors and read those with `localFetch`. Hidden and ignored capture paths need the three flags below.

```sh
npx -y @octocodeai/octocode-chrome-devtools /cli query --file '<returned-evidence-manifest>' --pointer /artifacts --where '[{"path":"/path","op":"contains","value":".har"}]' --json
npx -y @octocodeai/octocode-chrome-devtools /cli query --file '<returned-har-path>' --pointer /log/entries --where '[{"path":"/response/status","op":"gte","value":400}]' --select '["/request/url","/response/status"]' --json
npx -y octocode-mcp localSearch '{"queries":[{"path":"<returned-capture-directory>","matchString":["<task-anchor>"],"view":"files","includeHidden":true,"includeIgnored":true,"defaultExcludes":false}]}'
npx -y octocode-mcp localSearch '{"queries":[{"path":"<observed-matching-file>","matchString":["<task-anchor>"],"contextLines":{"before":2,"after":2},"includeHidden":true,"includeIgnored":true,"defaultExcludes":false}]}'
npx -y octocode-mcp localFetch '{"queries":[{"path":"<observed-matching-file>","ranges":[{"startLine":1,"endLine":40}]}]}'
```

Replace the example range with the returned hit's range. Without local Octocode tools, use the installed `octocode-mcp` CLI; shell fallbacks are `rg -n -F` and `jq`. Inspect `octocode-mcp schema localSearch --view query` for unfamiliar inputs. A no-match covers only the searched spelling and scope.

Rows mode builds an offset index by streaming JSON arrays or JSONL, then reuses it for continuations; it still hashes the source for integrity and materializes each selected row. JSON-pointer windows stream the selected value into a private normalized format index, then reuse that index; they do not load a large selected string/object into memory. JSON-window offsets use the returned UTF-16 `unit`, while text/binary windows use source bytes. Follow the returned offset and length unchanged instead of converting units. Source hashes are verified again on every page. `select` narrows requested row fields without changing the saved source; changing filters starts a fresh query. Oversized rows have a full-value continuation. Search hits and previews do not establish absence or complete counts.

## When to classify

When many hits or large files must be judged by meaning (which requests look like auth, which scripts are trackers), run clasify over the folder or one file instead of reading it. Cite only after `next.read`. Keep literal lookups on `localSearch`.

Captures can hold secrets: share redacted forms, keep tokens out of chat.
