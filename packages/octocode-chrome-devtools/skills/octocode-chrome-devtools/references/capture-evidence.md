# Capture and cite browser evidence

Load when a browser answer needs evidence from saved captures: locate, classify, read and cite.

## Where evidence lives

Captures save their full output under `<workspace>/.octocode/octocode-chrome-devtools/tmp/<run>/` (durable sessions: `.octocode/chromedevtools/<id>/`). The reply names artifact `files`, the JSON `evidence` manifest (not a folder), and the `next.*` calls that page more. Paths are workspace-relative. Query the manifest's `/artifacts` array to locate files beyond the preview; each row carries `label` and `path`. Typical files: `page-snapshot.json`, `page-nodes.txt`, `browser-result.json` (plan steps), `dom-step-N.json`, `live-network.har`, `network-bodies.json`, `console` and `stdout.txt` logs, screenshot manifests and tiles.

## Locate without reading

| Question | Command |
|---|---|
| Which file mentions X | Octocode `localSearch` on artifact paths or their run folder: `matchString:["X"]`, `view:"files"`, `includeHidden:true`, `includeIgnored:true`, `defaultExcludes:false`; the folder is hidden and git-ignored. Shell: `rg -F -l 'X' <returned-run-folder>` |
| A file name or extension, no path | Octocode `structureSearch` with `operation:"files"`, `include` globs, `includeHidden:true`, `includeIgnored:true`, `defaultExcludes:false` |
| Failed requests in a HAR | `query` `/log/entries` with `where:[{path:"/response/status",op:"gte",value:400}]`, `helper` `{name: "har-pager", args: ["<file>","--filter","failures"]}` (full preset or `/cli`), or `jq` |
| One field or window of a saved capture | `query` rows (`pointer`, `where`; an object or scalar is one row by default; e.g. extraction root rows by `/text`) or window (`pointer` with `offset`/`length` in the reply's stated units) |
| Text around a hit | `localFetch` with the hit's line range, or `rg -n -C3 'X' file` |
| Control refs on the page | the inline `snapshot` text; else `helper` `snapshot-query` / `localSearch` over `page-nodes.txt` |

Search narrow first (one run folder, then the tmp tree). The manifest is an inventory, not the captured page content. A search that found nothing proves only the folders and spellings it covered. If connected local tools are absent, the same inputs work with `npx -y octocode-mcp localSearch '<json>'` and `localFetch '<json>'`; inspect `schema localSearch --view query` for unfamiliar fields. The `evidence-files` guide provides complete capture and search examples.

## Classify before reading (when `clasify` is enabled)

When many files, long logs, scripts, HAR bodies or screenshots could hold the answer, call Octocode `clasify` instead of reading them: pass the saved paths (or a `localSearch` result set) with independent questions about stated or visible facts ("does this response set a session cookie?", "which console lines are errors from our code?"). It returns which items matter; read only those (`next.read`) and cite after reading. If `clasify` is not enabled (no classification key configured), use `localSearch` with a precise `matchString` and read ranges.

Classification gives candidates, never proof. Verify accessibility, causes, exact relations and counts structurally (refs, statuses, byte counts). Before acting on something found in a classified image or saved ref, confirm live actionability and permission.

## Read, verify and cite

Read the deciding span, follow continuations unchanged and resolve any unread scope that could change the answer. Cite each claim beside its source URL or capture path (and line, request id or node ref); name unread scope or limits. [Output and saved reports](../output.md) covers findings, steps and gaps.
