Load to pick the tool for where the evidence is. The next parts of this guide, in order: [shape and scout](tool-flow-shape.md), [carry across sources](tool-flow-carry.md), [analysis, history and recovery](tool-flow-recover.md).

Live schemas own fields; [evidence](evidence.md) owns proof.

## Route: where the evidence is

The routes the server instructions serve, generated from core (`node skills/common/tool-flow.mjs`); a route is served only while every tool it names is listed. CLI: `octocode-mcp schema --view full`, field `instructions`.

| Route (server instructions) | Served when listed |
|---|---|
| local first: layout, names → structureSearch tree/symbols. Siblings → parent, maxDepth 1 | `structureSearch` |
| local text → localSearch → localFetch(path, ranges) | `localSearch`, `localFetch` |
| definitions, callers, uses → lspSearch at hit line. "every caller" needs it; a saved graph can be stale | `lspSearch` |
| overview → structureSearch tree → localFetch README | `structureSearch`, `localFetch` |
| recent changes → ghSearchHistory; uncommitted → git diff | `ghSearchHistory` |
| Unknown repo → ghSearchRepo | `ghSearchRepo` |
| GitHub code text → ghSearchCode | `ghSearchCode` |
| ghSearchCode hit → ghGetFileContent(path, ref=commitSha, ranges) | `ghSearchCode`, `ghGetFileContent` |
| GitHub tags, file layout → ghStructure | `ghStructure` |
| why, when, who → ghSearchHistory pullRequest, or commit (path for one file) → ghGetHistoryItem. CI jobs: operation:"workflowRun", runId | `ghSearchHistory`, `ghGetHistoryItem` |
| first release → ghSearchHistory commit → ghStructure refs → ghGetHistoryItem compare (behindBy=0: head has base, including equal SHAs) | `ghSearchHistory`, `ghStructure`, `ghGetHistoryItem` |
| package source → artifactSearch resolve → ghGetFileContent manifest + entry at commitSha; check name/version | `artifactSearch`, `ghGetFileContent` |
| securityCheck before using or recommending a package, GitHub Action, commit or repo | `securityCheck` |
| dependents, cycles, impact, issues → graphBuild → graphQuery | `graphBuild`, `graphQuery` |
| files only, many reads in another repo → ghStructure materialize:true → localSearch | `ghStructure`, `localSearch`, `localFetch` |
| Git checkout or a whole repo → ghCloneRepo → localSearch | `ghCloneRepo`, `localSearch` |

Prefer the local checkout for code and GitHub for discussion. Trace `entry → transformations → state → output → consumers`. Batch independent queries, wait for dependent results, and reuse observed paths, lines and refs.

## Follow one use with localSearch, lspSearch and localFetch

Start at the strongest clue. Open a known file directly. For an unknown location, search a rare literal or use `structureSearch` symbols for a name. Keep the source revision and the caller you came from so you can return to another branch.

For example, in the Octocode checkout, can an old graph search cursor survive a change to the search index (the sidecar)?

```sh
octocode-mcp localSearch '{"queries":[{"rgCommand":"rg -w replayQuery packages/octocode-graph/src/runtime"}]}'
```

Pick the call, skipping the import. Substitute the actual paths and lines from your checkout. Resolve the use, then check who calls the resolved declaration. For a callback passed as a value, check references too.

```sh
octocode-mcp lspSearch '{"queries":[{"operation":"definition","path":"packages/octocode-graph/src/runtime/query-api.ts","symbolName":"replayQuery","line":365}]}'
octocode-mcp lspSearch '{"queries":[{"operation":"callers","path":"packages/octocode-graph/src/runtime/query-replay.ts","symbolName":"replayQuery","line":46}]}'
```

The definition already shows that the replay key includes a dependency callback. Keep the caller as a return point. Locate the callback and a test in parallel, then read only the missing evidence.

```sh
octocode-mcp localSearch '{"queries":[{"rgCommand":"rg -i replay -g *sidecar*.ts packages/octocode-graph/src/runtime"},{"rgCommand":"rg -i sidecar -g *replay*.test.* packages/octocode-graph/tests"}]}'
octocode-mcp localFetch '{"queries":[{"path":"packages/octocode-graph/src/runtime/search-sidecar.ts","ranges":[{"startLine":411,"endLine":433}]},{"path":"packages/octocode-graph/tests/query-replay.test.mjs","ranges":[{"startLine":19,"endLine":56}]}]}'
```

Follow `attachDiskQueryReplay` to verify registration. A changed sidecar digest prevents reuse of the old search result. Follow delivery to `resume` in `paging/index.ts` to see what rejects the cursor. The test changes the answer while preserving the timestamp. Would an edit that leaves the answer unchanged do the same? Check that branch before generalizing. Cite paths and lines, distinguish tests read from tests run, and name unchecked branches.
