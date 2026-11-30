# MCP and CLI reference

Run the package from the workspace where you want to save captures. The executable starts a stdio MCP server by default. Use `/cli` for typed commands or `/raw` for the underlying command-line syntax. The examples use the installed executable. With npm, replace `octocode-browser-tools` with `npx -y @octocodeai/octocode-browser-tools`. [Requirements and MCP setup](../README.md#quick-start)

## MCP flags

| Argument | Effect |
|---|---|
| `--mcp --preset slim` | Expose 4 tools (`open`, `cleanup`, `run`, `query`) for launching Chrome, running plans, and reading saved results. |
| `--mcp --preset research` | Expose the 8 default tools, adding `tabs`, `cdp`, `protocol`, and `schema`. |
| `--mcp --preset full` | Expose the 9 core MCP tools, adding `check` (29 DevTools recipes, including `dev-check`). |
| `--tools <names>` | Add individual tools or specialist groups to the selected preset. Separate names with commas. |

The groups are `capture` (`check`), `flows` (`flow`), `data` (`session`, `script`), and `devtools` (`proxy`, `helper`, `skill`). For example, `--mcp --preset research --tools capture,flows` keeps the default tools and adds capture recipes plus reusable flows. See the [complete tool list](../README.md#tools-and-presets).

## Choose the input

| You need | Use |
|---|---|
| A command, plan step, or recipe’s fields | `schema` with `command` and optionally `operation` or `recipe`. The MCP schema lists commands in its active preset. |
| A sequence of page actions and observations | `run` with a `plan` and optional `connection`. Use a `snapshot` or `screenshot` step for captures in every MCP preset. [Plan examples](browser-execution.md) |
| A domain or method available in your Chrome | `protocol` to inspect the live schema, then `cdp` with the method and its parameters. [CDP routing](cdp-protocol.md) |
| A particular tab | Set `connection.target` to the ID from `open` or `tabs`. For a named tab group, use `group` and `groupIndex` in the connection. [Tab selection](tabs-and-policy.md) |
| A reusable plan | Add `--tools flows`, then use `flow` to list, inspect, save, or run a plan. [Flows](flows.md) |

```sh
octocode-browser-tools /cli schema --command run --operation extract --json
octocode-browser-tools /cli schema --command check --recipe page-snapshot --json
octocode-browser-tools /cli skill --topic browser-execution --json
```

For `/cli run --input plan.json --json`, put the **whole tool input** in the file. This plan reads the current page’s main headings. Start a browser with `open` first. Add a connection when you need to select a particular session or tab.

```json chrome=run
{"plan":{"steps":[{"op":"extract","selector":"h1","fields":["text"]}]}}
```

Use `--input -` to read the same JSON from stdin. For `/raw run --plan`, the file contains only the inner plan. To validate that plan without launching Chrome, use `/raw run --plan <file> --dry-run`.

## Read the result

MCP places the successful reply in `structuredContent` and its text block. The typed CLI exposes `structuredContent` with `--json`. Read `data` or `snapshot` for inline results, `files` for captures, and `evidence` for the manifest. `query` reads saved files in two modes: rows (`cursor`, `limit`, `where`, `select`; format `json` or `jsonl`) and window (`offset`, `length`; format `text`, `json` or `binary`). A call never mixes the two. The typed CLI also keeps `artifact` as the window reader. Use strings for integer filters outside JavaScript’s safe integer range. [Evidence files](evidence-files.md)

Each continuation contains `{tool, query}`. In MCP call that tool with `query` as its arguments. In the CLI, save the query to a file and pass it with `--input` from the same workspace. Follow the returned continuations to read remaining rows, artifacts, or logs.

An MCP failure sets `isError`. The text block gives the cause in `summary` and a `next` call when more evidence is available. A cancelled action may already have changed the page. Inspect the result before retrying. [Recovery](recovery.md#bounded-retry)
