# Graph storage design

The portable [saved-result reference](../skills/octocode-graph/output.md) owns artifact names, locations, coverage and sharing instructions. This page explains the storage decisions for contributors changing readers or writers.

## Publication and ownership

`data.json` is the final queryable graph. Its `section` stores the absolute source root once; node and edge paths are root-relative. Query adapters derive source locations at the boundary instead of repeating absolute paths throughout the stored graph. The TypeScript model in [`src/runtime/types.ts`](../src/runtime/types.ts) owns the graph's fields.

[`write-graph.ts`](../src/runtime/lib/write-graph.ts) publishes graph files through a temporary file and rename. Readers see a complete prior or new graph. The in-progress stitched checkpoint has separate publication semantics: it can answer before language-server confirmation finishes, so its coverage must retain that pending state.

The result directory holds both current state and the evidence needed to refresh or replay it. Final graph publication does not make every file in that directory one atomic transaction. Consumers needing a stable comparison bind to the selected graph content; they do not infer identity from a directory name or modification time.

## Formats by access pattern

| Data | Representation | Reason |
|---|---|---|
| Queryable graph | Plain JSON, each fact once | Node, browser workers and external tools can read the same graph. Traversal and graph metrics need its connected structure |
| Chunk exports and raw native pages | Gzip JSON / JSON Lines | Refresh and audit readers access these less often; compression keeps repeated provenance from dominating disk use |
| Run timeline | Append-only JSON Lines | Build, refresh and query events replay in sequence. Graph rows already retained in chunk files are referenced instead of copied into each event |
| Previous graph | Hard link where supported, copied when needed | Preserves the replaced snapshot for comparisons without serializing it again |
| Search index and reusable derived results | Separate artifacts keyed by their inputs | Expensive derived data can be reused or discarded without changing the saved graph's evidence |

A result is a directory because refresh can replace changed chunk exports while retaining the rest, append events and preserve the prior graph. The HTML export is the single-file delivery format; it embeds the viewer and its saved data.

## Changes that require coordinated readers

- A path or identity change affects stitching, queries, diffs, source reads, the viewer and enrichment providers. Preserve root-relative correspondence across exports from different checkout directories.
- A new or omitted evidence field changes what absence proves. Query and diff readers must distinguish unavailable evidence from an empty collection; older exports cannot establish the absence of fields they never recorded.
- A cache entry is reusable only when its actual inputs match. Engine and package identity, source content, resolver inputs and output-affecting options belong in the owning cache key. A result-directory path alone is not a content identity.
- A retained answer is separate from its delivery pages. A cursor must preserve every requested evidence item and reject a changed snapshot or incompatible request; see the portable [query](../skills/octocode-graph/references/query.md#delivery-pages), [diff](../skills/octocode-graph/references/diff.md#delivery-pages) and [tool-answer](../skills/octocode-graph/references/tool-pages.md) contracts.

Benchmark storage alternatives with the same graph, complete fields and access pattern. Record parse/decode time, disk size, memory and browser support; a smaller encoding alone does not establish a better query representation.
