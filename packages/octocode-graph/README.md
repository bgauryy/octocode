# Octocode graph

**Build a local code graph once; query callers, impact, dependency paths, cycles and PR diffs offline from CLI, MCP, JS or a browser viewer.**

[Install](#install) · [Quick start](#start-with-a-repository) · [How graph creation works](#how-graph-creation-works) · [Progress](#live-progress-cli-and-mcp) · [Query](#query-the-graph) · [Languages](#languages-and-grammars) · [MCP](#connect-an-mcp-client) · [Benchmark](#benchmark-against-graphify)

---

## Install

Requires **Node.js 24.15+**. Uses `@octocodeai/octocode-mcp` for its native Rust engine. Syntax-only builds (`--lsp off`) need no language server or API key.

```sh
npm install --save-dev @octocodeai/octocode-graph
npx octocode-graph preflight --json
```

Without installing, replace `npx octocode-graph` with `npx -y @octocodeai/octocode-graph`.

<details>
<summary>Install from a local Octocode monorepo checkout</summary>

```sh
yarn install --immutable
yarn workspace @octocodeai/mcp-to-cli build
yarn workspace @octocodeai/config build:dev
cd packages/octocode-graph && npm pack
```

Or run `node packages/octocode-graph/bin/octocode-graph.mjs` directly from the monorepo checkout.

</details>

## Start with a repository

```sh
# 1. Build (fast syntax pass; omit --lsp off for default smart LSP confirmation)
npx octocode-graph build . --lsp off --out .octocode/first-run

# 2. Orient & inspect
npx octocode-graph query .octocode/first-run 'overview 3'
npx octocode-graph query .octocode/first-run 'impact src/billing.ts depth 2 --tests'

# 3. After edits: incremental refresh + quick diff
npx octocode-graph refresh .octocode/first-run
npx octocode-graph diff .octocode/first-run --quick --json
```

Explore visually with `npx octocode-graph serve --replay .octocode/first-run` or export a standalone page with `npx octocode-graph html .octocode/first-run .octocode/graph.html`.

## How graph creation works

```mermaid
flowchart LR
  Src["Repository\n(--scope, --max-depth, --prod)"] --> List["1. List\nstructureSearch"]
  List --> Plan["2. Plan\nwhole or parallel chunks"]
  Plan --> Ingest["3. Ingest\nnative graphBuild + cache"]
  Ingest --> Stitch["4. Stitch\ncross-chunk edges -> stitched.json"]
  Stitch --> Finish["5. LSP + Verify + Metrics\n-> data.json + brief.txt"]
  Finish --> Query["6. Query / Diff / Check\nCLI · MCP · JS · Viewer"]
```

One native Rust engine parses every file (Tree-sitter / oxc), resolves imports/calls, and caches unchanged chunks by content digest under `OCTOCODE_HOME/graph-cache`.

### Large repositories: fragments, depth, prod and partials

| Strategy | CLI flag | MCP (`build_graph`) | When to use | Coverage disclosure |
|---|---|---|---|---|
| **Whole snapshot** *(default)* | *(none)* (`--whole` for 1 export group) | *(default)* / `whole: true` | Single- and multi-package repositories (including Cargo workspaces); full cross-package binding in one snapshot | `bindingScope: "repository"` |
| **Fragments (subtrees)** | `--scope packages/api` *(repeatable)* | `scopes: ["packages/api"]` | Known packages in a huge monorepo; grow later with `--extend <prior-out> --scope <next>` | `isPartial: true`, `selectedScopes` |
| **Depth cap** | `--max-depth 3` | `maxDepth: 3` | Unfamiliar huge repositories (`1` = root files, `2` = 1 subdir deep). *Note:* Java/Scala deep package paths (`src/main/java/...`) prefer `--scope` or higher depth | `isPartial: true`, `maxDepthLimited` |
| **Prod-only preset** | `--prod` | `prod: true` | Architectural maps without tests, benches or fixtures (matches Rust `test_paths.rs`) | `isPartial: true`, `testsExcluded` |
| **Parallel partitions** | `--partitioned` | `partitioned: true` | Opt-in parallel per-package snapshots for fast warm incremental rebuilds | `isPartial: true`, `bindingScopePartitioned` |
| **Inventory guardrail** | `--max-files 1000` | `maxFiles: 1000` | Fail fast before ingest if selection is too large | Refuses before ingest |

> **Partial honesty:** Every partial build (`--scope`, `--max-depth`, `--prod`, `--partitioned`, or `scopeTooBroad` auto-split) sets `isPartial: true` and `partialReasons` in `data.json`, `brief.txt`, and every query `scope`. Scoped and depth-limited fragments **never** overwrite the default project graph — pass their explicit `result` directory to `query`, `refresh` or `diff`.

## Live progress (CLI and MCP)

- **CLI:** Pass `--progress` on `build` or `refresh` for live stderr phase/chunk updates, or inspect `events.jsonl` with `octocode-graph events <result>`.
- **MCP protocol (`notifications/progress`):** When an MCP client includes `_meta.progressToken` in a `tools/call` request for `build_graph`, `refresh_graph`, or `query_graph` (`refresh: true`), the server streams standard `notifications/progress` frames (`progress: 0..100`, `total: 100`, phase/chunk `message`), throttled so stdio is never flooded. Clients that omit `progressToken` receive zero progress notifications.
- **Mid-run checkpoint:** Once stitching finishes, the pipeline writes `stitched.json` before LSP/verification finishes. Queries against `<result>` already answer from `stitched.json` (labeled `lspStatus: "pending"`) until `data.json` atomically replaces it.

## Query the graph

A plain query runs offline on `data.json`. Add `--refresh` (MCP `refresh: true`) to incrementally update changed chunks first. Batch queries over `--stdin` to load the graph once.

| Goal | Query | Key flags / notes |
|---|---|---|
| Orient in an unfamiliar repository | `overview 5` → `community <id>` | Ranked file clusters and leading hubs |
| Find files or symbols | `search billing --symbols` | `--files`, `--kind`, `--lang`, `--role`, `--exported`, `--param`, `--returns` |
| Pick a target before fetching signatures | `search billing --discovery` | Follow a row's `detail` for that match or use `--discovery --all` to page all candidates |
| Inspect one target | `about src/billing.ts#charge` | Metrics, community, direct deps/callers |
| Agent context pack | `context src/billing.ts --tokens 1024` | Personalized PageRank neighborhood within token budget |
| Trace forward / routes | `callees <sym>` · `region <a> <b>` · `path <a> <b>` | `region` marks `mustPass` bottlenecks; `--all`, `--hops` |
| Affected files / callers | `callers <sym>` · `impact src/billing.ts depth 2` | Add `--tests`, `--imports`, `--runtime`, `--eager`, `--count`, `--group dir` |
| Cycles & bottlenecks | `cycle` · `critical points 5` · `critical path` | Structural cut points and dependency loops |
| Load model vs runtime | `reach <entry> --eager` · `why <a> <b>` · `evidence <file>` | `evidence` / `hot paths` use `capture` or `enrich` exports |

**Pagination & verification:** Large answers page whole evidence under `--tokens N` (default `4096`). Replay `next.query` (`more:` in text) unchanged until absent. Never claim zero callers from a partial graph — follow `next.confirm` (`lspSearch`) or `next.read` (`localFetch`) to verify in source.

```sh
printf '%s\n' 'overview 3' 'critical points 5' 'cycle' |
  npx octocode-graph query .octocode/first-run --stdin --json
```

## Languages and grammars

Graph coverage depends on the installed binary. The standard configuration includes 9 native search grammars and component scripts. The all-grammar build includes 17 search grammars and graph-only providers for Vue, Svelte and SQL. Check `grammarCapabilities` in `octocode-mcp schema --view full --json` and the [build matrix](../octocode-native/docs/engine/SUPPORTED_LANGUAGES_AND_FEATURES.md).

| Grammar | Symbols, Imports, Calls | Re-exports | Inherits | Overloads | Dynamic load | LSP server (`--lsp smart`) |
|---|---|---|---|---|---|---|
| TypeScript / TSX | ✅ | ✅ | ✅ | TS ✅ | ✅ | `typescript-language-server` |
| JavaScript (ESM / CJS) | ✅ | ✅ | ✅ | – | ✅ | `typescript-language-server` |
| Python | ✅ | ✅ | ✅ | ✅ | ✅ | `basedpyright-langserver` |
| Go | ✅ | – | ✅ | – | – | `gopls` |
| Rust | ✅ | ✅ | ✅ | – | – | `rust-analyzer` |
| Java | ✅ | – | ✅ | ✅ | ✅ | `jdtls` |
| C / C++ / CUDA | ✅ | – | C++ ✅ | C++ ✅ | – | `clangd` *(needs `compile_commands.json`)* |
| C# | ✅ | – | ✅ | ✅ | ✅ | `csharp-ls` |
| Scala | ✅ | – | ✅ | ✅ | – | `metals` |
| Assembly (`.s`/`.S`/`.asm`) | ✅ | – | – | – | – | – *(syntax only)* |
| Bash, PHP, PowerShell (optional) | Direct calls and literal relative loads | – | – | – | – | – |
| Kotlin (optional) | Direct calls and explicit qualified imports | – | – | – | – | – |
| Vue and Svelte | One inline JS/TS script, original file locations | – | – | – | – | – |
| SQL (optional) | Table and view declarations | – | – | – | – | – |

Dynamic loads, component templates and SQL execution are outside these static checks. The SQL extractor records unambiguous local view reads as syntax facts. They are not caller links. Unsupported graph inputs include Swift, Ruby, Dart, Terraform/HCL, Lua, R, Objective-C and CSS/SCSS.

## Connect an MCP client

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

**Six saved-graph MCP tools** (all return `structuredContent` matching CLI `--json` and `outputSchema`):

| Tool | Purpose |
|---|---|
| `build_graph` | Build full, scoped (`scopes`/`extend`), depth-capped (`maxDepth`), `--prod`, or `partitioned` graph; streams `notifications/progress` when `_meta.progressToken` is sent |
| `query_graph` | Run any query on `result` (optional `refresh: true`); returns `scope` (`isPartial`, `partialReasons`, `scopes`, `maxDepth`, `prod`, `bindingScope`) and `next` |
| `refresh_graph` | Incrementally rebuild changed chunks; retains `previous.json` for `diff_graph`; streams `notifications/progress` |
| `diff_graph` | Start with `view: "quick"` (`structure` vs `source`), then follow `details` for paged full diff or `--profiles cpu\|heap` |
| `check_graph` | Enforce `.octocode/graph-rules.json` (forbidden/allowed/required/circular, baselines, `--since <rev>`, SARIF) |
| `link_graph` | Add/list/review/remove verified doc/config/concept links with quoted anchors |

### Use the same tools from a shell

Use `octocode-graph tools --json` to run the exact same six tools from a shell, `octocode-graph session` for warm JSONL native calls (`graphBuild`/`graphQuery`), or `octocode-graph channel` for the Claude Code live viewer + wiki. Agent instructions ship in [SKILL.md](skills/octocode-graph/SKILL.md) (`@octocodeai/octocode-graph/skill`).

## JavaScript API

```js
import { buildGraph, openGraph, openFreshGraph, refreshGraph } from '@octocodeai/octocode-graph';

const { out } = await buildGraph('.', { prod: true, maxDepth: 4, lsp: 'off' });
const graph = openGraph(out);
const overview = graph.query('overview 3');
await refreshGraph(out);
const changes = (await openFreshGraph(out)).diffFrom(`${out}/previous.json`);
```

## Benchmark against Graphify

On 1,228 directed calls identified from TypeScript, Go and Python source, the local all-grammar build recovered **1,228**, up from **1,224**. Graphify 0.9.137 recovered **1,217**. Octocode Graph answered 54 of 54 selected CLI questions and Graphify answered 46.

Graphify finished 34 of 36 clean builds faster. Median build times were 11.54 s for Octocode and 3.84 s for Graphify on a busy development machine. Median fresh CLI queries took 135 ms and 127 ms respectively. Both tools ran without language servers or model calls.

On five FastAPI questions, warm MCP search took a median 13.36 ms. Opt-in `search <question> --discovery` took 2.37 ms and returned a compact lead or exact choices. Use `rows[].detail` for one declaration or `next.full` for the complete search.

[Before and after, data and limits](../octocode-benchmark/results/graphify/rfc/README.md) · [Original benchmark](docs/benchmarks.md)

## References & develop

- **Guides:** [Commands](skills/octocode-graph/references/commands.md) · [Pipeline & cache](skills/octocode-graph/references/build-pipeline.md) · [Query syntax](skills/octocode-graph/references/query.md) · [Diff & PR review](skills/octocode-graph/references/diff-review.md) · [CI rules](skills/octocode-graph/references/rules.md) · [Capture](skills/octocode-graph/references/capture.md) · [Providers](skills/octocode-graph/references/providers.md) · [Links](skills/octocode-graph/references/links.md) · [Wiki](skills/octocode-graph/references/wiki.md) · [Saved artifacts](skills/octocode-graph/output.md) · [Architecture](ARCHITECTURE.md)
- **Verify locally:** `yarn workspace @octocodeai/octocode-graph verify` (build, typecheck, format, lint, executable doc examples, tests).
