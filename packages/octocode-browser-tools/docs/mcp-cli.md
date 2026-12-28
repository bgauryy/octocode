# MCP and CLI reference

Run `@octocodeai/octocode-browser-tools` from the workspace where captures belong. Bare invocation starts the stdio MCP server (`--mcp`), exposing all 15 unified tools (`open`, `tabs`, `wait`, `run`, `flow`, `check`, `cdp`, `protocol`, `schema`, `query`, `session`, `proxy`, `script`, `helper`, `cleanup`) identically on MCP and `/cli` (`/raw` is reserved for internal engine subcommands). [Quick start](../README.md#quick-start) · [Tools and capabilities](../README.md#tools-and-capabilities)

## Pick the command

| Need | Call |
| --- | --- |
| Tool/step/recipe schema or an operating guide | `schema` with `command` (+ `operation` or `recipe`), or `topic` (`operating` indexes all 20 guides). |
| Pause for a timer, an in-browser condition, or both | `wait` with `ms`, DOM/text/URL/`expression`/`loadState`, or both. |
| Multi-step UI actions and observations | `run` with `plan` and optional `connection` ([browser-execution.md](browser-execution.md)). |
| Live Chrome domains and methods | `protocol` to inspect, then `cdp` to invoke ([cdp-protocol.md](cdp-protocol.md)). |
| Specific tab or isolated tab group | `tabs`, then `connection.target` or `connection.group` + `groupIndex` ([tabs-and-policy.md](tabs-and-policy.md)). |
| Parametrized workflow | `flow` (`list`, `show`, `run`, `save`) ([flows.md](flows.md)). |

```sh
octocode-browser-tools /cli schema --command run --operation extract --json
octocode-browser-tools /cli schema --command check --recipe page-snapshot --json
octocode-browser-tools /cli schema --topic browser-execution --json
octocode-browser-tools /cli wait --ms 250 --json
```

Pass full tool inputs with `--input <file>` (or `--input -` on stdin) and `--json`:

```json chrome=run
{"plan":{"steps":[{"op":"extract","selector":"h1","fields":["text"]}]}}
```

To dry-run an inner `plan` JSON without Chrome, call `octocode-browser-tools /raw run --plan <file> --dry-run`.

## Reply and continuation envelope

- **Success**: MCP returns `structuredContent` (and `/cli --json` prints it): inline `data` or `snapshot`, workspace-relative `files`, the `evidence` manifest path, and executable `{tool, query}` continuations in `next.*`. `script` adds `result`, the module's `run(cdp)` JSON value, or `resultBytes` plus a `next.read` call when the value would push the reply past 16,000 bytes ([script-patterns.md](script-patterns.md#runner-contract-and-sandbox)).
- **`query` modes**: Row mode (`where`, `select`, `cursor`, `limit` over `json`/`jsonl`; pass large integers beyond JS safe range as strings) and window mode (`offset`, `length` over `text`/`json`/`binary`) never mix in one call ([evidence-files.md](evidence-files.md)).
- **Errors**: MCP sets `isError: true` with `summary`, optional `flow.failure.diagnostics`, and any `next` log pointers. An ambiguous tab selection adds `candidates`, one executable `next` call per matching tab ([tabs-and-policy.md](tabs-and-policy.md#which-tab-a-call-acts-on)). A timed-out or cancelled step can already have mutated the page — inspect state before retrying ([recovery.md](recovery.md#bounded-retry)).
- **`/cli --json`**: Success and failure print one line on stdout, `{"structuredContent": …}` as MCP returns it (`ok: false`, `summary`, `error` and `next` on a failure). A non-zero exit code marks the failure; stderr carries only the human summary.
