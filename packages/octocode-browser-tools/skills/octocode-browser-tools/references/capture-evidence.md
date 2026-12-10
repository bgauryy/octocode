# Capture and cite browser evidence

Load when answering from saved browser captures: locate, narrow, read, and cite without dumping files into chat.

## Where evidence lives

Captures write under the session's own tmp folder (`open` returns `sessionTmpDir`: `<workspace>/.octocode/octocode-browser-tools/tmp/sessions/<sessionKey>/<run>/`; durable sessions: `.octocode/octocode-browser-tools/sessions/<id>/`). Replies return workspace-relative `files`, the JSON `evidence` manifest (not a directory), and `{tool, query}` continuations in `next.*`. Query `/artifacts` on `evidence` to inspect files beyond the inline preview (`{label, path}`).

## Locate without reading whole files

| Question | Command |
| --- | --- |
| Which file mentions `X` | `octocode-mcp localSearch` on `files` or the run folder with `matchString:["X"]`, `view:"files"`, `includeHidden:true`, `includeIgnored:true`, `defaultExcludes:false` (shell fallback: `rg -F -l 'X' <run-folder>`). |
| Find capture files by glob | `octocode-mcp structureSearch` with `operation:"files"`, `include` globs, `includeHidden:true`, `includeIgnored:true`, `defaultExcludes:false`. |
| Failed HTTP requests in HAR | `query` `/log/entries` with `where:[{path:"/response/status",op:"gte",value:400}]`, or `helper` `{name:"har-pager", args:["<file>","--filter","failures"]}`. |
| Filter JSON/JSONL or read a slice | `query` rows (`pointer`, `where`, `select`, `cursor`, `limit`) or window (`pointer`, `offset`, `length` in the reply's `unit`). |
| Context lines around a match | `octocode-mcp localFetch` with the hit's line range (shell fallback: `rg -n -C3 'X' <file>`). |
| Control refs beyond inline preview | `helper` `{name:"snapshot-query", args:["--file","<page-snapshot.json>","--page","2"]}` or `localSearch` on `page-nodes.txt`. |

Search narrowest first (single artifact or run folder, then `sessionTmpDir`, before `tmp/`). A no-match covers only the searched paths and literal spelling.

## Semantic scouting (`clasify`)

When many saved passages, scripts, HAR bodies, or screenshots remain after exact filtering and `clasify` is configured, pass the saved paths or a `localSearch` source to `octocode-mcp clasify` with independent factual predicates, then read deciding spans through `next.read` before citing. Confirm live DOM state and user authorization before acting on classified candidates.

## Cite

Follow required `next.*` continuations unchanged and state any unread scope. Cite each claim with its final URL or capture path (plus line range, request ID, or element `ref`). See [output.md](../output.md).
