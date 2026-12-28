Load when asking a saved graph a structural question: owns the walk flags, argument forms and result fields, and routes to each query's row.

# Ask the graph

For queries against a native snapshot, use [native graph queries](operations.md). The commands here query the viewer graph, including stitched edges and available LSP confirmations. After the `graph-ready` event, ask the live viewer for the latest evidence or pass `<out>/stitched.json` to the shell query for the initial snapshot.

One query language answers over the whole stitched, weighted file graph of a result (`data.json`: every chunk, cross-chunk imports and calls, the weights recorded on file edges). Production edges only unless `--tests`. Walks (`impact`, `deps`, `dependents`, `path`, `cycle`, `critical path`) follow strong edges: an import or a call with full evidence (LSP-resolved or high confidence). Metrics count every production edge, so a walk can be empty for a file the metrics place in a cycle; its summary and `stats.weakAdds` (`weakSize` for `cycle`, `weakHops` for `path`) state what `--weak` would add, which is edges backed only by calls bound by name (graph confidence medium or low). `--imports` walks import edges only. Whole evidence values are delivered through [pages](#delivery-pages); ranked operations can select a [row count](#walk-flags-and-row-counts) before delivery.

| Need | Read |
|---|---|
| `overview`, `search`, `context`, `about`, `files`, `links` | [Find code](query-search.md) |
| `impact`, `deps`, `dependents`, `path`, `region`, `order`, `trace`, `cycle`, `community`, `callers`, `callees`, `critical`, `top` | [Walks and rankings](query-walks.md) |
| `evidence`, `reach`, `why`, `hubs`, `bundle`, `hot`, a minified frame | [What loads and what it costs](query-loads.md) |
| Several questions in one load; asking from the viewer, the library, MCP or the channel | [Where to ask](query-surfaces.md) |
| Pointing at nodes in a reply · the wiki through `reply wiki` or the channel | [Chat](chat.md) · [wiki operations](wiki.md#operations) |

## Walk flags and row counts

Every import records its kind (`static-import`, `type-import`, `dynamic-import`, `named-reexport`, `type-named-reexport`, `commonjs-require`, `rust-use`, …). Walks over every edge tag a file reached through `import type` with `load: type` (it never loads) and one reached through `import()` with `load: deferred`, and the summary says how many and names `--runtime`. Path hops carry `load`, and their `evidence` lists the hop's import `kinds`.

| Flag | Walks |
|---|---|
| `--runtime` | Modeled runtime edges. Drops type-only imports (`import type`, `export type`, an import TypeScript elides). In JS/TS and Python a call alone loads nothing, so only import pairs; where a language binds at compile time (Go files of one package, C# and Scala namespaces, Java, Rust, C) a resolved call is a dependency too, so its call pairs stay as `compile`. `top`, `cycle` and `critical points` measure again over these edges |
| `--eager` | Modeled startup edges. Also drops `import()` and Python imports inside functions. What loads at startup |
| `--count` | The count only (`count`), rows left out |
| `--group dir\|dir:N\|chunk\|package\|depth` | One row per group with its `count` and `bytes`: `dependents util.ts depth all --group dir:2` |

An import whose load the graph cannot establish (a parser fallback, a value import used only as a type, an import between chunks from an engine that did not record its kind) counts as loading; `reach` lists each as `unsettled`.

`overview` selects five multi-file communities by default. Other ranked answers (`top`, `hubs`, `critical`, `hot`) select the best 20 rows unless given a count or `all`; the summary names the form that selects every row. This selection is independent of delivery pages. By default `search` selects every matched row. Use [discovery](query-search.md#find-code) for a compact lead and `next.full` to request the complete search. Add `--all` to discovery to select every compact row.

## Delivery pages

Saved queries share a delivery budget across CLI, MCP, library, viewer and offline queries. The default is an estimated 4096 tokens, calculated from serialized JSON characters divided by four; it is not a model tokenizer. Put `--tokens N` inside the query to choose another positive budget, for example <!-- graph-example: query -->`impact src/main.ts depth all --tokens 1024`.

Run the exact `next.query` (text: `more:`) against the same saved graph to continue. It carries `--cursor` and retains the operation, arguments, filters and budget. Do not construct a cursor or change its query. A graph or computed answer change refuses the continuation; restart the original query against the new graph.

Every top-level evidence array is delivered in order, each element once. Keep each page's object evidence and concatenate arrays by field until `next.query` is absent. A page can contain edges, nodes or other evidence with no rows; an empty `rows` array does not mean the walk ended. `pagination.from`, `shown` and `total` count evidence units, not rows; `tokens` is the estimated page size and `budget` the requested target. A whole row, nested witness list or object that cannot fit remains intact and sets `pagination.oversized: true`.

`context` keeps its default 1024-token budget and accepts `--from` for an initial ranked-row offset; subsequent delivery uses the same pinned `--cursor` continuation as other queries. Follow `next.query` unchanged. A requested count such as `top pagerank 10` limits the selected answer to ten rows; increasing the delivery budget does not widen that selection.

## Arguments and results

A file is a root-relative path, an absolute path under the root, `path:line`, a unique suffix (`pipeline.ts`) or a node id. An ambiguous or unknown argument is an error with every candidate as a re-runnable query (`impact b/util.ts`, `impact c/util.ts`); nothing is guessed.

Queries may be written naturally: filler words (`callers of x`, `path from a to b`), op typos and synonyms (`serach`, `cycles`, `dependencies`), questions, misspelled or not (`who calls x`, `whoo calls x`, `what imports a.ts`), metric nicknames where `top` takes its metric, first or after `by` (`top pr`, `top in 3`, `top 5 by pr`), a ranking phrase with a metric's full name and the count anywhere (`rank files by pagerank top 5` reads as `top pagerank 5`) except after a connecting word (`of`, `for`, `on`, `in`, `from`, `to`), punctuation around a word (`rank files by pagerank, top 5`, `top pagerank 5.`, `who calls runQuery?`), a whole query in quotes, and a misspelled file or symbol with one near match are each read as one exact query. Punctuation never hides an op, a phrase or connecting word, a metric, a form or a count; a file or symbol is looked up as written first and without its punctuation only when that is unknown. The result's `readAs` gives that query and each change, and the text output starts with `read as:`. When a misspelling or a typo is near several names, or a ranking phrase names several metrics, nothing is answered and the candidates come back instead. A phrase whose only metric words are plain words in another role (`top 5 files in src`, `top 5 files in core`) reads no metric, so `top` refuses with the metric list.

Results include `scope` with the export root, snapshot label and known coverage status. A null coverage status means the export did not record it. `nodes` are the ids to highlight, `edges` the `[u, v]` pairs that carry the answer, each row `{ id, label, chunk, loc: { path, line }, ... }` plus its op's fields (`depth`, `weight`, `through`, `nextFile`, `order`, `rank`, `value`, `symbol`, `via`, `evidence`).
