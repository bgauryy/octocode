# Code graph

Find what calls what, what a change affects, how two files connect, cycles, hotspots and critical code, and what a
change did to the structure. The graph comes from the Octocode engine; answers cite `path:line`.

## Turn it on

The graph tools ship in the `@octocodeai/octocode-graph` package, which needs Node 24.15 or later. From the project to
inspect, install it with `npm install --save-dev @octocodeai/octocode-graph` and run the commands below with `npx`.
Without installing, replace `npx octocode-graph` with `npx -y @octocodeai/octocode-graph`.

For an agent, add one stdio MCP server that runs `octocode-graph mcp`
([server entry](../packages/octocode-graph/README.md#connect-an-mcp-client)). It serves the saved-graph tools
(`build_graph`, `query_graph`, `refresh_graph`, `diff_graph`, `check_graph`, `link_graph`). The engine's
`graphBuild` and `graphQuery` are graph CLI commands only. `octocode-graph channel` adds the live viewer for Claude Code.

Run `octocode-graph tools` to discover the same six commands locally. Use
`octocode-graph query_graph --help --json` to inspect a command's flags, examples and result schema.
The generated commands print the MCP `structuredContent` object with `--json`. Save the `result`
from `build_graph` for later calls. [Shell and agent workflows](../packages/octocode-graph/README.md#use-the-same-tools-from-a-shell)

Saved graphs go under `.octocode/octocode-graph/` in the project. Engine snapshots live under `.octocode/graph/`
by default ([change the location](CONFIGURATION.md#all-settings-and-defaults)).

## Build once, ask many times

```bash
npx octocode-graph build .                               # a stitched graph of every package; prints its result directory as "out"
npx octocode-graph query . "search parseArgs"            # find a name you partly know
npx octocode-graph query . "about src/config.ts"         # metrics, community, dependencies and dependents
npx octocode-graph query . "impact src/config.ts depth 2" # what a change can affect
npx octocode-graph refresh .                             # after edits: only changed packages rebuild
npx octocode-graph diff .                                # what that refresh changed in the structure
```

The build checks selected calls with the language server (`--lsp smart`); `--lsp all` checks every function, method
and constructor, and `--lsp off` skips the language server. `query .` answers from the newest saved graph of the
directory. Add `--refresh` to check the current source inventory and native snapshot identities before answering,
including added files and edits with preserved timestamps. Plain queries work offline and disclose that freshness
is unverified; their modification-time warnings alone cannot establish that a graph is current. Several questions answer from one load with `--stdin`. Queries can be
written naturally (`callers of x`, `top pr`, a typo): the answer says how it was read.

Saved answers use a delivery budget (default: about 4096 tokens). Run every `next.query` (`more:` in text)
unchanged against the same result to retrieve the remaining rows and evidence. A whole value too large for the
budget is kept and marked oversized; a graph change refuses the old cursor.

| Question | Query |
|---|---|
| Who calls this function? | `callers <name>`, then the `confirm` lspSearch call it returns for a complete list |
| What depends on this file, or what does it use? | `dependents <file>`, `deps <file>`, `impact <file>` |
| How does A reach B? Does the CLI bypass the service layer? | `path <a> <b>`, `path <a> <b> --avoid <dir>` |
| Where are the cycles, and what moves together? | `cycle <file>`, `order <file>` |
| What is critical? | `critical functions`, `critical points`, `critical path <file> --up`, `top pagerank` |
| What can take part in this flow? | `region <entry> <outcome>` |
| What did a change do? | `octocode-graph diff <before> <after>` |
| Which docs and configs name this file, and what do they name that no longer exists? | `about <file>` (documented by), `links --unresolved`, `links --stale` |

## Docs, configs and agent links

A build reads the Markdown files and manifests under its root: doc links, backticked paths, `path:line` citations,
placed symbol names, and the files `package.json`, `Cargo.toml` and `tsconfig` fields name become links with their
line. What names no single target is kept with its reason and candidates. An agent settles one with
`octocode-graph link <result-dir> add '<json>'`: the link is stored only when its quotes are at their lines, and every build
checks them again. [Links](../packages/octocode-graph/skills/octocode-graph/references/links.md)

## One scope, from the engine

For a single directory, or the engine's own detectors (unused exports, boundary violations, cochange, drift):

```bash
npx octocode-graph graphBuild '{"queries":[{"path":"src"}]}'
npx octocode-graph graphQuery '{"queries":[{"operation":"issues","path":"src"}]}'
```

Use the build's `path` in every query, or pass its `graph` value to pin that snapshot. Run
`octocode-graph schema graphQuery --view variants` for every operation.

## Read the answer

Edges are syntax evidence, confirmed by the language server where it was asked: before a claim, open the cited
lines (`localFetch`) and check an uncertain binding with `lspSearch`. Impact lists what a change can affect; tests
or execution establish breakage. [All user guides](README.md) · [Graph skill](../packages/octocode-graph/skills/octocode-graph/SKILL.md) · [Local code tools](OCTOCODE_TOOLS.md#local-code-tools-reference) · [Autonomous research](OCTOCODE_ORCHESTRATION.md)
