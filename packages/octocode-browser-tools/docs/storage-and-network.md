# Storage and network capture recipes

Cookie imports (`open.cookies` or `/raw cookies`) read the destination jar back after writing and verify identity, value, and requested attributes without printing values; verify application login separately after navigating.

| Recipe | Question answered | Options |
| --- | --- | --- |
| `storage-dump` | What does this origin store in the browser? | `STORAGE_DUMP_URL`, `STORAGE_DUMP_INCLUDE_VALUES`, `STORAGE_DUMP_IDB_RECORDS` |
| `network-events` | Which WebSocket, SSE, and HTTP events fire in a window? | `NETEVENTS_URL`, `NETEVENTS_MS` (required), `NETEVENTS_MATCH`, `NETEVENTS_KINDS` |
| `network-conditions` | How does the page behave offline, throttled, blocked, or mocked? | `NETCOND_URL` (required), `NETCOND_OFFLINE`, `NETCOND_LATENCY_MS`, `NETCOND_DOWN_KBPS`, `NETCOND_UP_KBPS`, `NETCOND_BLOCK_URLS`, `NETCOND_EXTRA_HEADERS`, `NETCOND_MOCKS` |

## `storage-dump`

Inventories storage for the selected root page (after optional `STORAGE_DUMP_URL`), preferring the root frame's storage key:

| Area | Captured detail | Scope boundary |
| --- | --- | --- |
| `localStorage` / `sessionStorage` | All keys; values redacted (`{"redacted":true,"type":"string","bytes":N}`) by default | Selected page realm (`sessionStorage` is tab-scoped). |
| `IndexedDB` | Databases, stores, indexes, key paths, counts; optional first `STORAGE_DUMP_IDB_RECORDS` records/store | Sampled in key order; redacted unless `STORAGE_DUMP_INCLUDE_VALUES=true`. |
| `CacheStorage` | All caches and paged request URL/method/status/header metadata | Metadata only (no cached bodies). |
| `Service workers` | `navigator.serviceWorker.getRegistrations()` scope + version states; optional CDP IDs (`null` when absent) | Scoped to the root storage key. |
| `Cookies` | Name, domain, path, flags, expiry, size, partition key | `Network.getCookies` for the current page URL (`storage-measure-check` inventories browser-wide cookies). |

- `STORAGE_DUMP_INCLUDE_VALUES=true` writes raw values only to `storage-dump.json` (mode `0600`) and prints `[FINDING] SECRET_VALUES_SAVED` — treat the file as a secret.
- Refused areas populate `errors[]` with `[FINDING] STORAGE_DUMP_UNAVAILABLE` (exit `1`); inspect `complete` and `errors` before claiming absence. Flow fragments `indexeddb-dump` and `cache-storage-dump` read only the first store/cache page.

```
[METRIC] STORAGE_DUMP origin=http://127.0.0.1:3000 localStorage=1 sessionStorage=1 idbDatabases=1 idbStores=1 idbEntries=5 idbRecordsSaved=0 caches=1 cacheEntries=1 serviceWorkers=0 cookies=1 valuesRedacted=true
[ARTIFACT] STORAGE_DUMP .../storage-dump.json
```

## Request inventory, then detail

Use `live-har-monitor` for request/status/timing HARs, `network-body-har-fetch-check` for response bodies, and `network-events` for WebSocket/SSE frames + HTTP event ordering. Attach before the load or action being diagnosed. All three (plus `network-measure-check` and `run` `observe.network`) auto-attach protocol-related child iframes and dedicated/shared/service workers recursively; unrelated workers require explicit target selection.

```json chrome=query
{
  "file": "<returned-har-path>",
  "pointer": "/log/entries",
  "where": [{ "path": "/request/url", "op": "contains", "value": "<observed-api-fragment>" }],
  "select": ["/request/url", "/response/status", "/time"]
}
```

Use the matched row's `sourcePointer` in a fresh `query` (`offset: 0`) or search `network-bodies.json` ([capture and search commands](evidence-files.md#capture-once-then-search)).

## `network-events`

Attaches before `Network.enable` and optional `NETEVENTS_URL`, recording `NETEVENTS_MS`:

- `network-events.jsonl`: `{n, t, sessionId, frameId?, kind: "websocket"|"sse"|"http", type, requestId, url, ...}`. Earlier open WebSockets do not replay `webSocketCreated`.
- `payloads/<n>.txt` (WS text / SSE) and `.bin` (binary WS frames) store full unclipped payloads; treat payload sidecars as secrets.
- `Authorization`, `Cookie`, `Set-Cookie`, and `Proxy-Authorization` values become `[redacted N chars]`; `request-extra` / `response-extra` record cookie names/flags/blockReasons only. Redirect-ambiguous ExtraInfo events retain `url: null, urlAssociation: "unresolved-redirect-hop"` (and `304` wire statuses can pair with cached `200` logical statuses).
- `network-events-coverage.json` records `targetEvents` (attached child sessions, pause/resume, domain errors), `filteredOut` counts for `NETEVENTS_MATCH` / `NETEVENTS_KINDS`, and `settled` (the window ran in full, every related source was observed, no setup call went unanswered); a setup call unanswered within `NETEVENTS_TIMEOUT_MS` is listed in `unanswered` and the recipe returns what it captured ([capture gaps](evidence-files.md#what-saves-what)).

## `network-conditions`

Applies conditions in one session, loads `NETCOND_URL`, waits for load + network quiet, and writes every request (`ok` | `blocked` | `mocked` | `failed` | `failed-offline` | `pending`) to `network-conditions.json`:

- `NETCOND_MOCKS`: `[{match, status, headers?, body?}]` (`*` glob or substring; status `100–599`; invalid specs exit `2` before touching the page).
- `NETCOND_BLOCK_URLS`: `*` wildcard patterns.
- Conditions end when the recipe's CDP socket closes (`[NOTE] CONDITIONS_END_WITH_SESSION`).
