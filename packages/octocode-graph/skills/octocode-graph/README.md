# Octocode Graph

Answer structural questions about a repository from a built graph: who calls a function, what a change can affect, how two files connect, import cycles, what an entry point loads at startup, and what a pull request changed in the structure. The agent builds a graph once, asks many focused questions of it, and then reads the cited source before it makes any claim. It can also check dependency rules for CI.

Graph rankings and counts are measurements, not citations; the agent reports the coverage gaps that limit each answer next to the answer.

The agent follows [SKILL.md](SKILL.md). This page covers setup, configuration, what you get and where it is saved.

## When to use it

- "Where should I start reading this package?"
- "Which callers and tests should I check before changing this function?"
- "Show every import cycle in this package."
- "Which files does this entry point load at startup, and why?"
- "Compare the graph before and after this PR."
- "Fail CI when `ui` imports from `db`."

For a spelling or literal text, use plain text search, not the graph. For one symbol's users, the agent confirms with `lspSearch`. When installed, use `octocode-research` for reading how code works and why it changed, and `octocode-pr-review` for a PR verdict.

## Install

This skill ships inside the `@octocodeai/octocode-graph` package, not with `octocode-mcp skill install`. Get it from the package, as the [package README](https://github.com/bgauryy/octocode/blob/main/packages/octocode-graph/README.md) describes:

```sh
npm install --save-dev @octocodeai/octocode-graph     # from the project to inspect (Node 24.15 or later)
npx octocode-graph build . --out .octocode/first-run   # or, without installing: npx -y @octocodeai/octocode-graph <command>
```

The package ships its `skills/` folder, and exports the bundled skill as `@octocodeai/octocode-graph/skill`. Copy or link that folder into your agent host's skills folder. In the Octocode source checkout, run `node packages/octocode-graph/bin/octocode-graph.mjs <command>`.

More: [skills overview](https://github.com/bgauryy/octocode/blob/main/skills/README.md) and [CLI guide](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_CLI.md).

### Connect an MCP client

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

The server exposes `build_graph`, `query_graph`, `refresh_graph`, `diff_graph`, `check_graph` and `link_graph`. `octocode-graph channel` adds the live viewer, chat and wiki for Claude Code. The native `graphBuild` and `graphQuery` run through the graph CLI only.

## Requirements

| Need | Required | Notes |
|---|---|---|
| Node.js 24.15 or later | Yes | Package `engines`. |
| `@octocodeai/octocode-graph` | Yes | Installed, or run with `npx -y`. It includes the native engine through the `octocode-mcp` dependency. |
| Language servers | No | `--lsp smart` (default) and `--lsp all` confirm calls through available servers; `--lsp off` builds from syntax only. `preflight` reports what can run. |
| Source reader (`localFetch` or similar) | For claims | The agent reads returned locations before citing. |
| GitHub sign-in | No | Not used by the graph; see [authentication](https://github.com/bgauryy/octocode/blob/main/docs/AUTHENTICATION.md) for other Octocode tools. |

## Configuration

The skill has no API keys. Its settings are build and query flags and a few environment variables.

| Setting | What it does | Default |
|---|---|---|
| `build --out <dir>` | Where the saved result goes. | New folder under `.octocode/octocode-graph/` in the working directory |
| `build --lsp smart\|all\|off` | Language-server confirmation: selected calls, every callable declaration, or none. | `smart` |
| `build --whole` | One export partition, same binding scope. | Off |
| `build --jobs N`, `--ingest-jobs N`, `--exclude a,b` | Parallelism and excluded paths. | Not set |
| `build --no-cache`, `--explain-cache`, `--progress` | Bypass the shared cache, print each chunk as hit or miss, print phase lines. | Off |
| `query --refresh` | Checks current source before answering. A plain query is an offline snapshot answer with unverified freshness. | Off |
| `query --stdin` | Several questions, one per line, from one load. | Off |
| `query --runtime`, `--eager` | Drop `import type` edges; startup only. | Off |
| `--tokens N` (with `context`) | Token budget of a ranked neighbourhood. | About 4096-token delivery budget for saved answers |
| `OCTOCODE_HOME` | Home folder holding `graph-cache/` (shared chunk, LSP and package cache) and `graph-registry/` (one file per saved result). | `~/.octocode` |
| `OCTOCODE_CLI` | Path or command of the `octocode-mcp` engine the package runs, instead of its bundled one. | The native binary of the package's `octocode-mcp` dependency |
| `GRAPH_VIEW_NO_OPEN` | Set to `1` to skip opening the browser when the viewer starts. | Opens the browser |

Engine snapshots live under `.octocode/graph/` by default; change the location through Octocode [configuration](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md#all-settings-reference). Settings live in the process environment or your MCP client's `env` block; the home `.env` is `~/.octocode/.env`, or `$OCTOCODE_HOME/.env`. Check one with `npx -y @octocodeai/octocode-mcp config check KEY`.

## What you get

The answer gives the result, the source or witness locations that support it (`path:line`), and the coverage gaps that limit it. A saved graph's `bindingScope` field shows whether one shared snapshot was used or `partitioned`, which makes cross-package completeness partial. Answers that are too large return a `next.query` (`more:` in text) to run unchanged until it is absent.

### Where files go

| Path | Contents |
|---|---|
| `<project>/.octocode/octocode-graph/<run>/` or your `--out` | The saved result: `brief.txt` (read first), `data.json`, `previous.json` (the graph the last refresh replaced), `events.jsonl`, `chunks/`, and an optional `model.json`. |
| `<OCTOCODE_HOME or ~/.octocode>/graph-cache/` | Shared cache of chunk results, LSP answers and package closures. |
| `<OCTOCODE_HOME or ~/.octocode>/graph-registry/` | Registry that lets `query <root>` find a result wherever `--out` put it. |

To share a result, run `octocode-graph html <saved-run> <new.html>` for a standalone page, or `octocode-graph serve --replay <saved-run>` for the live viewer.

## Scripts

The skill ships no scripts; it drives the `octocode-graph` CLI. Each command takes `--help`.

| Command | Purpose |
|---|---|
| `build`, `refresh` | Build a saved graph; update it after edits, keeping `previous.json`. |
| `query` | Ask a saved graph: `overview`, `search`, `about`, `context`, `callers`, `impact`, `path`, `cycle`, `critical`, `top` and more. |
| `diff` | Compare two saved graphs, or a refresh with the graph it replaced. |
| `check` | Check dependency rules for CI: baseline, SARIF, `--since <rev>`. |
| `graphBuild`, `graphQuery`, `schema` | Native engine commands, including detectors such as `issues`, `cochange` and `drift`. |
| `serve`, `html`, `render` | Live viewer, standalone HTML export, and writing `brief.txt`. |
| `capture` | [Run a trusted Node entry](references/capture.md) with explicit authorization and save a separate measured graph. |
| `enrich`, `locate`, `link`, `wiki` | Add provider evidence, map minified positions, record file links, build the code wiki. |
| `preflight`, `cache`, `events` | Report what can run, show or prune the cache, summarize a run. |
| `mcp`, `channel`, `reply` | MCP server, Claude Code channel, and answering viewer requests. |

## Troubleshooting

| You see | Fix |
|---|---|
| No graph exists | Run the build suggestion the query returns, for example `octocode-graph build . --out .octocode/graph-review`. |
| `bindingScope` is `partitioned` | A native size limit split the snapshots. Cross-package results are partial; build a narrower scope. |
| A `scopeTooBroad` refusal | The build splits the scope and marks coverage partial. |
| `callers` is `isPartial` (`callersNotProbed`) | Run its `confirm` call (`lspSearch callers`) before claiming every caller. |
| An empty result | Scope, incomplete probes and unresolved bindings limit what it proves. Check coverage in `brief.txt`. |
| A cursor is refused | The graph changed; rerun the query. |
| Features missing | Run `octocode-graph preflight --json` to see what can run and how to enable the rest. |

More: [evidence and limits](references/evidence.md) and [commands](references/commands.md).

## Learn more

- [SKILL.md](SKILL.md): the steps the agent follows.
- [output.md](output.md): saved files and coverage lines.
- [query](references/query.md), [commands](references/commands.md), [diff review](references/diff-review.md), [rules](references/rules.md), [CI rules](references/rules-ci.md), [providers](references/providers.md).
- [Octocode graph](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_GRAPH.md), [package README](https://github.com/bgauryy/octocode/blob/main/packages/octocode-graph/README.md), [Octocode documentation](https://github.com/bgauryy/octocode/blob/main/docs/README.md), [tools](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_TOOLS.md), [storage and limits](https://github.com/bgauryy/octocode/blob/main/docs/STORAGE_AND_LIMITS.md).
