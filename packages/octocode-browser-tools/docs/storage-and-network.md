# Storage and network capture recipes

Cookie transfer through `cookies` reads the destination jar back after writing. A cookie counts as injected only when its identity, value and requested attributes match. Missing cookies and changed attributes fail verification; mismatch findings name fields without printing values. Unspecified attributes retain browser defaults. This verifies the stored cookie state, not application login success: navigate to the authorized application and verify that separately.

Three `check` recipes capture what a page stores and what it sends over the wire. Each writes evidence files under the run folder and prints `[ARTIFACT]` lines. Inline output is bounded; URLs and raw payload artifacts can contain sensitive data.

| Recipe               | Question it answers                                                           | Options                                                                                                                                                                   |
| -------------------- | ----------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `storage-dump`       | What does this origin keep in the browser?                                    | `STORAGE_DUMP_URL`, `STORAGE_DUMP_INCLUDE_VALUES`, `STORAGE_DUMP_IDB_RECORDS`                                                                                             |
| `network-events`     | Which WebSocket frames, SSE messages and HTTP exchanges happen in a window?   | `NETEVENTS_URL`, `NETEVENTS_MS` (required), `NETEVENTS_MATCH`, `NETEVENTS_KINDS`                                                                                          |
| `network-conditions` | How does the page behave offline, throttled, blocked or against a mocked API? | `NETCOND_URL` (required), `NETCOND_OFFLINE`, `NETCOND_LATENCY_MS`, `NETCOND_DOWN_KBPS`, `NETCOND_UP_KBPS`, `NETCOND_BLOCK_URLS`, `NETCOND_EXTRA_HEADERS`, `NETCOND_MOCKS` |

Booleans are `true`/`false` (the engine passes `1`/`0`); arrays and objects are JSON values.

## storage-dump

Dumps storage visible to the selected root page (after loading `STORAGE_DUMP_URL` when given): localStorage and sessionStorage, IndexedDB, CacheStorage, scoped service worker registrations and cookies applicable to the current page URL. It prefers the root frame's storage key for IndexedDB/CacheStorage, with security-origin fallback; it does not inventory every browser partition, child frame or origin.

| Data                          | Inventory and detail                                                                                                | Scope / completeness                                                                                                                                                                 |
| ----------------------------- | ------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| localStorage / sessionStorage | Every exposed key, with redacted values by default                                                                  | Current page realm; sessionStorage is tab/session scoped.                                                                                                                            |
| IndexedDB                     | Every database/store/index, key paths and entry counts; optional first `STORAGE_DUMP_IDB_RECORDS` records per store | Records are a requested sample, omitted by default. Reported transport/serialization failures become area errors; arbitrary structured-clone types are not a lossless backup format. |
| CacheStorage                  | Every cache and all provider pages of request URL/method/status/header metadata                                     | No cached response-body download. A provider that stops before its declared total fails that area.                                                                                   |
| Service workers               | `navigator.serviceWorker.getRegistrations()` in the selected page; scope and installing/waiting/active versions     | Membership follows that client's storage key. CDP IDs/running state are optional enrichment and may be null; no fixed sleep establishes completeness.                                |
| Cookies                       | Name, domain/path, flags, expiry, size and partition key                                                            | `Network.getCookies` for the current page URL; not every origin/browser cookie.                                                                                                      |

`complete:true` means every requested inventory area succeeded in this observation, not that all values/records/bodies or browser-wide state were captured. Areas are sampled at different times. An origin change or failed registration inventory is an error, not an empty result. `storage-measure-check` has a different scope: its cookie inventory is browser-wide while its document storage is page-scoped.

