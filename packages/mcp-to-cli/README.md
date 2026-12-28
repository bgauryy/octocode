# @octocodeai/mcp-to-cli

Private library that builds a CLI from an MCP server. Connect with the MCP client, read `initialize` and `tools/list`, and run each tool as a command. A command call sends `tools/call`.

Native Octocode uses the `/presentation` module at build time. The Rust binary embeds the resulting command summaries and typed field guides. `@octocodeai/octocode-browser-tools` and `@octocodeai/octocode-agents-communication` build their `/cli` and MCP surfaces with it.

## MCP server to CLI

```ts
import { cliFromMcp, connectStdio, runCli } from '@octocodeai/mcp-to-cli';

const client = await connectStdio({ command: 'node', args: ['server.js'] });
try {
  const cli = await cliFromMcp(client);
  process.exitCode = await runCli(cli, process.argv.slice(2));
} finally {
  await client.close();
}
```

`connectStdio` performs the MCP handshake through `@modelcontextprotocol/client`. `cliFromMcp` takes that connected `Client`. Server instructions are the default output and the root `--help`. Each tool name is a command. The tool description is that command's `--help` lead. The tool `inputSchema` is the usage line and the FLAGS section. `runCli` sends `tools/call` with the flag values and prints the tool result.

For a launcher with fixed arguments, set `invocation` to an array of words on the CLI spec, for example `['node', './my tools/cli.mjs']`. Help quotes each word independently. The MCP name stays unchanged. Supply complete `inputSchema.examples` objects when flags depend on each other. Help validates the example before printing it.

## Build a CLI, add a command, expose it

```ts
const imported = await cliFromMcp(client);
let spec = imported;
const doctor = defineCommand({
  name: 'cli-doctor',
  title: 'CLI doctor',
  description: 'List the commands on this CLI.',
  annotations: { readOnlyHint: true },
  schema: z.object({}),
  run: () => spec.commands.map(command => command.name),
});
spec = defineCli({ ...imported, commands: [...imported.commands, doctor] });

process.exitCode = await runCli(spec, process.argv.slice(2));

const server = new McpServer({ name: spec.name, version: spec.version }, mcpServerOptions(spec));
registerOn(server, spec);
```

`defineCli` takes the imported commands plus your own. `help` and `version` stay reserved. `defineCli` rejects a second command with the same name.

## Reuse a local tool validator

Use `defineLocalCommand` for a trusted in-process object tool that already validates its complete input. Supply `inputSchema`, a synchronous `validate(input)` that throws on invalid arguments, and `run(input)`. The same flag parser and help renderer handle defaults, examples and JSON. Local validation replaces schema compilation, so it must enforce nested constraints and combinations of flags. Keep `defineCommand` for Zod or JSON Schema validation and `cliFromMcp` for remote tools.

## Add a command

```ts
import { defineCli, defineCommand, runCli } from '@octocodeai/mcp-to-cli';
import { z } from 'zod';

const search = defineCommand({
  name: 'search',
  description: 'Search issues by text.',
  schema: z.object({
    query: z.string().describe('Search text').meta({ examples: ['crash'] }),
    limit: z.int().min(1).max(50).default(10).describe('Maximum rows'),
  }),
  outputSchema: z.object({
    titles: z.array(z.string()).describe('Matching issue titles'),
    cached: z.boolean().default(false),
  }),
  run: async () => ({ titles: ['Fix startup crash'] }),
});

const cli = defineCli({
  name: 'issues',
  instructions: 'Search before you write. Use --json when the caller is an agent.',
  commands: [search],
});

process.exitCode = await runCli(cli, process.argv.slice(2));
```

Run `issues search --help` to see a validated example such as `issues search --query crash`. Help shows the allowed range for `--limit` and the types of `titles` and `cached`. Run `issues search --query crash --json` to get the parsed result.

```json
{ "titles": ["Fix startup crash"], "cached": false }
```

A Zod 4 `outputSchema` parses the handler result before printing. An invalid result exits 1. The CLI and MCP advertise the output side of the schema. Plain JSON Schema from an MCP tool stays intact. Use `--help --json` for the complete schemas.

## Help contract

