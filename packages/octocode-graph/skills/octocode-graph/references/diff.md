Load when asked what a change, branch or refactor did to the structure, or to review a diff by its effect on dependencies.

# Diff snapshots

| Question | Tool | Covers |
|---|---|---|
| What did my last edits change structurally? | `octocode-graph refresh <dir>` (rebuilds the changed semantic snapshot), then `octocode-graph diff <dir>` (`previous.json` → `data.json`) | The stitched graph: every package, metrics, LSP-confirmed calls. `refresh` keeps the replaced graph as `previous.json` |
| How do two builds compare (merge base against a PR head, before and after a refactor)? | `octocode-graph diff <before-dir> <after-dir> [--json]` | Saved exports from the same project, including separate checkout directories; files match by root-relative identity |
| What drifted in one scope since a retained snapshot? | native `graphQuery` `drift` with `baseline` ([native commands](operations.md#native-drift-and-impact)) | One absolute source scope; both snapshots must be retained. File-content digest changes, relations, cycles and static/dynamic transitions |
| What may a working-tree change affect? | native `graphQuery` `impact` with `since: "main"` ([native commands](operations.md#native-drift-and-impact)) | Changed nodes from Git, their dependents, the tests to run and the affected entry points |

## Saved-graph diff

`<dir>` is a run under `.octocode/octocode-graph/`. The text output leads with the review findings, high first:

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

The comparison retains the existing metrics and adds the evidence needed to inspect a change:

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

CLI text and JSON, and MCP `diff_graph`, page under a default estimated 4096-token budget (serialized JSON characters divided by four). Set CLI `--tokens N` or MCP `tokens`; use the emitted cursor through CLI `--cursor` or MCP `cursor`. Each `next` names tool `diff_graph` and its complete `arguments`: resolved saved-file `before` and `after` paths, `tokens`, `cursor` and `format: "json"`. Text also prints page progress and that executable JSON continuation. Follow it unchanged until no `next` remains.

Concatenate each nested collection across pages; stable metadata repeats. Arrays inside one evidence row remain whole, including before/after witnesses. An indivisible value exceeding the estimate is marked `pagination.oversized`. Snapshot or budget changes reject the cursor. The JavaScript `diffGraphs` and `diffFrom` APIs return the complete comparison directly.