- Values are redacted by default: each becomes `{"redacted":true,"type":"string","bytes":21}`. Keys, names and flags stay visible.
- IndexedDB records are saved only with `STORAGE_DUMP_IDB_RECORDS=N`: the first N per store in key order (their values redacted too). Counts are provider-reported; failed stores remain errors rather than complete counts.
- `STORAGE_DUMP_INCLUDE_VALUES=true` writes values (storage values, cookie values, IndexedDB record values, cache header values) to `storage-dump.json` only, mode `0600`. Stdout never carries them; it prints `[FINDING] SECRET_VALUES_SAVED {"file":...}`. Treat that file as a secret.
- An area Chrome refuses is listed in `errors[]` and as `[FINDING] STORAGE_DUMP_UNAVAILABLE`; the others still save and the exit code is 1.

Use `check` `storage-dump` for that complete scoped inventory. The reusable `indexeddb-dump` flow reads only the first database's first store and one record page (`hasMore` signals more); `cache-storage-dump` reads only the first cache and one entry page (`returnCount` is the total). They are plan fragments to extend, not full inventories. Filter `storage-dump.json` arrays with `query`; inspect the saved object's `errors` and `complete` before an absence claim.

## Request inventory, then detail

Use `live-har-monitor` for request/status/timing inventory, `network-body-har-fetch-check` for matching HTTP response bodies, and `network-events` for HTTP event order plus WebSocket/SSE messages. Attach before the navigation or interaction being diagnosed; a capture of the current page cannot reconstruct old network events. An empty body, unavailable body, filtered request and unobserved request are different outcomes.

These recipes, `network-measure-check`, and plan `observe.network` include the selected target and Chrome's protocol-related iframe, dedicated-worker, shared-worker and service-worker children recursively. They do not discover unrelated browser targets or infer ownership from a shared origin/URL. A shared/service worker that Chrome does not expose in that relationship needs explicit target selection. Automatic descendant capture requires a direct page, iframe or worker connection; browser-wide and generic scoped-session views disclose unavailable coverage.

```json chrome=query
{
  "file": "<returned-har-path>",
  "pointer": "/log/entries",
  "where": [
    {
      "path": "/request/url",
      "op": "contains",
      "value": "<observed-api-fragment>"
    }
  ],
  "select": ["/request/url", "/response/status", "/time"]
}
```

