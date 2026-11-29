Load to pick the tool for where the evidence is. The next parts of this guide, in order: [shape and scout](tool-flow-shape.md), [carry across sources](tool-flow-carry.md), [analysis, history and recovery](tool-flow-recover.md).

Live schemas own fields; [evidence](evidence.md) owns proof.

## Route: where the evidence is

The routes the server instructions serve, generated from core (`node skills/common/tool-flow.mjs`); a route is served only while every tool it names is listed. CLI: `octocode-mcp schema --view full`, field `instructions`.

| Route (server instructions §1) | Served when listed |
|---|---|
| layout, names → structureSearch → localSearch text, counts → localFetch read | `structureSearch`, `localSearch`, `localFetch` |
| code shape: declarations, calls, nesting → astSearch | `astSearch` |
| definitions, callers, uses → lspSearch at a hit's line; "every caller" needs it | `lspSearch` |
| a bare name: astSearch symbols with symbolFilter, or lspSearch workspaceSymbol | `astSearch`, `lspSearch` |
| e.g. localSearch → hit path, line → lspSearch callers → localFetch matchString, block:true | `localSearch`, `lspSearch`, `localFetch` |
| GitHub: ghSearchRepo find · ghStructure tree, refs · ghSearchCode text · ghGetFileContent read | `ghSearchRepo`, `ghStructure`, `ghSearchCode`, `ghGetFileContent` |
| why, when, who → ghSearchHistory (path for one file) → ghGetHistoryItem | `ghSearchHistory`, `ghGetHistoryItem` |
| first release with a change → ghSearchHistory commit → ghStructure refs → ghGetHistoryItem compare | `ghSearchHistory`, `ghStructure`, `ghGetHistoryItem` |
| e.g. ghSearchCode → path, commitSha → ghGetFileContent ref:commitSha | `ghSearchCode`, `ghGetFileContent`, `ghSearchHistory` |
| package: artifactSearch → ghStructure at its release ref → ghGetFileContent | `artifactSearch`, `ghStructure`, `ghGetFileContent` |
| securityCheck before using or recommending a package, GitHub Action, commit or repo | `securityCheck` |
| project-wide structure → graphBuild (writes .octocode/graph) → graphQuery dependents, cycles, impact, issues | `graphBuild`, `graphQuery` |
| many reads in another repo → ghStructure materialize:true → local tools | `ghStructure`, `localSearch` |
| a whole repo → ghCloneRepo → local tools | `ghCloneRepo` |
| keep hits by meaning, or judge unread files, logs, images, URLs → clasify source:{tool, query} → next.read | `clasify` |

Prefer the local checkout for code and GitHub for discussion. Trace `entry → transformations → state → output → consumers`; change tools when the next claim needs different evidence. Batch independent queries, wait for dependent results, and reuse observed paths, lines and refs.
