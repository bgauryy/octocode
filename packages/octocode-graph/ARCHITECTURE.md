# Graph package architecture

This package turns native graph evidence into saved repository graphs and serves the same queries through Node and browser interfaces. [README](README.md) owns user setup; the portable [graph skill](skills/octocode-graph/SKILL.md) owns agent workflows and operational contracts; [saved artifacts](skills/octocode-graph/output.md) explains artifact choices.

## Boundaries

| Owner | Responsibility |
|---|---|
| `src/cli.ts`, `src/index.ts` | Public CLI routing and JavaScript exports. Native `graphBuild` / `graphQuery` preserve the engine's envelopes |
| `contract/` (source checkout only) | Descriptions, schemas and routes of native `graphBuild` / `graphQuery`; `@octocodeai/config` joins them with core and generates the native contract |
| `src/runtime/api.ts` | Saved graph build, open, refresh and comparison operations used by CLI, MCP and library callers |
| `src/runtime/lib.ts`, `lib/pin-cli.ts`, `tools.ts`, `all-pages.ts` | Resolve and pin the native engine, load its published limits, execute calls over a persistent multiplexed NDJSON `octocode-mcp serve --stdio` worker (with `execFile` fallback) and reconstruct paged evidence |
| `pipeline.ts`, `build-plan.ts`, `plan.ts`, `section.ts`, `stitch.ts` | Plan work, extract and combine native evidence, then publish the graph |
| `lsp.ts`, `verify.ts`, `metrics.ts` | Confirm selected calls, check source correspondence and derive structural measurements |
| `refresh.ts`, `graph-cache.ts` | Detect changed inputs and reuse only matching extraction or confirmation results |
| `query.ts`, `registry.ts`, `lib/run-output.ts` | Resolve a saved result, identify its source scope and manage run output |
| `query-api.ts` and `query-*.ts` | Parse and compute saved graph queries, independent of presentation |
| `diff-review.ts` | Pin the two resolved exports by byte digest, reuse parsed inputs, compare recorded structure and optionally ask native drift about retained scopes |
| `profile-ingest.ts` and `profile-paths.ts` | Map V8 frames once, optionally retain parent indexes and exclusive cost, then rank stacks and compare compatible recordings offline |
| `paging/`, `query-delivery.ts`, `query-replay.ts`, `diff-delivery.ts` | Deliver complete evidence through bounded pages and retain computations for continuation |
| `mcp-server.ts`, `tool-contracts.ts`, `tool-cli.ts` | Register each saved handler with one input and output contract. MCP and generated commands share the registration and return the same structured data. The CLI lazy-loads the bundled private `mcp-to-cli` library for discovery and tool names. Local commands use the same argument checker as stdio. The viewer, wiki, build and rule handlers load their heavier dependencies on demand. |
| `serve.ts`, `src/assets/`, `src/browser/` | Adapt the shared operations to MCP, the live viewer and offline replay |

Paths without a prefix in this table are relative to `src/runtime/`. The runtime's tool input and output types are generated from the native contract; `contract/` is the only authored native schema.

## Evidence flow

```mermaid
flowchart LR
  source[Root or selected directories] --> inventory[Check source budget]
  previous[Previous result] -->|refresh or extend| inventory
  inventory --> native[Native snapshot per binding scope]
  native -->|new snapshot| pages[Complete evidence walks]
  native -->|matching ID and counts| reuse[Reuse validated export]
  reuse --> graph
  pages --> graph[Saved graph]
  lsp[Language server answers] --> graph
  graph --> query[Shared queries and comparisons]
  previous -->|shared scope only| query
  query --> delivery[Retained answer and delivery pages]
  delivery --> cli[CLI and MCP]
  delivery --> viewer[Live and offline viewers]
```

The run event stream records phases, native calls, coverage and publication. The graph and the event log serve different consumers: queries read graph state, while replay reconstructs the timeline. A graph published before confirmation finishes must disclose the remaining work.

Package boundaries partition export targets, not binding context, by default. `build-plan.ts` keeps these plans separate (`--whole` also merges export partitions into one group). The root snapshot is the authority for callers, cycles and findings; its `SectionData` is stored once. Passing `--partitioned`, or hitting a native scope refusal that refines the semantic plan, splits into parallel snapshots and sets `bindingScopePartitioned` to disclose incomplete cross-snapshot binding.

## Reuse and invalidation

Each section requests one native snapshot and follows its resume calls. Cache reuse requires matching ID and counts. On a miss, export reads the same snapshot. Workers persist compressed evidence before advancing a page, bounding the queue of pending writes.

