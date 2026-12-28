# Embed communication in a Node host

Use these exports when your application owns a Node process or a host extension. Existing agents can keep using their configured MCP connection, hooks or CLI binding; embedding is optional. See [host setup](HOST_SETUP.md#choose-an-integration) to choose the route for the task.

## Install in the host application

Requires Node.js 24.15 or later. From the host application's directory:

```sh
npm install @octocodeai/octocode-agents-communication
```

Keep this installation at a stable path and retain the application's lockfile. Generated hooks store absolute Node and package-entry paths, so regenerate their preview after moving the installation or changing Node. Importing the function entry points below starts no MCP server and creates no communication database.

The package exposes these entry points, with TypeScript declarations:

| Import | Exports and purpose |
| --- | --- |
| `@octocodeai/octocode-agents-communication` | `runCommunicationMcp(argv?)`: run a stdio MCP server; resolves to an exit code. |
| `@octocodeai/octocode-agents-communication/cli` | `runCommunicationCli(argv?, io?)`: run a CLI invocation; resolves to an exit code. `createCommunicationCli()`: discover the catalog-derived command specification. |
| `@octocodeai/octocode-agents-communication/hosts/pi-inbox` | `registerPiInbox(pi, options?)`: register the Pi lifecycle, inbox and bound-tool bridge; returns its controller. |
| `@octocodeai/octocode-agents-communication/hosts/pi-extension` | `registerBoundTools(pi, options)`: register tools for an existing binding; supply the selected tool definitions. |
| `@octocodeai/octocode-agents-communication/hosts/opencode-lease-guard` | `createOpenCodeLeaseGuard(options?)`: create the optional structured-edit admission plugin. |

Use the published entry points. The internal `Store` and `dist/runtime.js` are not package exports. The Claude and Antigravity lease-guard modules are executable entry scripts; their setup commands are in [lease guards](HOST_LEASE_GUARDS.md).

## Run an operation with captured output

For a host that already owns a live communication identity, read its binding with the same workspace and database:

```js
import { runCommunicationCli } from '@octocodeai/octocode-agents-communication/cli';

let stdout = '', stderr = '';
const code = await runCommunicationCli([
  'binding', '--session', 'EXACT_DB_AGENT_ID',
  '--workspace', '/absolute/project',
  '--database', '/absolute/shared/communication.sqlite', '--json',
], {
  stdout: text => { stdout += text; },
  stderr: text => { stderr += text; },
});
if (code !== 0) throw new Error(stderr || `Communication exited ${code}`);
const binding = JSON.parse(stdout);
console.log(binding.id);
```

Replace the placeholders with the current binding. `join` can create one when the host has none; reuse its returned ID and choose a [lifecycle owner](INTERFACES.md#own-the-lifecycle). Input flags, JSON input and continuations follow the [CLI contract](INTERFACES.md#supply-cli-input). Long-lived commands such as `mcp` and `listen` use process streams; the captured-output example is for operations that return one result.

`createCommunicationCli()` returns `name`, `version`, `instructions` and `commands`. Each command exposes its input schema, flags and execution function. Use this specification for discovery rather than maintaining a second schema copy.

## Wrap the MCP server

Save this as your host application's MCP entry:

```js
import { runCommunicationMcp } from '@octocodeai/octocode-agents-communication';

process.exitCode = await runCommunicationMcp(process.argv.slice(2));
```

Configure the MCP client to run that file with Node and the [normal binding flags](INTERFACES.md#use-mcp-without-the-skill). Keep stdout for JSON-RPC. The server runs until its input closes or it receives a shutdown signal; connection ownership determines presence and lease cleanup.

## Embed the Pi bridge

In a Pi extension that receives the host's `pi` object:

```js
import { registerPiInbox } from '@octocodeai/octocode-agents-communication/hosts/pi-inbox';

export default function communication(pi) {
  return registerPiInbox(pi, {
    workspace: '/absolute/project',
    database: '/absolute/shared/communication.sqlite',
    tools: 'messaging',
  });
}
```

The bridge resolves the host session when lifecycle events arrive. Its controller exposes `getBinding()`, `call(...)` and `drain(...)`; call bound operations after `getBinding()` returns a binding. Choose optional capabilities for the work: `review` adds shared evidence and record writes; `editing` adds leases and edit admission. For an existing custom tool bridge, `registerBoundTools` accepts the actual binding and tool definitions instead. See [host adapters](HOST_SETUP.md#host-adapter-modules) for these alternatives and entry paths.

## Interpret the result

A successful `send_message` stores a message and its recipient snapshot. A transport submission records the host handoff. Neither proves that the receiving agent handled the request. Keep the returned message ID and inspect its correlated reply/completion when the task requires an answer. The recipient calls `complete` after handling; uncertain submissions need inspection before an explicit retry. These semantics are shared by SDK, CLI, hooks and MCP ([service protocol](SERVICE_PROTOCOL.md)).
