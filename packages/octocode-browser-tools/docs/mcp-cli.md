# MCP and CLI reference

Run the package from the workspace where you want to save captures. The executable starts a stdio MCP server by default (`--mcp`) and exposes all 15 unified tools (`open`, `tabs`, `wait`, `run`, `flow`, `check`, `cdp`, `protocol`, `schema`, `query`, `session`, `proxy`, `script`, `helper`, `cleanup`) on both MCP and `/cli`. Use `/raw` only for internal engine subcommands. With npm, replace `octocode-browser-tools` with `npx -y @octocodeai/octocode-browser-tools`. [Requirements and MCP setup](../README.md#quick-start) · [Unified 15-tool surface](../README.md#unified-15-tool-surface)

## Choose the input

| You need | Use |
|---|---|
| A command, plan step, recipe’s fields, or an operating guide | `schema` with `command` (plus `operation` or `recipe`), or `topic` (`operating` indexes all 19 guides). |
| A timer pause or in-browser condition | `wait` with `ms` (standalone timer or post-condition pause) and/or `selector`, `role`+`name`, `ref`, `text`, `value`, `url`, `expression`, `loadState`. |
| A sequence of page actions and observations | `run` with a `plan` and optional `connection`. [Plan examples](browser-execution.md) |
| A domain or method available in your Chrome | `protocol` to inspect the live schema, then `cdp` with the method and its parameters. [CDP routing](cdp-protocol.md) |
| A particular tab or group | Set `connection.target` to the ID from `open` or `tabs`. For a named tab group, use `group` and `groupIndex` in the connection. [Tab selection](tabs-and-policy.md) |
| A reusable plan | `flow` (`list`, `show`, `run`, or `save`). [Flows](flows.md) |

```sh
octocode-browser-tools /cli schema --command run --operation extract --json
octocode-browser-tools /cli schema --command check --recipe page-snapshot --json
octocode-browser-tools /cli schema --topic browser-execution --json
octocode-browser-tools /cli wait --ms 250 --json
```

For `/cli run --input plan.json --json`, put the **whole tool input** in the file. This plan reads the current page’s main headings. Start a browser with `open` first. Add a connection when you need to select a particular session or tab.

```json chrome=run
{"plan":{"steps":[{"op":"extract","selector":"h1","fields":["text"]}]}}
```

Use `--input -` to read the same JSON from stdin. For `/raw run --plan`, the file contains only the inner plan. To validate that plan without launching Chrome, use `/raw run --plan <file> --dry-run`.

## Read the result

MCP places the successful reply in `structuredContent` and its text block. The typed CLI exposes `structuredContent` with `--json`. Read `data` or `snapshot` for inline results, `files` for captures, and `evidence` for the manifest. `query` reads saved files in two modes: rows (`cursor`, `limit`, `where`, `select`; format `json` or `jsonl`) and window (`offset`, `length`; format `text`, `json` or `binary`). A call never mixes the two. Use strings for integer filters outside JavaScript’s safe integer range. [Evidence files](evidence-files.md)

Each continuation contains `{tool, query}`. In MCP call that tool with `query` as its arguments. In the CLI, save the query to a file and pass it with `--input` from the same workspace. Follow the returned continuations to read remaining rows, artifacts, or logs.

An MCP failure sets `isError`. The text block gives the cause in `summary` and a `next` call when more evidence is available. A cancelled action could already have changed the page. Inspect the result before retrying. [Recovery](recovery.md#bounded-retry)