Native reads, searches and AST calls share a persistent `octocode-mcp serve --stdio` worker per pinned binary and workspace. Live queries and builds decode the same compact or structured native call rows. Unreadable rows leave a probe partial and uncached. A changed semantic snapshot invalidates cached LSP answers, including empty answers whose missing target can now exist.

Explicit directory selections use independent native snapshots and retain unresolved call evidence for later stitching. The source budget applies to the combined inventory before ingest. A scoped refresh reuses current sections, and an extension revalidates its selection into a separate result. Saved diffs preserve the original graph identities while comparing only shared scope when selections differ.

## Query costs

The brief and `overview` share `community-ranking.ts` to rank stored communities by summed PageRank. Both scan memberships once and sort the groups. Only `community <id>` expands the members and computes their links. An exact declaration lookup can read the search sidecar without constructing the full text index.

Saved queries share file and symbol lookups. The production and test-inclusive views each reuse their own evidence and weighted edges. Adjacency and components depend on all three walk filters (`--imports`, `--weak` and load mode), so changing query order cannot change the result.

The export keeps callable declarations even when no calls bind to them. A symbol `region` adds its known endpoints to the call graph so it can distinguish disconnected declarations from unknown IDs. Rankings still use only linked functions.

On a symbol route the existing reverse breadth-first search records the next step toward the outcome. Following those steps from the entry yields one shortest chain. Each source row carries its own `nextCall` evidence from the shared call index. This keeps alternatives in the region and avoids repeating a whole chain on every page.

## Runtime observations

`enrich.ts` checks manifest digests and producer-supplied revision labels. Provider adapters emit attributed relations into a separate export. The saved query index builds a reverse lookup of file measurements on first use. It holds references to matching relations and reuses them across questions. The overview reads provider metadata alone. Neither path runs the target project.

`runtime/capture.ts` is an explicit CLI entry. It validates a user-supplied Node script against the saved scope, pins the export digest and reuses the read-only portion of refresh before and after execution. The detector checks the inventory and native snapshot identities without opening compressed chunk payloads or registering another build. Node writes one kind of artifact per run. The existing manifest writer and importer pin and verify those bytes. The V8 adapter maps positive file counts to `COVERS`. CPU and heap use the existing profile adapters. Providers share a file ID set per immutable export. Dedicated output directories keep workload runs separate.

`query-evidence.ts` returns individual positive coverage records, spans with source attributes and file-level profile rows. It preserves units and links to `trace` or `hot`. The load model stays independent of these observations. An enriched file pins one export, so refreshing its parent run cannot update its measurements.

## Invariants when changing the package

- Preserve evidence through every boundary. Native continuations, shared fields and row fragments are reconstructed before graph consumers read them; count or identity conflicts invalidate that walk.
- Keep unresolved bindings and incomplete probes visible. A complete export proves that its requested evidence was read, not that static analysis resolves every program behavior. Structural metrics do not measure runtime frequency.
- Keep queries portable. The browser and Node surfaces use the same query implementation; filesystem, subprocess and provider work stays at their adapters.
- Keep computation separate from delivery. A page budget cannot silently remove rows or nested witnesses. Continuations bind to the request and graph identity; oversized indivisible evidence remains whole.
- Keep snapshot freshness separate from cached answer reuse. Current-code answers require the source inventory and native identity checks; modification times of indexed files alone do not establish freshness.
- Publish complete graph files atomically. The first unchanged refresh establishes a diff baseline. Later unchanged refreshes preserve the last replaced graph. Avoid treating a registry entry or output path as proof of source identity.

The portable references own [query delivery](skills/octocode-graph/references/query.md#delivery-pages), [diff evidence](skills/octocode-graph/references/diff.md) and [retained tool answers](skills/octocode-graph/references/tool-pages.md). Update the owning contract and all affected surfaces together when changing behavior.

## Build and verification

Source modules import `.ts` paths so Node tests exercise source directly. Runtime command entries call their module's `main`; reusable modules do not execute themselves on import. The build bundles Node entry points with shared chunks, builds browser assets and emits declarations. It leaves generated native types at their generator's boundary.

Use the package's `verify` task for its build, lint, TypeScript, skill and tests. `docs:check` executes marked skill examples against isolated saved graphs, including continuations. Native extraction, language-server behavior and live viewer transport require their integration checks; passing an offline query fixture does not establish those paths.

## Budgeted structural comparisons

Saved queries and diffs share `fitPage` and the exact serialized size accounting in `runtime/paging/index.ts`. Diff cursors bind the ordered comparison, offset and budget. The compact cursor reader still accepts the original JSON encoding. An immutable plan caches the collection paths and prefix lengths. The first page carries all scalar facts. For small budgets, subsequent pages reuse a reduced copy of the fixed context with the same collection paths. No native snapshots are rebuilt during delivery. Profile comparisons retain their own measurement metadata.
