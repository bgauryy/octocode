# @octocodeai/mcp-to-cli architecture

`@octocodeai/mcp-to-cli` is a private workspace library. It builds a CLI from a connected MCP `Client`: `initialize` instructions, `tools/list`, and `tools/call`. The library does not import `octocode-mcp`. Its dependency-free `/presentation` entry supplies descriptions and field summaries to the native contract generator. Rust embeds those strings and owns command parsing and execution.

## Ownership

- `CliSpec` is the only model shared by help, the runner, and both MCP directions (`cliFromMcp` in, `registerOn` out).
- `runtime-spec.ts` owns command assembly, defaults, flag derivation and parsing. `spec.ts` supplies Zod and Ajv validation. Imported MCP tools retain their original JSON Schema.
- `defineLocalCommand` requires an existing synchronous validator for a local object tool. Help and execution call that validator. This separation lets a bundler omit both schema compilers for a local-only CLI.
- An authored Zod output schema parses the returned value once. Its output JSON Schema drives result documentation and MCP registration. Object results with declared schemas also become structured MCP content.
- Help reads the normalized flag list and the JSON Schema behind each partial flag. Zod commands and MCP tools share that screen. The example value includes the required fields.
- Server instructions map to MCP `initialize` instructions. They are not copied onto each command.
- The help contract is in [README.md](README.md).

## Invariants

- A property outside the typed subset stays on the command as one partial JSON flag.
- A default makes the CLI flag optional.
- An imported tool exports the same `inputSchema` object that arrived from MCP.
- An authored tool exports `z.toJSONSchema` of its Zod schema, and its flags are read from that input schema by the same builder as an MCP tool's, so a Zod command and the same JSON Schema get the same flags.
- The command word is the MCP tool name when it is one argv word of letters, digits, `.`, `_`, and `-`. `help` and `version` get a suffixed token. `tools/call` and MCP export use the original name.
- Command help shows the description, the display title, the usage line, the flags, the output schema, and the annotation hints the server sent. Fidelity notes stay off that screen. A result object prints as `key: value` lines or a table. The screen keeps every leaf and every content field. `--json` prints that result. It keeps content together with structured content when the server sent both.
- A tool absent from `tools/list` is absent from the CLI.
- `runCli` returns a status code. It does not exit the process.
