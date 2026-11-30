# Graph package architecture

This package turns native graph evidence into saved repository graphs and serves the same queries through Node and browser interfaces. [README](README.md) owns user setup; the portable [graph skill](skills/octocode-graph/SKILL.md) owns agent workflows and operational contracts; [saved artifacts](skills/octocode-graph/output.md) explains artifact choices.

## Boundaries

| Owner | Responsibility |
|---|---|
| `src/cli.ts`, `src/index.ts` | Public CLI routing and JavaScript exports. Native `graphBuild` / `graphQuery` preserve the engine's envelopes |
| `src/runtime/api.ts` | Saved graph build, open, refresh and comparison operations used by CLI, MCP and library callers |
| `src/runtime/lib.ts`, `lib/pin-cli.ts`, `tools.ts`, `all-pages.ts` | Resolve and pin the native engine, load its published limits, execute calls over a persistent multiplexed NDJSON `octocode-mcp serve --stdio` worker (with `execFile` fallback) and reconstruct paged evidence |
| `pipeline.ts`, `build-plan.ts`, `plan.ts`, `section.ts`, `stitch.ts` | Plan work, extract and combine native evidence, then publish the graph |
| `lsp.ts`, `verify.ts`, `metrics.ts` | Confirm selected calls, check source correspondence and derive structural measurements |
| `refresh.ts`, `graph-cache.ts` | Detect changed inputs and reuse only matching extraction or confirmation results |
| `query.ts`, `registry.ts`, `lib/run-output.ts` | Resolve a saved result, identify its source scope and manage run output |
| `query-api.ts` and `query-*.ts` | Parse and compute saved graph queries, independent of presentation |
| `paging/`, `query-delivery.ts`, `query-replay.ts`, `diff-delivery.ts` | Deliver complete evidence through bounded pages and retain computations for continuation |
| `mcp-server.ts`, `server.ts`, `src/assets/`, `src/browser/` | Adapt the shared operations to MCP, the live viewer and offline replay |

Paths without a prefix in this table are relative to `src/runtime/`. Tool input and output types are generated from the native contract; this package does not own a second native schema.

## Evidence flow

```mermaid
flowchart LR
  source[Source scope] --> native[Shared native snapshot]
  native --> pages[Complete evidence walks]
  pages --> graph[Saved graph]
  lsp[Language server answers] --> graph
  graph --> query[Shared queries and comparisons]
  query --> delivery[Retained answer and delivery pages]
  delivery --> cli[CLI and MCP]
  delivery --> viewer[Live and offline viewers]
```

The run event stream records phases, native calls, coverage and publication. The graph and the event log serve different consumers: queries read graph state, while replay reconstructs the timeline. A graph published before confirmation finishes must disclose the remaining work.

Package boundaries partition export targets, not binding context. `build-plan.ts` keeps these plans separate. The root snapshot is the authority for callers, cycles and findings; its `SectionData` is stored once. A native scope refusal may refine the semantic plan, in which case `bindingScopePartitioned` discloses incomplete cross-snapshot binding.

Export workers await compressed evidence persistence before advancing a page, so slow writes cannot retain an unbounded queue of page strings and compression jobs. Native read/search/AST calls inside `src/runtime/lib.ts` multiplex over one persistent `unref()`ed `octocode-mcp serve --stdio` worker per pinned binary and workspace so multi-step graph builds and queries avoid per-call subprocess startup while sharing warm in-memory engine memos. A changed semantic snapshot invalidates cached LSP answers, including empty answers whose missing target may now exist.

## Invariants when changing the package

- Preserve evidence through every boundary. Native continuations, shared fields and row fragments are reconstructed before graph consumers read them; count or identity conflicts invalidate that walk.
- Keep unresolved bindings and incomplete probes visible. A complete export proves that its requested evidence was read, not that static analysis resolves every program behavior. Structural metrics do not measure runtime frequency.
- Keep queries portable. The browser and Node surfaces use the same query implementation; filesystem, subprocess and provider work stays at their adapters.
- Keep computation separate from delivery. A page budget cannot silently remove rows or nested witnesses. Continuations bind to the request and graph identity; oversized indivisible evidence remains whole.
- Keep snapshot freshness separate from cached answer reuse. Current-code answers require the source inventory and native identity checks; modification times of indexed files alone do not establish freshness.
- Publish complete graph files atomically. Preserve the replaced graph for diffing and avoid treating a registry entry or output path as proof of source identity.

The portable references own [query delivery](skills/octocode-graph/references/query.md#delivery-pages), [diff evidence](skills/octocode-graph/references/diff.md) and [retained tool answers](skills/octocode-graph/references/tool-pages.md). Update the owning contract and all affected surfaces together when changing behavior.

## Build and verification

Source modules import `.ts` paths so Node tests exercise source directly. Runtime command entries call their module's `main`; reusable modules do not execute themselves on import. The build bundles Node entry points with shared chunks, builds browser assets and emits declarations. It leaves generated native types at their generator's boundary.

Use the package's `verify` task for its build, lint, TypeScript, skill and tests. `docs:check` executes marked skill examples against isolated saved graphs, including continuations. Native extraction, language-server behavior and live viewer transport require their integration checks; passing an offline query fixture does not establish those paths.
