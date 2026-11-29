# Octocode Graph

Build a repository graph, find callers and dependency paths, assess change impact, and compare saved snapshots. The CLI, MCP server, JavaScript API and interactive viewer share the same graph queries. Graph construction uses the native engine included through the `octocode-mcp` dependency.

## Start with a repository

Requires Node 24.15 or later. Run from the repository you want to inspect:

```sh
npm install --save-dev @octocodeai/octocode-graph
npx octocode-graph build . --out .octocode/first-run
npx octocode-graph query .octocode/first-run 'search main'
npx octocode-graph query .octocode/first-run 'about src/main.ts'
```

Use a path returned by `search` in the next query. A build prints its saved result directory and counts as JSON. Read that directory's `brief.txt` for scope and coverage. To explore it visually:

```sh
npx octocode-graph serve --replay .octocode/first-run
npx octocode-graph html .octocode/first-run graph.html
```

The viewer command prints its URL. The HTML command writes a standalone interactive page. Without installing, use `npx -y @octocodeai/octocode-graph <command>` for any command here.

Build from the workspace root when you need relationships across packages. The default build resolves that scope in one native snapshot; package boundaries only group export work. `--whole` uses one export partition with the same binding scope. If a native size limit forces separate snapshots, the saved graph’s `bindingScope` coverage field becomes `partitioned` and coverage is explicitly partial. A file path builds only that file. The default `--lsp smart` confirms selected calls through available language servers; `--lsp all` probes every eligible callable declaration, and `--lsp off` produces a syntax-only graph. Skipped or unanswered probes remain visible in coverage. [Build options](skills/octocode-graph/references/commands.md) · [Evidence and limits](skills/octocode-graph/references/evidence.md)

## Ask focused questions

```sh
npx octocode-graph query .octocode/first-run 'callers src/main.ts#main'
npx octocode-graph query .octocode/first-run 'impact src/main.ts depth 2'
npx octocode-graph query .octocode/first-run 'path src/main.ts src/lib.ts'
npx octocode-graph query .octocode/first-run 'context src/main.ts --tokens 1024' --json
```

Saved queries work offline. Plain queries disclose unverified source freshness; use `query <result> '<query>' --refresh` when the answer must reflect current files and resolver inputs. An explicit `refresh <result>` updates the saved graph and retains its predecessor as `previous.json`.

Large answers return executable continuations. For saved queries, run `next.query` (text output: `more:`) unchanged against the same result. Continue until it is absent, including pages containing edges or other evidence without rows. Budgets control delivery, not which evidence exists; indivisible oversized values remain whole. [Query syntax and pagination](skills/octocode-graph/references/query.md) owns defaults, filters, ranked selection and cursor recovery.

Graph relationships identify places to inspect. Read the cited source before making a code claim, and follow `confirm` calls before claiming every caller. Scope, incomplete probes, confidence and unresolved bindings limit what an empty result proves.

## Review a pull request

Build the PR's exact merge base and head from separate clean source directories, using the same scope and options:

```sh
npx octocode-graph build /path/to/merge-base --out /path/to/review/before --lsp off
npx octocode-graph build /path/to/pr-head --out /path/to/review/after --lsp off
npx octocode-graph diff /path/to/review/before /path/to/review/after --json
```

The comparison includes declaration signatures, call witnesses, dependency changes, cycles and structural findings. Follow its returned `next` to finish the evidence. Keep the exact Git revisions with the results and also inspect the source diff: graph changes do not prove runtime breakage or unchanged function bodies. [PR and branch workflow](skills/octocode-graph/references/diff-review.md) · [Diff fields and continuation](skills/octocode-graph/references/diff.md)

## Connect an MCP client

Add a stdio MCP server:

```json
{
  "mcpServers": {
    "octocode-graph": {
      "command": "npx",
      "args": ["-y", "@octocodeai/octocode-graph", "mcp"]
    }
  }
}
```

The server exposes `build_graph`, `query_graph`, `refresh_graph`, `diff_graph`, `check_graph` and `link_graph`. `query_graph` accepts a saved `result`, the same `query` string as the CLI, and optional `refresh: true`. The [bundled skill](skills/octocode-graph/SKILL.md) supplies the agent workflow and is exported as `@octocodeai/octocode-graph/skill`. `channel` adds the live viewer, chat and wiki for Claude Code.

Native `graphBuild` and `graphQuery` are CLI commands, not MCP tools:

```sh
npx octocode-graph schema graphQuery --view variants
npx octocode-graph graphBuild '{"queries":[{"path":"."}]}' --json
npx octocode-graph graphQuery '{"queries":[{"path":".","operation":"cycles"}]}' --all-pages
```

`--all-pages` reconstructs every native response page and evidence fragment, checking stated counts. [Native build and query workflow](skills/octocode-graph/references/build-and-read.md)

## Use the JavaScript API

```js
import { buildGraph, openGraph, openFreshGraph, refreshGraph } from '@octocodeai/octocode-graph';

const { out } = await buildGraph('.', { lsp: 'smart' });
const graph = openGraph(out);
const answer = graph.query('about src/main.ts');
// Pass each answer.next.query to graph.query until no continuation remains.
await refreshGraph(out);
const current = await openFreshGraph(out);
const changes = current.diffFrom(`${out}/previous.json`);
```

The package also exports native `graphBuild` and `graphQuery` functions, which preserve their native input and response envelopes; `startMcp`; and `runGraphCli` from `@octocodeai/octocode-graph/cli`. [Saved-query surfaces](skills/octocode-graph/references/query-surfaces.md)

## More workflows

| Task | Command and guide |
|---|---|
| Check dependencies in CI | `check <result> --format sarif` · [rules](skills/octocode-graph/references/rules.md) |
| Inspect docs and code links | `query <result> 'links --unresolved'` · [links](skills/octocode-graph/references/links.md) |
| Build or annotate a code wiki | `wiki build <result>` · [wiki](skills/octocode-graph/references/wiki.md) |
| Add coverage, traces, profiles or bundle evidence | `enrich` · [providers](skills/octocode-graph/references/providers.md) |
| Check local prerequisites | `preflight --json` · [commands](skills/octocode-graph/references/commands.md) |
| Inspect a build or its cache | `events <result>` and `cache stats` · [pipeline](skills/octocode-graph/references/build-pipeline.md) |
| Read or share saved artifacts | [Saved result files](skills/octocode-graph/output.md) |

## Develop

```sh
yarn workspace @octocodeai/octocode-graph verify
cd packages/octocode-graph
npm pack
```

Verification builds the package and checks TypeScript, formatting, lint, the skill and package tests. Packing builds the distributable CLI, ESM entry points, declarations and portable skill. `yarn docs:check` executes marked skill examples through the source CLI against an isolated graph and follows their continuations; native builds, providers and live viewers have separate integration checks.

[Architecture and implementation boundaries](ARCHITECTURE.md)
