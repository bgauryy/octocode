# Evidence files: save page data to disk, then query it

Captures live in a timestamped run folder inside each browser session's own tmp directory (`open` returns `sessionTmpDir`: `<workspace>/.octocode/octocode-browser-tools/tmp/sessions/<sessionKey>/<run>/`). Each reply's `evidence` field is the JSON manifest path (not a directory), and `files` lists workspace-relative artifact paths. Keep the same workspace when resolving relative paths. Inspect exact recipe options with `/cli schema --command check --recipe <name> --json`.

## What saves what

| Evidence | Call | Saved files |
| --- | --- | --- |
| Network HAR & timing | `check live-har-monitor` | `live-network.har` (`Cookie`/`Set-Cookie` values redacted; `_cookies` keeps names/flags only), `network-summary.json`, `resource-timing.json`, `events.ndjson` |
| Response bodies + HAR | `check network-body-har-fetch-check` | `network-bodies.json`, `network-body.har` |
| WebSocket, SSE & HTTP stream | `check network-events` | `network-events.jsonl`, `network-events-coverage.json`, `payloads/<n>.txt\|.bin` |
| Storage, cookies & IndexedDB | `check storage-dump` | `storage-dump.json` (values redacted unless `STORAGE_DUMP_INCLUDE_VALUES=true`) |
| Controls & page text | `snapshot` step or `check page-snapshot` | `page-snapshot.json`, `page-nodes.txt`, `page-text.txt` |
| Layout DOM snapshot | `flow run dom-snapshot` or `DOMSnapshot.captureSnapshot` | `saved/dom-snapshot.json` or `cdp-<n>.json` |
| Document, frame & shadow HTML | `check page-html` | `page.html`, `selector-<n>.html`, `frame-<n>.html`, `html-index.json` |
| MHTML archive | `check page-archive` | `page.mhtml`, `archive-index.json` |
| Frame resource bodies | `check page-resources` | `resources/<n>-<name>`, `resources-index.json` |
| Loaded JS/Wasm & source maps | `check script-sources` / `source-map` | `scripts.json`, `scripts/`, `source-map-index.json`, `sources/<idx>/` |
| Console & exceptions | `check console-log` | `console.jsonl` |
| Authorized downloads | `check downloads` or `observe.downloads` | `downloads/<file>`, `downloads-index.json`, `downloads-unassigned.json` |
| Listened CDP events | `listen` step | `events-<id>.jsonl` |
| Whole CDP domain dump | `check cdp-domain` | `domain-<Domain>.json`, `domain-<Domain>/<method>.json` (`> 64 KB`), `domain-<Domain>-index.json`, `domain-<Domain>.jsonl` |
| Plan step results | `cdp`, `extract`, `evaluate`, `webmcp` | `cdp-<n>.json`, `extract-<n>.json`; with `save: "<name>"` → `saved/<name>` |
| Coverage, trace, heap, PDF | `check coverage` / `trace-capture` / `heap-snapshot` / `page-pdf` | `coverage.json`, `coverage-ranges.json`, `trace.json`, `heap.heapsnapshot`, `page.pdf` |

Step `save: "<name>"` (`[A-Za-z0-9._-]+`, unique per plan) writes strings verbatim, objects as formatted JSON, base64 `data` payloads (`Page.captureScreenshot`, `Page.printToPDF`) with `.png`/`.jpg`/`.jpeg`/`.webp`/`.pdf`/`.bin` extensions as decoded bytes (mode `0600`), and `Page.captureSnapshot` with `save: "page.mhtml"` as MHTML text.

## Page, console and download recipes

Recipes attach listeners before loading their optional URL, write mode-`0600` files, emit an index, and print counts plus up to `MAX_STDOUT_ITEMS` (`10`) summary lines without dumping page content to stdout.

| Recipe | Saved files | Behavior and boundaries |
| --- | --- | --- |
| `page-html` | `page.html`, `frame-<n>.html`, `selector-<n>.html`, `html-index.json` | Full document + doctype; `frames` writes each child/OOPIF frame; `selector` writes every match (exit `1` on 0 matches); `shadow` serializes open and closed shadow roots inline as `<template shadowrootmode="open\|closed">` through `element.getHTML` and pierced CDP `DOM` inspection. |
| `page-archive` | `page.mhtml`, `archive-index.json` | `Page.captureSnapshot` MHTML; exits `1` with `[FINDING]` if unsupported by the build. |
| `page-resources` | `resources/<n>-<name>`, `resources-index.json` | Frame resource tree (+ XHR/fetch when `url` loads fresh). Narrow with `types` and `match`; pass `binary` to save base64 assets (otherwise counted in `skippedBinary`). Uncached 404/cross-origin frame docs emit `PAGE_RESOURCE_UNAVAILABLE`. |
| `console-log` | `console.jsonl` | `{ts, level, source, type?, text, url, line, column, stack?}` across `Runtime.consoleAPICalled`, `Runtime.exceptionThrown`, and `Log.entryAdded` for `CONSOLE_MS`; filter with `levels`. |
| `downloads` | `downloads/<file>`, `downloads-index.json`, `downloads-unassigned.json` | Requires `DL_URL`, `DL_MS`, and `DL_ACKNOWLEDGE: true` (optional `DL_CLICK_SELECTOR`). Require `state: "completed"`, saved `file`, and no `error` before reading bytes; ambiguous duplicate filenames land in `downloads-unassigned.json` and fail the recipe. Restores default download behavior on exit. |