| Invocation | Stdout | Exit |
|---|---|---|
| `<bin>` | Instructions, usage, and the command index | 0 |
| `<bin> --help`, `<bin> -h`, `<bin> help` | The same text, plus global flags, one example, and a learn-more line | 0 |
| `<bin> <command> --help` | Description, display title, usage, a validated example when available, flags, output schema and hints | 0 |
| `<bin> <command> --help --json` | `{ name, description, title, usage, flags, schema, inputSchema, outputSchema, annotations }` (`schema` equals `inputSchema`; `title`, `outputSchema` and `annotations` only when the command has them) | 0 |
| `<bin> <command> …` missing a required flag | The missing flag name, then that command's help, on stdout | 2 |
| `<bin> <command> …` valid | `key: value` lines or a table for an object, then any content blocks in full. `--json` prints the full result | 0 or 1 |

Help writes to stdout. A known command exits 0; an unknown command exits 2. Tool results write to stdout. Errors write to stderr. Exit 0 is success, exit 2 is usage, and exit 1 is a tool error without an explicit exit status. `runCli` returns the code. It does not call `process.exit`.

Global flags reserved from schemas: `--help`, `-h`, `--version`, `--json`, `--no-input`, and `--no-color`. A schema property with one of those names gets a suffixed flag. The property name stays the object key.

The usage line lists required flags first, then optional flags in brackets. A string, integer, number, enum, boolean, or primitive array becomes a typed flag. A nested object, `$ref`, combiner, or array of objects becomes one `--name <json>` flag. The FLAGS section lists each field inside that value with its type, required mark, and default. The example quotes an enum value that contains a space, and it quotes a JSON value that includes the required fields. Ajv still validates the original schema.

Bare output omits the global flags. The command index uses the display title and the opening sentence of the tool’s description. A leading `<when>` block supplies the routing sentence. When the description is empty, help falls back to the schema description. Command help keeps the full prose. JSON preserves the original description. `OUTPUT` and `HINTS` appear only when the command has an output schema or an annotation hint. Fidelity notes stay on the command object and stay off this screen. Zod commands and MCP tools share this screen.

`cliFromMcp` pages `tools/list` until `nextCursor` is absent; a repeated cursor is refused, and `cliFromMcp(client, { signal })` stops the paging when the caller's signal fires. The command word is the tool name, including dots. `title`, then `annotations.title`, is the display label. The input schema supplies the flags. The output schema is the OUTPUT section. Annotation hints the server sent appear under HINTS. A record prints as `key: value`. A list of records prints as a table. A nested value prints under its key. The screen prints every leaf in full, including trailing spaces in a table cell. Text content prints in full. Every other content block prints as JSON with its fields, including image data, audio data, resource text, and resource blob. When the server sends structured content and content, the human screen prints both. `--json` keeps both on successful calls, including `_meta`. A tool error writes its content to stderr and exits 1.

Command examples are validated against the complete input schema, including conditional requirements. A schema that cannot produce a valid sample has no generated example; it still exposes its full flags and JSON schema. Authored JSON Schema `examples` take priority. A standalone `Example: {"query":"crash"}` line in the description becomes a command when its object validates. A required field can supply its own example. Help prints the input before Zod transforms it. Array flags accept repeated values or a JSON array, including an empty array. `undefined` handler results emit no output, so streaming handlers do not append an extra frame. Errors with an integer `exitCode` between 1 and 255 preserve that status. Standard JSON Schema formats are validated by `ajv-formats`.

`registerOn(server, spec)` registers a CLI's commands as MCP tools on a server. `mcpServerOptions(spec)` is `{ instructions }` for the `McpServer` constructor.

## Fidelity limits

Successful MCP calls retain content blocks, structured content, and metadata in CLI JSON output.
Tool errors become exceptions. Their content reaches stderr, but structured error details and metadata do not survive.
`registerOn` exports CLI results as text, with structured content when available.
It does not preserve original multimodal content blocks or metadata when re-exporting an imported MCP result.
Use the upstream MCP client directly when those round-trip fields matter.

## Develop

From the repository root:

```bash
yarn workspace @octocodeai/mcp-to-cli build
yarn workspace @octocodeai/mcp-to-cli test
yarn workspace @octocodeai/mcp-to-cli typecheck
yarn workspace @octocodeai/mcp-to-cli verify   # typecheck, tests with coverage, build, oxlint
```

Module ownership: [ARCHITECTURE.md](ARCHITECTURE.md).
