# Scripts and source maps

Two `check` recipes read what a page runs. Both save evidence to files in the run folder; stdout carries an index only.

## List before fetching source

For script metadata without downloading every bundle, run a `listen` step on the selected page. Its domain is enabled after the consecutive listener group is installed, so initial Debugger replay is captured. The listener file is `events-scripts.jsonl`; each row has `at`, `params` and `sessionId`.

```json chrome=run
{
  "connection": { "port": 9222, "target": "<observed-target-id>" },
  "plan": {
    "steps": [
      { "op": "listen", "id": "scripts", "event": "Debugger.scriptParsed" }
    ]
  }
}
```

Filter that file with `query`: `format:"jsonl"`, `where:[{path:"/params/url",op:"contains",value:"<observed-script-fragment>"}]`, and optionally `select:["/params/scriptId","/params/url","/params/sourceMapURL"]`. A listener records metadata only. Keep the browser and target unchanged: a `scriptId` belongs to its debugger target and can become stale after navigation. For the chosen ID, a `run` step `{"op":"cdp","method":"Debugger.getScriptSource","params":{"scriptId":"<observed-id>"},"save":"chosen-script.json"}` saves the complete raw result. Read `/scriptSource` or search that saved file. `script-sources` below is the complete-source capture for all matching observed scripts; it has no metadata-only option.

## From a browser error to local code

1. Keep the failing page URL, target/session, script URL or ID, message and frame location from `dev-check`, `console-log` or a Runtime event. Search existing captures first. When a stack location is available, inspect that script's source-map metadata before fetching unrelated bundles.
2. Call `check` with `recipe:"source-map"`, `options:{SOURCEMAP_SCRIPT:"<observed-script-id-or-exact-url>",SOURCEMAP_POSITIONS:"12:4",SOURCEMAP_SAVE_SOURCES:true}` on the same target. Replace `12:4` with the converted generated position:

| Location source                                  | Recipe line     | Recipe column   |
| ------------------------------------------------ | --------------- | --------------- |
| Raw CDP `lineNumber`, `columnNumber`             | Add 1           | Unchanged       |
| `dev-check` formatted stack line and column      | Unchanged       | Subtract 1      |
| Recipe result `original.line`, `original.column` | Already 1-based | Already 0-based |

3. Read `source-map-index.json` with `query` (the object is one row), or filter its `/sources` rows. Match a position's `original.sourceIndex` to the source row's `index`; keep `source`, `sourceUrl`, mapped line/column and `savedAs`. A rooted source name or resolved source URL is not proof of a local filesystem path. Duplicate declared names remain separate by index; embedded files use separate source-index directories.
4. Locate the candidate in the workspace with Octocode `structureSearch` by its observed basename. Use `localSearch` for the mapped symbol or a distinctive embedded-source span, then `localFetch` to compare the declaration and surrounding logic. Inspect `lspSearch` references/callers at that verified local symbol before editing. Source maps can describe a different build or revision; when bytes or behavior disagree, report that mismatch and resolve the build identity before attributing the error to this checkout.

```sh
npx -y octocode-mcp structureSearch '{"queries":[{"operation":"files","path":"<workspace>","include":["*observed-file.ts"]}]}'
npx -y octocode-mcp localSearch '{"queries":[{"path":"<observed-candidate-file>","matchString":["<mapped-symbol-or-source-span>"]}]}'
npx -y octocode-mcp localFetch '{"queries":[{"path":"<observed-candidate-file>","matchString":["<observed-declaration>"],"block":true}]}'
npx -y octocode-mcp lspSearch '{"queries":[{"operation":"callers","path":"<verified-local-file>","symbolName":"<verified-symbol>","line":12}]}'
```

Replace line 12 with the verified local line, not the generated stack line. Fix the local owning logic, run its focused regression, rebuild/reload that application, then replay the original browser action and inspect the new console/network outcome. Missing maps, missing `sourcesContent`, unmapped spans, and refused foreign-origin map URLs remain explicit gaps; they do not justify a guessed source file or line.

## `script-sources`

`check --recipe script-sources` enables the Debugger before its optional load and records scripts reported by that target/session. A fresh navigation or reload waits for that document's load; failure or timeout fails the capture. Without `SCRIPTS_URL` or `SCRIPTS_RELOAD` it reads the current page immediately after Chrome replays scripts that already exist. Inline and eval scripts are excluded unless `SCRIPTS_INLINE` is true. Scripts loaded after document load, by later interactions, in workers or in separate frame targets need their own capture. For asynchronous content, first act and verify a task-specific `after`, then capture the current page. This inventory is not a list of every script the site can ever execute.

