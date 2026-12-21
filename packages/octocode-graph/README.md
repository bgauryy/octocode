# Octocode Graph

**Trace a call, find who depends on it, and see what changed after an edit.** Octocode Graph builds a local map of files, symbols, imports and calls. Developers and coding agents can query the same saved snapshot from the CLI, MCP, JavaScript or an interactive viewer.

[Install](#install) · [Quick start](#start-with-a-repository) · [Features](#features) · [Example workflow](#trace-a-change-from-both-directions) · [MCP setup](#connect-an-mcp-client) · [Benchmark](#benchmark-against-graphify)

**Why build a graph?** Suppose you need to change `charge()`. A text search finds its name. A graph lets you follow calls from the entry point, work backward from `charge` to its callers, and identify which tests to inspect. Build once, ask follow-up questions offline, then open the cited lines to verify the answer.

## Benchmark against Graphify

**Octocode answered 54 of 54 questions correctly.** [Graphify 0.9.129](https://pypi.org/project/graphifyy/0.9.129/) answered 46. Across all six source trees, Octocode queried saved graphs faster and Graphify built them faster.

[![Octocode vs Graphify — correct answers 54/54 vs 46/54, complete chains 6/6 vs 4/6, median CLI query 134.2 vs 195.4 ms, median clean build 7.87 vs 4.25 s](docs/graphify-comparison.svg)](docs/benchmarks.md)

On the 46 questions both tools answered correctly, Octocode’s median CLI query took **31% less time**. The two extra complete chains came from following a Rust receiver in Tokio and a Java static import in Guava.

<details>
<summary>Compare all six projects, timings and call sites</summary>

| Project | Grammar | Files | Octocode build | Graphify build | Octocode query | Graphify query | Links (Octocode / Graphify) |
|---|---|---:|---:|---:|---:|---:|---:|
| Excalidraw math | TypeScript | 16 | 7.55 s | 1.90 s | 107 ms | 174 ms | 3 / 3 |
| Django utils | Python | 48 | 6.26 s | 3.23 s | 136 ms | 194 ms | 3 / 3 |
| Prometheus model | Go | 52 | 9.80 s | 9.18 s | 139 ms | 212 ms | 3 / 3 |
| Tokio sync | Rust | 41 | 6.69 s | 5.69 s | 145 ms | 215 ms | 3 / 2 |
| Guava base | Java | 53 | 8.78 s | 4.25 s | 122 ms | 186 ms | 3 / 2 |
| nlohmann/json headers | C++ | 50 | 9.30 s | 7.39 s | 130 ms | 177 ms | 3 / 3 |

Each row shows the median of three clean builds and 33 fresh-process queries per tool, including misses. The final column counts verified links out of three for each tool. The chart above pools all 18 builds per tool and limits query timing to shared correct answers.

**Before and after.** Octocode improved from 46 to 54 correct answers across 18 caller, 18 callee and 18 route checks. It retained all 24 sampled definitions, up from 23. The combined `data.json` size grew by 14.7%. Both tools represented all 260 files, including 50 C++ headers.

**For agents.** A connected Octocode MCP server matched the CLI on all 198 requests at a median 8.00 ms after initialization, including cache reuse. Ask `region` with two symbol IDs and follow `nextCall.target` for a shortest route with call-site lines and confidence.

</details>

Measured 13 December 2026 on a busy macOS arm64 host with LSP off and no model calls. These results cover selected subtrees. [See pinned inputs, call sites, timing ranges and reproduction steps](docs/benchmarks.md).

## Install

Use **Node.js 24.15 or later**. The package depends on `@octocodeai/octocode-mcp` for its native engine. The syntax-only workflow below works without a language server or model API key.

### From npm

Run these commands in the project you want to inspect. Without installing, replace `npx octocode-graph` with `npx -y @octocodeai/octocode-graph`.

```sh
node --version
npm install --save-dev @octocodeai/octocode-graph
npx octocode-graph preflight --json
```

Check `layers.graph` and any actions in `todo`.

### From the Octocode checkout

Start at the root of the [Octocode monorepo](https://github.com/bgauryy/octocode) with Yarn 4.9.1 available. Build the workspace dependencies, then let `npm pack` build and package Graph.

```sh
yarn install --immutable
yarn workspace @octocodeai/mcp-to-cli build
yarn workspace @octocodeai/config build:dev
cd packages/octocode-graph
npm pack
```

Install the resulting `.tgz` archive with `npm install --save-dev /path/to/octocodeai-octocode-graph-0.1.0.tgz`. If you already have a built Octocode checkout, run `node /absolute/path/to/octocode/packages/octocode-graph/bin/octocode-graph.mjs` in place of `npx octocode-graph` from the project you want to analyze.

## Start with a repository

Run from the project root. For a large monorepo, [start with a smaller scope](#start-small-in-a-large-repository).

<details>
<summary>Try the billing example in an empty project</summary>

In a fresh npm project with Graph installed, create these three files before running the build below. Graph reads the TypeScript without compiling or executing it.

```sh
mkdir src
printf '%s\n' "import { checkout } from './checkout';" 'export function main() { return checkout(42); }' > src/main.ts
printf '%s\n' "import { charge } from './billing';" 'export function checkout(total: number) { return charge(total); }' > src/checkout.ts
printf '%s\n' 'export function charge(total: number) { return total; }' > src/billing.ts
```

Expect three files, two imports and two calls. After the build, follow the [billing walkthrough](#trace-a-change-from-both-directions).

</details>

```sh
npx octocode-graph build . --lsp off --out .octocode/first-run
npx octocode-graph query .octocode/first-run 'overview 3'
npx octocode-graph query .octocode/first-run 'search main --symbols'
```

1. **Check coverage.** The build prints file, import and call counts. Open `.octocode/first-run/brief.txt` for a summary. The reusable graph is in `data.json` in the same directory.
2. **Find a starting point.** `overview 3` ranks up to three groups of related files. Follow a returned `community <id>` query to inspect one. Shared utilities often rank highly.
3. **Pick a symbol.** Replace `main` with a name from your project. Copy the full `file#symbol` ID from a search hit into `about` or `callers`.

The first build uses `--lsp off` for a quick syntax-only pass. Omit it for the default `smart` mode, which checks selected calls with available language servers. Use `--lsp all` to probe every eligible callable declaration. Check skipped and unanswered probes before relying on an empty result. [Build options](skills/octocode-graph/references/commands.md) · [Evidence and limits](skills/octocode-graph/references/evidence.md)

**Explore visually.** Start the local viewer and open the URL it prints, or export an interactive HTML file that opens without a server.

```sh
npx octocode-graph serve --replay .octocode/first-run
```

```sh
npx octocode-graph html .octocode/first-run .octocode/graph.html
```

## Features

| Goal | What to run | What to look for |
|---|---|---|
| Explore unfamiliar code | `overview` → `community <id>` | Related files, leading dependencies and connections between groups |
| [Trace a feature](#trace-a-change-from-both-directions) | `callees` → `region` | A shortest call chain, alternate routes and steps every modeled route shares |
| Assess a change | `callers` → `impact` | Direct callers, transitive dependents and tests to inspect |
| Understand startup | `reach` → `why` | The import chain that brings in a file, with `--eager` for startup loads |
| [Measure a workload](#did-this-file-run) | `capture` or `enrich` → `evidence` → `hot paths` | Observed files and sampled CPU paths for a named run |
| [Review a change](#review-a-pull-request) | `refresh` → `diff --quick` | Added dependencies, changed calls and new cycles |
| [Enforce boundaries in CI](skills/octocode-graph/references/rules.md) | `check` | Forbidden dependencies, the chain behind each violation and SARIF output |
| [Give an agent context](#consume-results-in-an-agent) | `query_graph` with `context` | Ranked files, symbols and source locations within a page budget |

## What is supported

Every cell below was checked on 2026-12-21 by a run on a tiny fixture per language (an exporter, a cross-file caller, a class hierarchy, an overload pair and a dynamic load; `build --lsp off`, then asserted against the saved graph). ✅ works, ⚠️ works with the named limit, ❌ not supported or not found, – the language has no such feature.

### Languages

| Language | Symbols | Calls | Imports | Exports | Re-exports | Inherits | Overloads | Dynamic load | LSP | Server |
|---|---|---|---|---|---|---|---|---|---|---|
| TypeScript | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | typescript-language-server |
| TSX | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | – | ✅ | ✅ | typescript-language-server |
| JavaScript (ESM) | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | – | ✅ | ✅ | typescript-language-server |
| JavaScript (CommonJS) | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | – | ✅ | ✅ | typescript-language-server |
| Python | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | basedpyright-langserver |
| Java | ✅ | ✅ | ✅ | ✅ | – | ✅ | ✅ | ✅ | ✅ | jdtls |
| Go | ✅ | ✅ | ✅ | ✅ | – | ✅ | – | – | ✅ | gopls |
| Rust | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | – | – | ✅ | rust-analyzer |
| C | ✅ | ✅ | ✅ | ✅ | – | – | – | – | ✅ | clangd |
| C++ | ✅ | ✅ | ✅ | ✅ | – | ✅ | ✅ | – | ⚠️ compile_commands.json | clangd |
| C# | ✅ | ✅ | ✅ | ✅ | – | ✅ | ✅ | ✅ | ❌ | csharp-ls |
| Scala | ✅ | ✅ | ✅ | ✅ | – | ✅ | ✅ | – | ✅ | metals |
| CUDA | ✅ | ✅ | ✅ | ✅ | – | – | – | – | ⚠️ compile_commands.json | clangd |
| Assembly | ✅ | ✅ | ✅ | – | – | – | – | – | ❌ | – |

Not parsed (a file yields no symbols and is listed under `skippedPaths: unparsed`): Kotlin, Swift, PHP, Ruby, Dart, Shell, SQL, Lua, R, Objective-C, CSS/SCSS. LSP confirmation with `--lsp smart` on a fixture needs the server named in the last column; `compile_commands.json` is required for C++ and CUDA (and C on the benchmark repository). Calls confirmed by the language server on larger benchmark repositories (both graph and LSP agree, `graph-rate3` briefs): js 22, tsx 2, python 341, java 103, go 114, rust 56, c ❌ (documentAnalysisErrors ×5, noCompileDatabase ×1485), cpp ❌ (documentAnalysisErrors ×114, noCompileDatabase ×5), cuda ❌ noCompileDatabase, csharp ❌ (serverUnanswered ×167, movedSource ×1), scala ❌ (serverUnhealthy ×182), asm ❌ (documentAnalysisErrors ×104, noCompileDatabase ×5).

### Flows

| Flow | Verified (✅ works, ⚠️ limit) |
|---|---|
| build | full (--lsp off) ✅; subtree scan (--scope) ✅; workspace stitching (package.json workspaces) ✅; extend a scoped build (--extend) ✅ |
| refresh / incremental | refresh <result> ✅; query --refresh ✅ |
| query op | overview ✅; search ✅; context ✅; about ✅; files ✅; links ✅; impact ✅; deps ✅; dependents ✅; path ✅; region ✅; order ✅; trace ✅; cycle ✅; community ✅; callers ✅; callees ✅; critical functions ✅; critical points ✅; critical path ✅; top ✅; reach ✅; why ✅; hubs ✅; evidence (no artifact) ✅; bundle (no artifact) ✅; hot (no artifact) ✅; batch --stdin ✅; pagination (--tokens, next.query) ✅ |
| native tools | graphBuild + graphQuery (map, issues, impact, drift ...) ✅ |
| diff | diff --quick ✅; full diff ✅ |
| PR review | merge-base vs head builds + diff ✅ |
| rules / CI | check (exit 1 on violation) ✅; SARIF output ✅; baseline (--write-baseline) ✅; bad rules file refused (exit 2) ✅ |
| capture / runtime | did this file run (V8 coverage) ✅; static load model (reach / why, deferred import) ✅ |
| providers | profiles: cpuprofile (hot files / hot paths) ✅; profiles: heapprofile ⚠️ no samples; bundle (esbuild-metafile) ✅; llvm-cov (hand-written export JSON) ✅; llvm-graphviz CFG/dominance (hand-written Graphviz JSON) ✅; data-flow: path-flows ✅; data-flow: SARIF codeFlows ✅; manifest (enrich --manifest-from, digests) ✅ |
| html viewer | html (standalone page) ✅; live viewer (serve --replay) ✅ |
| wiki | build + lint ✅; agent notes (note/read) ✅ |
| build observability | events ✅; cache stats ✅ |
| preflight | preflight <dir> ✅ |
| JS API | buildGraph/openGraph/query/refreshGraph/openFreshGraph ✅ |
| MCP server | tools/list + query_graph ✅ |

Details: [commands](skills/octocode-graph/references/commands.md) · [query](skills/octocode-graph/references/query.md) · [providers](skills/octocode-graph/references/providers.md) · [rules](skills/octocode-graph/references/rules.md) · [capture](skills/octocode-graph/references/capture.md) · [wiki](skills/octocode-graph/references/wiki.md).

### Not supported / limits

- Assembly: `bl`/`call`/`jmp` link to a label in the file or to a `.globl` label in another file; `.include` links `.s`/`.S`/`.asm` files only (`.inc` is shared with LLVM, PHP and BitBake, so it is not read as assembly); a one-line `label: instr` and `.L` labels do not parse. No language server runs.
- LSP confirmation: C, C++ and CUDA need `compile_commands.json`; C# needs `csharp-ls` (not installed here); Scala's server answered on the fixture but was unhealthy on the benchmark repository.
- Overloads with the same parameter count stay ambiguous for the language server to settle; Python receivers accept n or n+1 arguments.
- Python `__all__` is read from literal `=`/`+=` lists and tuples only (`.extend()`/`.append()` are ignored).
- CommonJS: a barrel `{ ...require("./a") }` re-exports like `export *`; an explicit key always wins over a spread name (literal order is not modeled), and a spread of anything but a literal `require` exports nothing.
- Reflection links only string literals (`Class.forName("a.B")`, `Type.GetType("A.B")`, `Activator.CreateInstance(asm, "A.B")`) that name an in-repo type.
- `llvm-cov`, `llvm-graphviz`, `path-flows` and SARIF were checked with hand-written artifacts (`opt`, `dot` and `llvm-cov` are not installed here); heap capture of a tiny workload recorded no samples.
- Not run: `serve` live builds, `build --lsp all` and `--whole`, `check --since` and `diff --profiles`.

## Trace a change from both directions

Suppose `main` calls `checkout`, which calls `charge`. You want to change billing without missing a consumer. The example uses three TypeScript files. Substitute the paths and symbol IDs returned by your graph.

```text
src/main.ts          src/checkout.ts          src/billing.ts
main()  ───────────▶ checkout()  ───────────▶ charge()
        callees →                 ← callers
```

**Follow the feature from the entry point.** Find the next call, then ask how the entry reaches billing.

```sh
npx octocode-graph query .octocode/first-run 'callees src/main.ts#main'
npx octocode-graph query .octocode/first-run 'region src/main.ts#main src/billing.ts#charge' --json
```

In this example, `region` reports two hops and marks `checkout` as `mustPass`. Follow `nextCall.target` from the entry for a shortest route. Each hop includes source lines and confidence. The other rows show alternative routes when they exist.

**Work back from the change.** Find direct callers of `charge`, then widen the search to dependent files and tests.

```sh
npx octocode-graph query .octocode/first-run 'callers src/billing.ts#charge'
npx octocode-graph query .octocode/first-run 'impact src/billing.ts depth 2 --tests'
npx octocode-graph query .octocode/first-run 'context src/billing.ts --tokens 1024' --json
```

Here `checkout` is the direct caller. `impact` also surfaces `main.ts` two levels away. Read the cited lines, follow any `confirm` requests and run the relevant tests. An unresolved call or a consumer outside the selected scope can leave a gap.

**Check the effect of an edit.** In the demo, change `charge(total)` to `charge(total + 1)` in `src/checkout.ts`. Refresh the saved result and compare it with its predecessor.

```sh
npx octocode-graph refresh .octocode/first-run
npx octocode-graph diff .octocode/first-run --quick --json
```

Refresh retains the previous graph as `previous.json`. The demo still calls the same function from the same line, so the call chain stays intact. Inspect `structure` and `source` separately and check the source diff for the changed amount.

## Start small in a large repository

Choose one subdirectory, then add another when you need to follow an import. Both results keep repository-relative paths.

```sh
npx octocode-graph build . --scope packages/api --max-files 500 --lsp off --out .octocode/api
npx octocode-graph build . --extend .octocode/api --scope packages/core --max-files 1000 --lsp off --out .octocode/api-core
npx octocode-graph query .octocode/api-core 'deps packages/api/src/index.ts' --refresh
npx octocode-graph diff .octocode/api .octocode/api-core
```

Use the workspace root for relationships across packages. Passing a single file limits the build to that file. Repeat `--scope` for disjoint subdirectories. The cap covers all selected graph sources together and stops oversized builds before ingestion. File discovery still runs. Use the explicit result directory for a partial graph.

By default, the native engine resolves calls across the requested scope in one snapshot. `--whole` groups the export into one partition. If a native limit requires separate snapshots, `bindingScope: partitioned` signals partial coverage.

Extension rechecks previous inputs and reuses eligible exports. A broader graph can reveal previously invisible callers. A diff between different selections compares only shared directories. Use identical scopes for change review. [Scope, cache and refresh behavior](skills/octocode-graph/references/build-pipeline.md)

For native `graphBuild` and `graphQuery` commands, `--lean` prints one page
of compact JSON. A simple success uses `data` directly. When `data.columns`
is present, read each `data.rows` array in column order. Short rows omit
trailing fields. Check coverage, exclusions and `next` as usual. Use
`--json` for canonical rows or `--all-pages` separately to join a query.
This option does not change saved-graph MCP tools.

## Query a saved graph

A plain query reads the saved snapshot offline. Add `--refresh` to a base graph query to check current source and resolver inputs first. Batch independent questions through stdin to load the graph once.

```sh
printf '%s\n' 'overview 3' 'critical points 5' 'cycle' |
  npx octocode-graph query .octocode/first-run --stdin --json
```

For large results, run `next.query` (shown as `more:` in text) unchanged against the same result until it disappears. A page can contain edges without rows. `--tokens` sets the budget for each page and keeps individual pieces of evidence intact. [Query syntax and pagination](skills/octocode-graph/references/query.md)

## Did this file run?

`why main.mjs optional.mjs` can find a dynamic import even when a feature flag kept it from running. `reach`, `why` and `hubs` describe the load model. Use `evidence <file>` to check for observations from specific runs.

For a trusted local Node workload, capture a run against a saved build with retained native snapshots. Replace the entry and arguments with your own. This command executes project code with your permissions and environment.

```sh
npx octocode-graph capture .octocode/first-run --out .octocode/checkout --workload checkout -- src/main.mjs --checkout
npx octocode-graph query .octocode/checkout/measured.json 'trace workload:checkout COVERS'
npx octocode-graph query .octocode/checkout/measured.json 'evidence src/optional.mjs'
```

Only `capture` launches the workload. The default records positive V8 file observations. Repeat with a fresh output directory and a different workload name to compare feature flags. For samples, add `--mode cpu` or `--mode heap` before the separator and ask `hot files --cpu` or `hot files --heap`. [Capture limits and artifact handling](skills/octocode-graph/references/capture.md)

For example, given an existing CPU profile from the same revision and build, substitute your revision label, artifact and source file below.

```sh
npx octocode-graph enrich --manifest-from .octocode/first-run/data.json .octocode/manifest.json --revision build-42 --provider cpuprofile profiles/one.cpuprofile --workload checkout --stacks --comparison-key fixture-v1-node26-macos
npx octocode-graph enrich .octocode/first-run/data.json .octocode/manifest.json .octocode/measured.json
npx octocode-graph query .octocode/measured.json 'evidence worker.mjs' --json
npx octocode-graph query .octocode/measured.json 'hot functions 5'
npx octocode-graph query .octocode/measured.json 'hot paths 5 --cpu --workload checkout'
```

In MCP, pass the exact enriched JSON path as `result` to `query_graph` without `refresh`. Check the revision, artifact and scope. A missing sample leaves execution unknown. To analyze changed code, refresh the base run, collect matching artifacts and write a new enriched export. [Interpreting coverage, spans and samples](skills/octocode-graph/references/providers.md)

## Review a pull request

Build the PR’s merge base and head from separate clean source directories with the same scope and options. Start with a quick comparison.

```sh
npx octocode-graph build /path/to/merge-base --out /path/to/review/before --lsp off
npx octocode-graph build /path/to/pr-head --out /path/to/review/after --lsp off
npx octocode-graph diff /path/to/review/before /path/to/review/after --quick --json
```

In MCP, use `diff_graph` with `view: "quick"`. Read `structure` and `source` independently. The same graph can describe two different function bodies. Retained native snapshots under a common workspace can identify content changes. Other checkouts need a source-control diff. Follow `details.arguments` for the full structural comparison, including its ordered `pair` pin (CLI `--pair HASH`). A replaced file requires a fresh review.

To compare CPU recordings, use `diff BEFORE.json AFTER.json --profiles cpu --workload checkout`. Add `--stacks` and a matching `--comparison-key` during CPU or heap capture or import. Only reuse a key if inputs, environment and collector settings match. Keep revisions separate. See [profile comparisons](skills/octocode-graph/references/provider-profiles.md) for repeated runs and missing measurements.

Full diffs default to 4,096 estimated tokens. For tighter windows try `--tokens 1024` and **keep page one**. When fixed metadata would consume over half the budget, later pages set `pagination.continuation` and omit repeated inventory details and zero counters. Merge nested objects into the first page and append each collection in order. Follow `next` unchanged until absent. If `pagination.oversized` appears, the header or one whole witness needs extra room. Restart the pinned comparison without a cursor to change the budget.

The comparison includes recorded signatures, call witnesses, dependency changes, cycles and structural findings. Follow its returned `next` to finish the evidence. Keep the exact Git revisions with the results. Check the source diff and tests before diagnosing a regression. [PR and branch workflow](skills/octocode-graph/references/diff-review.md) · [Diff fields and continuation](skills/octocode-graph/references/diff.md)

## Connect an MCP client

Add this stdio server entry to your MCP client configuration. The client must be able to run Node.js 24.15 or later.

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

If you installed the package locally in a project, you can point `"command"` at `"node"` with `["/absolute/path/to/project/node_modules/@octocodeai/octocode-graph/bin/octocode-graph.mjs", "mcp"]` to avoid `npx` lookup overhead.

Try this prompt with your agent.

> Build a graph of the project at `/absolute/path/to/project`. Find the checkout entry point and trace how it reaches billing. Cite the call sites, list callers and tests that could be affected, and flag anything the graph could not resolve.

The server exposes `build_graph`, `query_graph`, `refresh_graph`, `diff_graph`, `check_graph` and `link_graph`. `query_graph` accepts a saved `result`, the same `query` string as the CLI, and optional `refresh: true`. The [bundled skill](skills/octocode-graph/SKILL.md) supplies the agent workflow and is exported as `@octocodeai/octocode-graph/skill`. `channel` adds the live viewer, chat and wiki for Claude Code.

### Use the same tools from a shell

`octocode-graph tools` lists the saved commands. Each command uses the same input schema and handler as its MCP tool. The bundled `@octocodeai/mcp-to-cli` library generates flags and help in process and calls Graph’s own argument validator. A local query avoids compiling a second schema or loading the viewer. Existing commands such as `build`, `query` and `diff` keep their positional syntax.

Run these from a small project with the package installed. The first two commands show the tool inventory and help. The build saves a run, and the refresh retains its previous snapshot.

```sh
npx octocode-graph tools --json
npx octocode-graph diff_graph --help --json
npx octocode-graph build_graph --path . --lsp off --json
npx octocode-graph query_graph --result . --query 'overview 3' --json
npx octocode-graph refresh_graph --result . --json
npx octocode-graph diff_graph --result . --view quick --json
npx octocode-graph link_graph --result . --action list --json
```

For a known file, start with `query_graph --result . --query 'impact src/pricing.ts depth 2'` to see direct and indirect dependents. Replace the example path with a file in your graph. A saved `refresh_graph` returns the directory in `result`. Its `next` call uses the quick diff. Counts describe changes. Follow `details` for full evidence and check coverage before drawing conclusions about source changes.

With [dependency rules](skills/octocode-graph/references/rules.md) in `.octocode/graph-rules.json`, run `npx octocode-graph check_graph --result . --json`. For two saved runs use `diff_graph --before DIR1 --after DIR2 --view quick --json`. To limit a build, add `--scopes src --max-files 500`. Repeat `--scopes` for disjoint directories. Replace `.` in `--result` with the exact directory from the build when multiple runs exist or the scope is partial.

### Consume results in an agent

Read `outputSchema` from `tools/list` or the command's `--help --json`. All six tools return `structuredContent` alongside readable MCP text. The generated commands print that object directly with `--json`. Keep the process exit status or MCP `isError` with the data.

| Question | Fields to use |
|---|---|
| What did the build cover? | `result`, `files`, `imports`, `calls`, `lsp` and optional `scopes`. Pass `next.tool` as the MCP name and `next.arguments` as its arguments. |
| What should I read next? | Inspect query `scope`, `rows` and `next`. Repeat `next.query` verbatim against the same result for more evidence. |
| What changed? | After refresh, follow the suggested diff. For a quick comparison inspect `structure` and `source` separately. Use `details.arguments` to expand the pinned pair. |
| Did a rule fail? | Keep `failed` and `violations` even on failure. For paged checks, diffs and link lists, replay `next.tool` with `next.arguments` until absent. |

Generated commands exit 0 on success, 1 for a tool failure or broken rule, and 2 for CLI usage or schema errors. A tool that fails before producing an answer returns `ok: false` with `error`. CLI usage errors go to stderr. The `format` tool argument selects a text rendering where supported. It is independent of the CLI's `--json` switch.

### Native commands

Use the CLI for `graphBuild` and `graphQuery`.

```sh
npx octocode-graph schema graphQuery --view variants
npx octocode-graph graphBuild '{"queries":[{"path":"."}]}' --json
npx octocode-graph graphQuery '{"queries":[{"path":".","operation":"cycles"}]}' --all-pages
```

`--all-pages` reconstructs every native response page and evidence fragment, checking stated counts. [Native build and query workflow](skills/octocode-graph/references/build-and-read.md)

### Repeat graph calls in one process

Run `npx octocode-graph session` from the workspace. Send one JSON request per line on stdin. The default engine stays warm between requests. For example, send these two lines in order.

```jsonl
{"tool":"graphBuild","input":{"queries":[{"path":"."}]}}
{"tool":"graphQuery","input":{"queries":[{"path":".","operation":"stats"}]}}
```

Read one JSON response per nonblank line. Send the returned `next.tool` and `next.input` to continue a page. A malformed request returns an error for that line. Keep each input line within 16 MiB and close stdin to end the session.

## Use the JavaScript API

```js
import { buildGraph, openGraph, openFreshGraph, refreshGraph } from '@octocodeai/octocode-graph';

const { out } = await buildGraph('.', { lsp: 'smart' });
const graph = openGraph(out);
const answer = graph.query('overview');
const first = answer.rows[0];
if (first) console.log(graph.query(first.query).summary);
// Pass each answer.next.query to graph.query until no continuation remains.
await refreshGraph(out);
const current = await openFreshGraph(out);
const changes = current.diffFrom(`${out}/previous.json`);
```

The package also exports `startMcp` and the native `graphBuild` and `graphQuery` functions, which preserve their native request and response formats. Import `runGraphCli` from `@octocodeai/octocode-graph/cli`. [Saved-query surfaces](skills/octocode-graph/references/query-surfaces.md)

## More workflows

| Task | Command and guide |
|---|---|
| Check dependencies in CI | `check <result> --rules <rules-file> --format sarif` · [rules](skills/octocode-graph/references/rules.md) |
| Inspect docs and code links | `query <result> 'links --unresolved'` · [links](skills/octocode-graph/references/links.md) |
| Build or annotate a code wiki | `wiki build <result>` · [wiki](skills/octocode-graph/references/wiki.md) |
| Inspect a build or its cache | `events <result>` and `cache stats` · [pipeline](skills/octocode-graph/references/build-pipeline.md) |
| Read or share saved artifacts | [Saved result files](skills/octocode-graph/output.md) |

## Develop

```sh
yarn workspace @octocodeai/octocode-graph verify
cd packages/octocode-graph
npm pack
```

Verification builds the package and checks TypeScript, formatting, lint, the skill and package tests. Packing builds the distributable CLI, ESM entry points, declarations and portable skill. `yarn docs:check` runs marked skill examples against an isolated graph and follows their continuations. Separate integration checks cover native builds, providers and live viewers.

[Architecture and implementation boundaries](ARCHITECTURE.md)
