Load when asked what a change, branch or refactor did to the structure, or to review a diff by its effect on dependencies.

# Diff snapshots

| Question | Tool | Covers |
|---|---|---|
| What did my last edits change structurally? | `octocode-graph refresh <dir>` (rebuilds the changed semantic snapshot), then `octocode-graph diff <dir>` (`previous.json` → `data.json`) | The stitched graph: every package, metrics, LSP-confirmed calls. `refresh` keeps the replaced graph as `previous.json` |
| How do two builds compare (merge base against a PR head, before and after a refactor)? | `octocode-graph diff <before-dir> <after-dir> [--json]` | Saved exports from the same project, including separate checkout directories; files match by root-relative identity |
| What drifted in one scope since a retained snapshot? | native `graphQuery` `drift` with `baseline` ([native commands](operations.md#native-drift-and-impact)) | One absolute source scope; both snapshots must be retained. File-content digest changes, relations, cycles and static/dynamic transitions |
| What may a working-tree change affect? | native `graphQuery` `impact` with `since: "main"` ([native commands](operations.md#native-drift-and-impact)) | Changed nodes from Git, their dependents, the tests to run and the affected entry points |

## Saved-graph diff

Start with `diff BEFORE AFTER --quick --json` or `diff_graph` with `view: "quick"`. Check the `partial` flag in `scope` and the separate `structure` and `source` states. Counts include additions, removals and changes. Null means unknown. The `declarationPopulation` field in `coverage` distinguishes complete declarations from call-graph membership in full results. The first recorded call can add a graph symbol that already existed. Quick IDs hash file bytes. `details.arguments` pins both inputs with `pair` (CLI `--pair HASH`). Use that request for the full structural evidence. Only `next` continues a page. Native drift needs matching scopes in the same workspace. Unknown digest coverage, absent pins and unchanged snapshot IDs cannot establish current disk contents.

When directory selections differ, the saved diff compares files, declarations and internal relations only within the directories listed under `commonScopes` in the diff’s `coverage` object. This avoids counting a newly selected subtree as new code. Disjoint selections are refused. Global rankings, cycles, package comparisons and document links are unavailable across different selections. Declaration comparisons require full declaration arrays on both sides because the set of symbols participating in calls can change as coverage grows. Keep exclusions and analysis settings consistent. Partial coverage can still hide edges. The text output leads with the highest-severity review findings.

| Finding | Severity | Meaning |
|---|---|---|
| New dependency cycle, or a cycle that grew or reshaped | high | Files that must now change together; the added members are listed |
| New package dependency against stability | high | A more stable package (lower instability) now depends on a less stable one |
| New package dependency | medium | Chunk A now imports or calls chunk B |
| Declaration, call or dependency evidence changed | medium | Inspect the recorded signature, binding or import semantics and its before/after witnesses |
| More dependents | medium | A touched file now has more transitive dependents: its blast radius grew |
| Entered a ranking's top 20 | low | A file became a new PageRank or betweenness hotspot |
| Cycle shrank or resolved | low | Coupling went down |

Then come the dependencies added and removed (weight before → after, and whether they cross chunks), renames and files. A unique path stem with a new extension, or a unique file name moved between directories, can match a rename. Both sides must match uniquely. These are disclosed heuristics, not proof of content identity.

| Result | Evidence |
|---|---|
| `declarations` | Added and removed declarations or saved symbols; changed name, kind, exported state, parameters or return signature, with complete `before`, `after` and changed `fields` |
| `calls` | Added and removed counts, plus `addedEdges`, `removedEdges` and `changedEdges` with complete call witnesses |
| `imports` | Added, removed and changed production imports, including recorded import kind, load mode, count, confidence and resolution evidence |
| `edges` | Added, removed and reweighted dependencies, plus `changed` before/after evidence even when total weight stays equal |
| `snapshots` | Each side's saved-graph `contentSha256`, source `root`, and native or stitched snapshot metadata when recorded |
| `coverage` | Each side's available arrays, saved coverage and uncovered files; `unavailableComparisons` names skipped evidence families, and `uncertainFields` names omitted values whose absence cannot be established |

The SHA-256 identifies the saved graph representation; it is neither a Git revision nor a digest of every source body. Missing declaration, call or import arrays do not mean an empty graph. Changed declaration rows also carry `uncertainFields` when omitted values may reflect an older exporter. Partial analysis, missing signature fields and unstable repeated-name symbol ordinals limit what absence or correspondence can establish. Calls and dependencies compare production relations; moving a line alone is not a semantic change. Changed relations retain the complete witnesses from both sides.

For source inspection steps and reproducible merge-base/head builds, follow the [PR review workflow](diff-review.md).

## Delivery pages

For a smaller page: <!-- graph-example: cli -->`octocode-graph diff <before> <after> --json --tokens 768`.

CLI and MCP default to 4,096 estimated tokens, measured as serialized JSON characters divided by four. Use `--tokens` or the MCP `tokens` field. Replay the `arguments` inside `next` unchanged with `diff_graph` until `next` is absent. In the CLI, pass both resolved paths, `--pair`, `--tokens` and `--cursor` from those arguments. Keep page one. It contains the full set of scalar counters and snapshot metadata. When this fixed context takes over half the budget, later structural pages set the `continuation` flag inside `pagination` and repeat only selected context, including content hashes, partial coverage flags, scope warnings and nonzero summary counters. Use page one to distinguish zero from unknown.

Merge nested objects recursively and append each collection in order. Skip the top-level `next` and `pagination` fields when reconstructing the result. Arrays within one row stay intact, including all witnesses. A page that must exceed the estimate to carry its header or a whole item sets `pagination.oversized`. Changes to snapshots or budget invalidate a cursor. The JavaScript `diffGraphs` and `diffFrom` APIs return the complete comparison directly.