## Capture once, then search

Attach before the event being diagnosed (`MONITOR_URL`, `BODY_URL`, `SCRIPTS_URL`); existing-page captures cannot reconstruct past network traffic, and lazy bundles need the interaction that loads them ([script boundaries](scripts-and-sourcemaps.md#script-sources)).

| Need | Typed `check` input |
| --- | --- |
| Load network metadata | `{"recipe":"live-har-monitor","options":{"MONITOR_URL":"<url>","MONITOR_MS":5000}}` |
| Matching HTTP response bodies | `{"recipe":"network-body-har-fetch-check","options":{"BODY_URL":"<url>","BODY_MATCH":"<fragment>","BODY_WAIT_MS":5000}}` |
| Loaded scripts (with inline) | `{"recipe":"script-sources","options":{"SCRIPTS_INLINE":true}}` |
| Authorized file download | `{"recipe":"downloads","options":{"DL_URL":"<url>","DL_MS":15000,"DL_ACKNOWLEDGE":true}}` |

1. **Locate artifacts**: Read `files` or query `/artifacts` on `evidence` (`{label, path}`).
2. **Filter structured arrays (`query` row mode)**: Stream JSON arrays (`/log/entries`, `scripts.json`) or JSONL with `where` and optional `select` before paging. Offset indexes persist on disk and verify source SHA-256 on every page; oversized rows include a full-value continuation.
3. **Slice text, binary, or JSON pointers (`query` window mode)**: Pass `offset` + `length` (`text`/`binary` use source bytes; `json` pointers stream a private normalized index in UTF-16 units without loading the whole value into memory). Pass returned continuations unchanged; changing filters starts a fresh query.
4. **Search literal text**: Run Octocode `localSearch` (`includeHidden: true`, `includeIgnored: true`, `defaultExcludes: false`), then fetch narrow line ranges with `localFetch` (shell fallback: `rg -n -F` and `jq`).

```sh
npx -y @octocodeai/octocode-browser-tools /cli query --file '<returned-evidence-manifest>' --pointer /artifacts --where '[{"path":"/path","op":"contains","value":".har"}]' --json
npx -y @octocodeai/octocode-browser-tools /cli query --file '<returned-har-path>' --pointer /log/entries --where '[{"path":"/response/status","op":"gte","value":400}]' --select '["/request/url","/response/status"]' --json
npx -y @octocodeai/octocode-mcp localSearch '{"queries":[{"path":"<returned-capture-directory>","matchString":["<task-anchor>"],"view":"files","includeHidden":true,"includeIgnored":true,"defaultExcludes":false}]}'
npx -y @octocodeai/octocode-mcp localSearch '{"queries":[{"path":"<observed-matching-file>","matchString":["<task-anchor>"],"contextLines":{"before":2,"after":2},"includeHidden":true,"includeIgnored":true,"defaultExcludes":false}]}'
npx -y @octocodeai/octocode-mcp localFetch '{"queries":[{"path":"<observed-matching-file>","ranges":[{"startLine":1,"endLine":40}]}]}'
```

## Where everything is stored & cleanup

All runtime state, captures, and durable data stay inside `<workspace>/.octocode/octocode-browser-tools/` (git-ignored, mode `0700`/`0600`):

| Path | Contents | Lifecycle / Cleanup |
| --- | --- | --- |
| `tmp/sessions/<sessionKey>/<run>/` | Per-session timestamped run captures (`evidence`, screenshots, HARs, snapshots, `saved/`, `downloads/`), plus `screencasts/`, `logpoints/`, `scratch/` | Readable after `cleanup`; auto-pruned after 3 days (`RUN_DIR_MAX_AGE_DAYS`) or with `cleanup { pruneDays }` / `helper prune` |
| `tmp/browser-state/` | Active port session files (`cdp-session-<port>.json`, `safari-session-<port>.json`), isolated Chrome/Firefox profiles, `session-tmp-<port>.json`, `active-session.json` | Deleted on `cleanup` (stops browser/bridge + removes isolated profile) |
| `tmp/session-meta/port-<port>/` | Per-port emulation, group, and origin metadata | Cleared on `cleanup` and pruned by age |
| `tmp/{adapter,api-responses,evidence-index,flow-catalog,json-pointer-index,protocol,protocol-cache,proxy-captures,plans,redacted-har}/` | Ephemeral caches & indexes | Auto-pruned after 3 days and by `cleanup { pruneDays }` / `helper prune` |
| `tmp/helpers/` | Content-addressed staged sandbox helper modules (`.stage-hash`) | Reused across runs |
| `action-cache.json` | Self-healing `act.cache` locators (keyed by origin + label, zero field values) | Bounded LRU per origin |
| `flows/<name>.json` | User-saved playbooks from `flow save` (`0600`) | Persistent until deleted |
| `sessions/<id>/` | Durable research sessions from `session start` | Closed with `session close` |

## Semantic scouting (`clasify`)

When many hits or unread captures must be triaged by meaning rather than exact keywords, pass file references or a `localSearch` query to `octocode-mcp clasify` ([clasify-screen.md](clasify-screen.md)) and cite only after reading `next.read`. Keep raw tokens and unredacted captures out of chat.
