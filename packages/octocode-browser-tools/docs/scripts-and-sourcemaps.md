# Scripts and source maps

Two `check` recipes inspect loaded JavaScript/Wasm (`script-sources`) and ECMA-426 VLQ source maps (`source-map`). Both write artifacts to the run folder and emit bounded stdout indexes.

## List before fetching source

Capture script metadata without downloading every bundle by installing a `Debugger.scriptParsed` listener (initial Debugger replay is captured automatically):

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

Filter `events-scripts.jsonl` with `query` (`format: "jsonl"`, `where: [{path: "/params/url", op: "contains", value: "<fragment>"}]`), then fetch a single script with `cdp` `Debugger.getScriptSource` (`save: "chosen-script.json"`).

## From a browser error to local code

1. Take the failing script ID/URL and generated stack position from `dev-check` (which already resolves inline source maps when available) or `console-log`.
2. Run `check` with `recipe: "source-map"` and `options: {SOURCEMAP_SCRIPT: "<id-or-url>", SOURCEMAP_POSITIONS: "12:4", SOURCEMAP_SAVE_SOURCES: true}` using 1-based line and 0-based column coordinates:

| Coordinate source | `SOURCEMAP_POSITIONS` line | `SOURCEMAP_POSITIONS` column |
| --- | --- | --- |
| Raw CDP `lineNumber`, `columnNumber` (both 0-based) | `+ 1` | Unchanged |
| `dev-check` formatted `line:col` (both 1-based) | Unchanged | `- 1` |
| `source-map` output `original.line`, `original.column` | 1-based | 0-based |

3. Join `original.sourceIndex` in `source-map-index.json` to `/sources` (`{index, source, sourceUrl, hasContent, savedAs}`).
4. Verify local file identity and callers in your checkout before editing (source maps can come from an older build):

```sh
npx -y @octocodeai/octocode-mcp structureSearch '{"queries":[{"operation":"files","path":"<workspace>","include":["*observed-file.ts"]}]}'
npx -y @octocodeai/octocode-mcp localSearch '{"queries":[{"path":"<observed-candidate-file>","matchString":["<mapped-symbol-or-source-span>"]}]}'
npx -y @octocodeai/octocode-mcp localFetch '{"queries":[{"path":"<observed-candidate-file>","matchString":["<observed-declaration>"],"block":true}]}'
npx -y @octocodeai/octocode-mcp lspSearch '{"queries":[{"operation":"callers","path":"<verified-local-file>","symbolName":"<verified-symbol>","line":12}]}'
```

## `script-sources`

Enables `Debugger` before optional navigation/reload and writes `scripts.json` + `scripts/<n>-<hash>.js` (or `.wasm` for WebAssembly):

| Option | Effect |
| --- | --- |
| `SCRIPTS_URL` / `SCRIPTS_RELOAD` | Navigate or cache-bypassing reload after attaching; omit both to dump already parsed scripts. |
| `SCRIPTS_MATCH` | Substring filter on script URL. |
| `SCRIPTS_INLINE` | Include inline and `eval` scripts. |

Unreadable scripts emit a `[FINDING]` rather than an empty file. Filter `scripts.json` with `query`, then search `scripts/` with `localSearch` ([search commands](evidence-files.md#capture-once-then-search)).

## `source-map`

| Option | Effect |
| --- | --- |
| `SOURCEMAP_SCRIPT` | Required `scriptId`, exact URL, or unique URL substring (ambiguous matches write `source-map-candidates.json` and exit `1`). |
| `SOURCEMAP_POSITIONS` | Comma-separated `line:col` (1-based line, 0-based column). |
| `SOURCEMAP_LIST_SOURCES` | Emit `[SOURCE]` summary lines. |
| `SOURCEMAP_SAVE_SOURCES` | Write embedded `sourcesContent` safely under `sources/<sourceIndex>/` (path-traversal segments stripped). |

Supports regular and nested indexed maps (`sections` with `map` or same-origin `url`). Inline `data:` maps decode locally; `http(s)` maps load through Chrome's `Network.loadNetworkResource` + `IO.read` under the script's exact origin (foreign-origin maps fail with `SOURCEMAP_REFUSED`; the host sandbox makes no direct external HTTP requests).

| Finding | Meaning | Exit |
| --- | --- | --- |
| `SOURCEMAP_MISSING` / `SOURCEMAP_POSITION_UNMAPPED` | No `sourceMappingURL`, or no mapping at/before column | `0` |
| `SOURCEMAP_MALFORMED` / `SOURCEMAP_UNAVAILABLE` | Invalid/cyclic map or failed Chrome fetch | `1` |
| `SOURCEMAP_REFUSED` | Foreign-origin or unsupported-scheme map | `1` |
| `SOURCEMAP_SCRIPT_NOT_FOUND` / `_AMBIGUOUS` / `SOURCEMAP_POSITION_INVALID` | Unmatched/ambiguous script or invalid `line:col` | `1` |
