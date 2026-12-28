# Capture and cite browser evidence

Load when answering from saved browser captures: locate, narrow, read, and cite without dumping files into chat.

## Where evidence lives

Captures write under the session's own tmp folder (`open` returns `sessionTmpDir`: `<workspace>/.octocode/octocode-browser-tools/tmp/sessions/<sessionKey>/<run>/`; durable sessions: `.octocode/octocode-browser-tools/sessions/<id>/`). Replies return workspace-relative `files`, the JSON `evidence` manifest (not a directory), and `{tool, query}` continuations in `next.*`. Query `/artifacts` on `evidence` to inspect files beyond the inline preview (`{label, path}`). A `script` reply carries its module's `run(cdp)` JSON value as `result`, or `resultBytes` plus a `next.read` call when large. Network captures state the watched window and unanswered requests in `[METRIC] live-monitor … monitoredMs=<n> limitMs=<n> pending=<n>`; an answered 4xx/5xx is `failed`, never `pending`, and a worker script answered to a target the capture does not observe is counted apart as `answeredElsewhere=<n>`. A shared worker the page starts is attached: its requests are HAR entries on its own `_sessionId` and hold `networkIdle` open. Each shared worker whose requests are not all captured (started by another page, attach refused, requests it completed before attachment, or not checked by the bound) is named by `[FINDING] SHARED_WORKER_NOT_CAPTURED url=… reason=… [missed=…]` and `sharedWorkersNotCaptured` (in `network-summary.json`, the `dev-check` reply and the `network-events`, `network-measure-check` and `network-body-har-fetch-check` coverage); a worker running before the capture that no request in it relates to the page is listed once in `targetEvents.sharedWorkers` as such, not as a miss. `settled` is true only when every related source was observed throughout: a related target whose Network setup went unanswered, or a shared worker attached after it started running (a request it began then and never finished is invisible), is named by `[FINDING] UNOBSERVED_SOURCE` and `unobserved`, and `settled` is false. With `waitUntil`, the window's ceiling (`DEV_TIMEOUT_MS`) also bounds every wait for an answer after it, the `dev-check` screenshot included (`screenshotSkipped` says why it is missing). No call of a capture waits past its bound: once it is spent a read is not sent (`CAPTURE_NOT_SENT`) and cleanup is written without waiting (`CAPTURE_NOT_AWAITED`). A CDP connection that closes mid-capture is named once by `[FINDING] CAPTURE_CONNECTION_CLOSED phase=… reason=…` (what closed it) and `connectionClosed`; what was captured before is kept and `settled` is false.

## Locate without reading whole files

| Question | Command |
| --- | --- |
| Which file mentions `X` | `octocode-mcp localSearch` on `files` or the run folder with `rgCommand` `rg -l -F --hidden --no-ignore X <run-folder>` (shell fallback: `rg -F -l 'X' <run-folder>`). |
| Find capture files by glob | `octocode-mcp structureSearch` with `operation:"files"`, `include` globs, `includeHidden:true`, `includeIgnored:true`, `defaultExcludes:false`. |
| Failed HTTP requests in HAR | `query` `/log/entries` with `where:[{path:"/response/status",op:"gte",value:400}]`, or `helper` `{name:"har-pager", args:["<file>","--filter","failures"]}`. |
| Filter JSON/JSONL or read a slice | `query` rows (`pointer`, `where`, `select`, `cursor`, `limit`) or window (`pointer`, `offset`, `length` in the reply's `unit`). |
| Context lines around a match | `octocode-mcp localFetch` with the hit's line range (shell fallback: `rg -n -C3 'X' <file>`). |
| Control refs beyond inline preview | `helper` `{name:"snapshot-query", args:["--file","<page-snapshot.json>","--page","2"]}` or `localSearch` on `page-nodes.txt`. |

Search narrowest first (single artifact or run folder, then `sessionTmpDir`, before `tmp/`). A no-match covers only the searched paths and literal spelling.

## Semantic scouting (`clasify`)

Filter saved captures locally first. If meaning determines which to inspect and `clasify` is available, preview a sanitized file or `localSearch` source with one observable question, `preview:true` and `maxRequests`. Check the destination, scope and cost. Exclude cookies, credentials, private data and sensitive pixels. Keep raw HAR files local.

Only send evidence or continue billed pages within approval. Otherwise read locally. Ask separately about the expected UI transition and its failure state. Compare the same action and capture time before drawing a conclusion. Check `next.read` and `next.readUnsettled` when present and verify the original capture. Low scores cannot establish absence. Recheck live DOM state and authorization before acting.

## Cite

Follow required `next.*` continuations unchanged and state any unread scope. Cite each claim with its final URL or capture path (plus line range, request ID, or element `ref`). See [output.md](../output.md).