| Option           | Effect                                                                |
| ---------------- | --------------------------------------------------------------------- |
| `SCRIPTS_URL`    | Navigate to this URL after listeners attach                           |
| `SCRIPTS_RELOAD` | Reload the current page (cache ignored) after listeners attach        |
| `SCRIPTS_MATCH`  | Keep scripts whose URL contains this text                             |
| `SCRIPTS_INLINE` | Also keep inline and eval scripts (no URL, or the document's own URL) |

Output in the run folder:

- `scripts.json`: one row per script: `n`, `scriptId`, `url`, `length` (Chrome's reported script length), `hash`, `sourceMapURL`, `isModule`, `hasSourceURL`, `startLine`, `endLine`, `executionContextId`, `frameId` when Chrome supplies it, `inline`, plus `scriptLanguage`, `file`, `bytes` and `sha256` of the saved content.
- `scripts/<n>-<hash>.js`: the complete UTF-8 JavaScript source from `Debugger.getScriptSource`. WebAssembly bytecode is decoded to a `.wasm` file instead. `bytes` and `sha256` describe the saved bytes in either case; an absent source and bytecode is a reported failure.

Stdout: `[METRIC] SCRIPTS`, up to `MAX_STDOUT_ITEMS` (default 10) lines `[SCRIPT] n url bytes sourceMap=yes|no`, the `[ARTIFACT]`/`[NEXT]` lines that query `scripts.json` for the rest, and a `[FINDING]` for a script whose source could not be read. Source text is never printed.

Filter `scripts.json` by `/url` or `/sourceMapURL` with `query`, then search the returned script directory with Octocode `localSearch`; use `view: "files"` to locate candidates before reading matching lines. A minified bundle can be one long line: search gives a window, not the entire bundle. Resolve its source map when available or read the saved file through byte-window continuations. Keep each inventory row's `bytes`, `sha256` and any `error`; an unreadable source is a coverage gap, not an empty script. [Exact search commands](evidence-files.md#capture-once-then-search)

## `source-map`

`check --recipe source-map` finds one script (`SOURCEMAP_SCRIPT`: scriptId, exact URL, or a unique URL substring), reads its `sourceMapURL`, and resolves the map.

Several frames or script instances can share even an exact URL. An ambiguous lookup saves every matching script row in `source-map-candidates.json`, with the standard `query` continuation. Choose the observed `scriptId` from that inventory and repeat the lookup; it never chooses a frame or map by match order.

| Option                   | Effect                                                            |
| ------------------------ | ----------------------------------------------------------------- |
| `SOURCEMAP_SCRIPT`       | Required. Script url or scriptId                                  |
| `SOURCEMAP_POSITIONS`    | `line:col,line:col` generated positions to map                    |
| `SOURCEMAP_LIST_SOURCES` | Print one `[SOURCE]` line per original source                     |
| `SOURCEMAP_SAVE_SOURCES` | Write each original source from `sourcesContent` under `sources/` |

Position convention: generated line is 1-based and column is 0-based (Chrome's column). The original `line` is 1-based and `column` 0-based. A position maps to the nearest mapping at or before its column on the same line.

Regular maps and indexed maps (`sections:[{offset:{line,column},map:{...}|url:"..."}]`) are supported, including nested sections. Section offsets are zero-based; the column offset applies only to the child map's first generated line. Sources and names flatten in section order with distinct indexes, and each child keeps its own `sourceRoot`, resolved base URL and embedded content. Empty sections and unmapped gaps do not inherit a preceding source. Offsets must be ordered nonnegative safe integers; represented overlaps, cyclic section URLs, dual `url`+`map` sections and unsafe sums fail. External `section.url` entries load through `Network.loadNetworkResource` under the same origin boundary as the script. The resolver returns one match at a generated position, not every possible mapping at a duplicate coordinate.

Map access:

- `data:` URIs (base64 or percent-encoded) decode locally.
- `http(s)` maps load through the connected Chrome (`Network.loadNetworkResource` plus `IO.read`, with its cookies, cache and proxy), only when the map shares the script's origin. A different origin is refused (`SOURCEMAP_REFUSED`). A failed load reports the resource's `netError` or HTTP status; a Chrome without `Network.loadNetworkResource` fails naming that method, with no HTTP fallback.
- The script sandbox has no network exemption: fetch, WebSocket, TCP, dns and dgram stay loopback-only, so recipe and custom code reach the network only through the browser.

Output: `<script name>.map.json` (the map as served, `sourcesContent` kept), `source-map-index.json` (source rows with `index`, rooted `source`, resolved `sourceUrl`, `hasContent`, `savedAs`, and positions whose `original.sourceIndex` joins to that index; `frameId` when known), `[POSITION] 2:3 -> src/b.ts:6:2 name`, and `[SOURCE]` lines when listed. External-map URLs resolve against the map URL; inline-map sources resolve against the script URL. An explicitly unmapped segment remains unmapped instead of borrowing a prior segment's source.

Saved sources: each `sources` entry is reduced to a relative path (scheme, drive letters, empty, `.` and `..` segments dropped; unusual characters become `_`) and confined to `sources/<sourceIndex>/`. At index 0 a source like `../../etc/passwd` lands at `sources/0/etc/passwd`. Separate index directories prevent duplicate or sanitized names from overwriting one another. Missing embedded content has no saved source file.

Findings and exit codes:

| Finding                                         | Meaning                                                                              | Exit |
| ----------------------------------------------- | ------------------------------------------------------------------------------------ | ---- |
| `SOURCEMAP_MISSING`                             | Script has no `sourceMappingURL`                                                     | 0    |
| `SOURCEMAP_POSITION_UNMAPPED`                   | No mapping on that generated line at or before the column                            | 0    |
| `SOURCEMAP_MALFORMED` / `SOURCEMAP_UNAVAILABLE` | Map is invalid, has cyclic or malformed sections, or could not be fetched            | 1    |
| `SOURCEMAP_REFUSED`                             | Foreign-origin or unsupported-scheme map                                             | 1    |
| `SOURCEMAP_SCRIPT_NOT_FOUND` / `_AMBIGUOUS`     | No script, or several script instances match; ambiguous candidates are saved in full | 1    |
| `SOURCEMAP_POSITION_INVALID`                    | A position is not `line:col` with line >= 1                                          | 1    |
