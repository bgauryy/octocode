Load to pick the tool for where the evidence is. The next parts of this guide, in order: [shape and scout](tool-flow-shape.md), [carry across sources](tool-flow-carry.md), [analysis, history and recovery](tool-flow-recover.md).

Live schemas own fields; [evidence](evidence.md) owns proof.

## Route: where the evidence is

The routes the server instructions serve, generated from core (`node skills/common/tool-flow.mjs`); a route is served only while every tool it names is listed. CLI: `octocode-mcp schema --view full`, field `instructions`.

| Route (server instructions) | Served when listed |
|---|---|
| local first: layout, names → structureSearch tree/symbols. Siblings → parent, maxDepth 1 | `structureSearch` |
| localSearch → localFetch read(path, ranges) | `localSearch`, `localFetch` |
| defs, callers, uses → lspSearch at hit line. "every caller" needs it; a saved graph can be stale | `lspSearch` |
| overview → structureSearch tree, README | `structureSearch`, `localFetch` |
| recent → ghSearchHistory; uncommitted → git diff | `ghSearchHistory` |
| Unknown repo → ghSearchRepo | `ghSearchRepo` |
| Indexed text → ghSearchCode | `ghSearchCode` |
| ghSearchCode → ghGetFileContent(path, ref=commitSha, ranges) | `ghSearchCode`, `ghGetFileContent` |
| Tags, siblings (parent), recursive tree → ghStructure | `ghStructure` |
| why, when, who → ghSearchHistory (path for one file) → ghGetHistoryItem. Jobs use operation:"workflowRun", runId. | `ghSearchHistory`, `ghGetHistoryItem` |
| first release → ghSearchHistory commit → ghStructure refs → ghGetHistoryItem compare (aheadBy>0, behindBy=0: head has base) | `ghSearchHistory`, `ghStructure`, `ghGetHistoryItem` |
| artifactSearch resolve → ghGetFileContent manifest + entry at commitSha. Check name/version | `artifactSearch`, `ghGetFileContent` |
| securityCheck before using or recommending a package, GitHub Action, commit or repo | `securityCheck` |
| dependents, cycles, impact, issues → graphBuild → graphQuery | `graphBuild`, `graphQuery` |
| files only, many reads in another repo → ghStructure materialize:true → localSearch | `ghStructure`, `localSearch`, `localFetch` |
| Git checkout or a whole repo → ghCloneRepo → localSearch | `ghCloneRepo`, `localSearch` |
| keep hits by meaning, files/images (if source listed) → clasify source:{tool, query} → next.read | `clasify` |
| URLs → clasify source:{url} → next.read | `clasify`, `localFetch` |

Prefer the local checkout for code and GitHub for discussion. Trace `entry → transformations → state → output → consumers`; change tools when the next claim needs different evidence. Batch independent queries, wait for dependent results, and reuse observed paths, lines and refs.