Run that input with MCP `query` or `/cli query --input <file> --json`. Copy the selected row's `sourcePointer` into a fresh `query` with `offset:0` to inspect its full request/response record, or search the captured body file with Octocode. Keep the request identity and session/frame boundary: redirects and separate sessions can reuse request IDs. Read response bodies from the body capture or an explicitly enabled Network session's `Network.getResponseBody` after completion; metadata alone does not establish content. CDP body reads can fail after eviction, which remains unavailable evidence. [Capture and search commands](evidence-files.md#capture-once-then-search)

```
[METRIC] STORAGE_DUMP origin=http://127.0.0.1:3000 localStorage=1 sessionStorage=1 idbDatabases=1 idbStores=1 idbEntries=5 idbRecordsSaved=0 caches=1 cacheEntries=1 serviceWorkers=0 cookies=1 valuesRedacted=true
[ARTIFACT] STORAGE_DUMP .../storage-dump.json
```

## network-events

Attaches listeners before enabling Network and the optional load, then observes for `NETEVENTS_MS`. It includes related targets under the scope above. Existing targets may already have emitted events; Chrome does not replay `webSocketCreated` for earlier sockets. Newly attached children pause while requested domains are enabled, then resume; this setup can affect timing. Domain refusals and failed resume acknowledgements remain coverage errors.

- `network-events.jsonl`: one event per line (`n`, `t` ms since start, `sessionId` null for root, `frameId` when known, `kind`, `type`, `requestId`, `url`, plus fields per type). Kinds: `websocket` (created, handshakeRequest, handshakeResponse, frame-sent, frame-received, frame-error, closed), `sse` (message), `http` (request, request-extra, response, response-extra, finished, failed; with initiator and timing). Join request events by session plus request ID; redirects can still reuse that pair.
- `payloads/<n>.txt` (WebSocket opcode 1 or SSE text) or `.bin` (other WebSocket opcodes, decoded) hold each payload whole; the event line names it in `payloadFile` and `payloadBytes`. Nothing is truncated. Binary control frames are not UTF-8 text.
- `NETEVENTS_MATCH` keeps events whose known URL contains the substring; `NETEVENTS_KINDS` is a JSON array of `websocket|sse|http`. `filteredOut` counts events dropped by the filter. ExtraInfo events with uncertain redirect association retain `url:null`, `urlAssociation:"unresolved-redirect-hop"` and, under a URL filter, `urlFilter:"unresolved"`; they are preserved as unresolved evidence rather than assigned to a guessed hop.
- Header values for `Authorization`, `Cookie`, `Set-Cookie` and `Proxy-Authorization` are saved and printed as `[redacted N chars]`; names stay. `request-extra` and `response-extra` rows add `cookies: [{direction, name, domain, path, blockedReasons}]`: the cookies a request carried or a response set, and why one was withheld, never a value. **Payload sidecars are raw evidence and may contain tokens**, like HAR bodies; handle them as secrets.
- Stdout shows counts per kind and the first 10 events, then a `[NEXT]` call for the remaining JSONL rows. Copy that continuation unchanged. To filter instead, start a fresh typed `query` with `format: "jsonl"` and `where: [{path:"/kind",op:"eq",value:"websocket"}]`; do not alter a continuation's filters. Search a matching row's `payloadFile` separately when the answer depends on message content.
- `network-events-coverage.json` discloses whether the observation completed, its duration, selected kinds/filter, observed and unresolved-URL counts, missing earlier sockets and `workersRequireProtocolRelationship:true`. Its `targetEvents` includes each related target's session, parent session, ID, type, URL, enabled/unavailable domains, initial pause/resume state and attachment errors. The same target coverage accompanies the HAR/body/measurement captures. Inspect it before claiming an inventory is complete. Event listeners are removed at completion or failure; only the configured observation window is captured.

HAR `_extraInfo` records whether cookie/header extras were associated to a known hop, with indexes/counts and their source. Unassociated extras remain in redacted `events.ndjson`; do not infer a header or cookie was absent from an unavailable association. HTTP cache revalidation may legitimately pair a cached logical status with an ExtraInfo wire status of 304. HAR timing fields are estimates from CDP events, not packet-level timing.

## network-conditions

Applies every condition in one session, then loads `NETCOND_URL`: `Network.emulateNetworkConditions` (offline, latency, kbps converted to bytes/s), `Network.setBlockedURLs`, `Network.setExtraHTTPHeaders`, and `Fetch` interception for mocks.

- `NETCOND_MOCKS`: `[{match, status, headers?, body?}]`. `match` is a URL glob when it contains `*`, otherwise a substring; the first matching mock answers, other requests continue untouched. `status` is 100-599 and `match` is non-empty. A bad option exits 2 with `[FINDING] NETCOND_INVALID` before the page is touched.
- `NETCOND_BLOCK_URLS`: URL patterns with `*` wildcards.
- Each request is reported as `{url, method, outcome, status, bytes, error?}` with outcome `ok`, `blocked`, `mocked`, `failed`, `failed-offline` or `pending`. The page result is `loadEventReached`, `navigationError`, `consoleErrors`, `pageExceptions`. Offline, the navigation itself fails and `loadEventReached` is false.
- The load waits for the load event, then for the network to go quiet; a page that never finishes loading ends with the run's own limit.
- **The conditions end when the session closes.** Output includes `[NOTE] CONDITIONS_END_WITH_SESSION`; later calls run unthrottled and unmocked. The CDP websocket the recipe uses is not page traffic and is never blocked or mocked.
- `network-conditions.json` has every row; stdout shows the first 10 and a `[NEXT]` evidence-query call for the rest.
