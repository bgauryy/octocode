---
name: octocode-graph
description: "Load this skill first for dependency graphs, direction of imports, blast radius, cycles, startup paths or graph CI rules. Include how to interpret a saved graph and verify missing edges."
---

# Octocode Graph

Inspect a named snapshot before rebuilding. Report edge direction and scope. Flag partial or stale coverage. Under a cap give direction, query and coverage caveat once. Use `octocode-graph <command>`, `npx -y @octocodeai/octocode-graph <command>` or, in this checkout, `node packages/octocode-graph/bin/octocode-graph.mjs <command>`. Verify structural claims in source.

Query saved snapshots directly. For function call sites or commit history use `octocode-research` when installed. Use `--refresh` for current code or exact enriched JSON without refresh for observations. Build at workspace root for cross-package binding. For a [large tree](references/build-pipeline.md#selected-directories) use `--scope <dir> --max-files N`, then `--extend <result> --scope <another-dir>` on a new build. Check `isPartial` and saved `bindingScope` before claiming completeness.

```sh
octocode-graph build . --out .octocode/graph-review
octocode-graph query .octocode/graph-review "overview"
octocode-graph query .octocode/graph-review "impact src/worker.ts depth 2" --refresh
```

## Ask

| Question | Run |
|---|---|
| Orient in an unfamiliar project | `overview` → `community <id>` → `about <lead-file>`. Read the actual entry point before describing behavior. |
| Find code by name or by what it does | [`search <words>`](references/query-search.md); filter with `--kind`, `--lang`, `--role`, `--path`, `--exported`, `--param`, `--returns`. For many candidates, [scout source spans](references/query-search.md) with `clasify` if authorized. |
| What surrounds a file or symbol | `about <file\|symbol>`; `context <file\|symbol...> --tokens N` ranks the neighbourhood with a per-page budget (`more:` continues) |
| Dependencies and calls | `impact`, `dependents`, `deps`, `callers`, `callees`. For hubs like `cli.rs`, use `callers <file>#<item>` per public item to narrow impact. |
| Verify calls | Partial zeros are inconclusive. Follow `next.confirm`. Check `importers` and LSP references for registrations. Verify each call site. |
| How A reaches B, loops, prerequisite order | [Walks](references/query-walks.md) · `path [--all]`, `cycle`, `order`, `trace` |
| Possible vs observed loads | [Model loads](references/query-loads.md) with `reach`, `why`, `hubs`. Query `evidence <file>` on enriched exports. Cite artifact and revision. A miss is unknown. Only [capture](references/capture.md) trusted entries with authorization. |
| What is critical | `critical functions`, `critical points`, `critical path [<file>] [--up]`, `top <metric>`, `community` |
| A fresh scope, or native detectors (`issues`, `cochange`, `drift`, `witnesses`, `unresolved`) | `octocode-graph graphQuery '{"queries":[{"path":".","operation":"issues"}]}'` · [Operations](references/operations.md) · [Builds and pagination](references/build-and-read.md) |
| A spelling or literal text | `localSearch` (or `rg`), not the graph |

Use `--runtime` to exclude type-only imports or `--eager` for startup. Follow `next.query` (`more:`) unchanged on the same graph, even after empty rows. See [Saved queries](references/query.md) for budgets, flags and fields. Batch with `printf '%s\n' 'overview 3' 'critical points 5' | octocode-graph query .octocode/graph-review --stdin --json`. Ambiguous names return runnable candidates.

## Go further

| Need | Read |
|---|---|
| CI dependency rules: forbidden, allowed, required, reachable, circular; baseline, SARIF, `--since <rev>` | [Rules](references/rules.md) · [fields](references/rule-fields.md) · [CI](references/rules-ci.md) |
| Bundle bytes, recorded CPU and heap stacks (`hot paths`), minified frames (`locate`), SARIF or path-flow evidence | [Providers](references/providers.md) · [LLVM](references/provider-llvm.md) · [manifest](references/provider-manifest.md) · [bundles](references/provider-bundle.md) · [profiles, locate](references/provider-profiles.md) · [data flow](references/provider-data-flow.md) |
| What a metric means · quality, risk, retest and migration order | [Algorithms](references/algorithms.md) · [Quality checks](references/quality-checks.md) |
| A PR, branch or refactor comparison | `diff BEFORE AFTER --quick --json` separates source drift from structure. Expand `details`. [Compare merge base and head](references/diff-review.md) · [diff evidence](references/diff.md) |
| Docs, configs and manifests linked to code (`links`); record a missed link | [Links](references/links.md) |
| Build options, replay · build phases, cache, registry · viewer server, events | [Commands](references/commands.md) · [Pipeline](references/build-pipeline.md) · [Viewer and events](references/viewer-events.md) |
| Saved files, coverage lines, HTML export | [Output](output.md) |
| Viewer chat · durable notes · architecture layers | [Chat](references/chat.md) · [Wiki](references/wiki.md) · [pages](references/wiki-pages.md) · [Modeling](references/modeling.md) |

Verify locations via `localFetch` or equivalent ([evidence](references/evidence.md)). Run `confirm:` before claiming all callers. Return evidence and coverage gaps. Rankings measure graph structure. See `brief.txt` for coverage.

Discover commands via `octocode-graph tools`. `octocode-graph mcp` serves `build_graph`, `query_graph`, `refresh_graph`, `diff_graph`, `check_graph` and `link_graph`. CLI `--json` matches MCP `structuredContent`. Reuse the build’s `result` directory. `channel` enables the viewer. Native `graphBuild` and `graphQuery` are CLI-only. JS exports `buildGraph`, `openGraph`, `openFreshGraph`, `refreshGraph`. Use `.query(text)` or `.diffFrom(before)` on opened graphs. [Arguments and freshness](references/query-surfaces.md) · [tool paging](references/tool-pages.md)
