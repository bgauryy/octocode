# octocode-mcp

Octocode's GitHub, package and local code research tools, as an MCP server and a CLI in one package and one command. Run bare by an MCP client, `octocode-mcp` is the MCP server over stdio; `octocode-mcp <command>` runs a CLI command (a research tool, `schema`, `auth`, `config`, `install`, `skill` and more). Typed bare in a terminal, it prints help; `octocode-mcp mcp` starts the server by hand.

The npm launcher requires Node.js 24.15 or later. Run `npx -y @octocodeai/octocode-mcp` or install it with `npm install -g @octocodeai/octocode-mcp` (uninstall a global v19 `octocode-mcp` first: both install the `octocode-mcp` command). Both start the same Rust MCP server and CLI as the [standalone binary](https://github.com/bgauryy/octocode/tree/main/packages/octocode-native#install). That binary can also run directly without Node.

## Benchmark

Across 30 GitHub questions, the agent used **13.1% less uncached input with Octocode v20 than with GitHub CLI** and 23.2% less than with v19. All three averaged **9.9/10** for answer quality, rounded to one decimal. Each setup ran once.

Excluding Q26, a question about Zustand documentation, v20 used **7.5% more** uncached input than GitHub CLI.

For two reads of the same GitHub file, v20 took **36.9% less elapsed time** and **23.6% less CPU time** than default GitHub CLI. Both comparisons use 12-round medians. Cached GitHub CLI was faster in a separate test.

Across [11 tool workflows](https://github.com/bgauryy/octocode/blob/main/docs/GH_CLI_VS_OCTOCODE_V20.md#workflow-results), v20 returned **58.1% fewer reply tokens** than v19 (19,196 vs 45,851).

[![Octocode v20 returned 19,196 reply tokens versus 45,851 for v19 across 11 workflows. In 30 GitHub questions v20 used 677,607 uncached input tokens, with mean answer quality of 9.9/10 in both comparisons.](https://raw.githubusercontent.com/bgauryy/octocode/main/docs/benchmark-comparison.svg)](https://github.com/bgauryy/octocode/blob/main/docs/GH_CLI_VS_OCTOCODE_V20.md)

[Read the full benchmark, including results by question and test methods](https://github.com/bgauryy/octocode/blob/main/docs/GH_CLI_VS_OCTOCODE_V20.md)

<details>
<summary>See the charts for local tools, all 11 workflows and GitHub reads</summary>

![First and repeat times for local reads, searches, directory trees and TypeScript references. v20 used 50–75% less memory at first reply.](https://raw.githubusercontent.com/bgauryy/octocode/main/docs/benchmark-local.svg)

![Reply tokens by workflow. Ten workflows returned fewer tokens on v20. The Rust syntax search workflow returned more.](https://raw.githubusercontent.com/bgauryy/octocode/main/docs/benchmark-workflows.svg)

![For two GitHub reads, v20 took 36.9% less elapsed time and 23.6% less CPU time than default GitHub CLI. Cached GitHub CLI was faster.](https://raw.githubusercontent.com/bgauryy/octocode/main/docs/benchmark-reads.svg)

</details>

## Use the Rust server from Node

With `@octocodeai/octocode-mcp` installed in your project, the public `/native` export gives a stdio client the executable and arguments to launch.

```js
import { resolveNativeBin } from '@octocodeai/octocode-mcp/native';

const native = await resolveNativeBin();
if ('error' in native) throw new Error(native.error);
const server = { command: native.bin, args: ['mcp'] };
```

Pass `server` to your MCP client's stdio transport. Keep the session open for subsequent calls. The resolver can download a missing platform package. For an installed-only lookup, `resolveInstalledNativeBin()` returns the path or `undefined`.

## Connect a client

1. In a terminal, run `npx -y @octocodeai/octocode-mcp install --enable-local true` and choose a client. `--enable-local true` adds the tools that search and read code on this machine; without it, the server lists only the GitHub and package tools. `--preset full`, `--preset local` or `--preset github` picks a whole tool set instead (every tool, local tools only, GitHub tools only) and overrides the other tool settings. [Tool presets](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md#tool-presets)
2. Sign in to GitHub: `npx -y @octocodeai/octocode-mcp auth login`. Without a token, the GitHub tools read public repositories only, at 60 requests an hour, and code search is refused. [What needs a token](https://github.com/bgauryy/octocode/blob/main/docs/AUTHENTICATION.md#what-needs-a-token) · [Sign-in steps](https://github.com/bgauryy/octocode/blob/main/docs/AUTHENTICATION.md#oauth-device-login)
3. Restart the client. In a project with a README, ask your agent to read the first line of `README.md` with Octocode. The answer quotes that line.

For a manual entry, add this server to your client's MCP configuration. After a global install, the entry can run `"command": "octocode-mcp"` with no `args` instead.

```json
{
  "mcpServers": {
    "octocode": {
      "command": "npx",
      "args": ["-y", "@octocodeai/octocode-mcp@latest"],
      "env": {"OCTOCODE_ENABLE_LOCAL": "true"}
    }
  }
}
```

## Run the CLI

In a project with a README, run:

```bash
npx -y @octocodeai/octocode-mcp localFetch '{"queries":[{"path":"README.md","ranges":[{"startLine":1,"endLine":1}]}]}'
```

The result contains the first source line. Add `--json` for an indexed result envelope. A tool accepts JSON inline, from `--input FILE` or from stdin with `--input -`. The CLI and MCP accept the same tool inputs. If a result has more pages, run its emitted continuation unchanged.

| Goal | Command |
|---|---|
| List available tools | `npx -y @octocodeai/octocode-mcp schema` |
| See a tool's operations and example inputs | `npx -y @octocodeai/octocode-mcp schema localSearch --view variants` |
| Check which GitHub account is in use | `npx -y @octocodeai/octocode-mcp auth status` |
| Inspect settings, sources and defaults | `npx -y @octocodeai/octocode-mcp config list` |
| Browse bundled agent workflows | `npx -y @octocodeai/octocode-mcp skill list` |

## Guides

| Task | Where to look |
|---|---|
| Install options, the project directory, or startup troubleshooting | [MCP setup guide](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_MCP.md) |
| CLI commands, output and exit codes | [CLI guide](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_CLI.md) |
| Inspect the available tools and workflows | Your client's `tools/list` and the [tool reference](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_TOOLS.md) |
| Enable local, clone, advisory or classification tools | [Configuration defaults and opt-ins](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md#tool-availability-cli-and-mcp) |
| Add a GitHub token without signing in, or act on the `No GitHub token found` notice | [GitHub token for MCP](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md#github-token-for-mcp) |
| Use GitHub Enterprise or an existing `gh` login | [Authentication](https://github.com/bgauryy/octocode/blob/main/docs/AUTHENTICATION.md) |

## Graph tools

Graph creation, graph queries, the graph CLI, and the graph skill ship in [Octocode Graph](https://github.com/bgauryy/octocode/blob/main/packages/octocode-graph/README.md).

## Development

The package ships `dist/index.js` as its launcher and `out/octocode-mcp` (the same launcher, bundled again) as its bin. `manifest.json` describes the desktop extension and `server.json` describes the MCP registry package. Run `yarn workspace octocode-mcp build` and `yarn workspace octocode-mcp test` from the repository root. [Launcher architecture](https://github.com/bgauryy/octocode/blob/main/packages/octocode-mcp/ARCHITECTURE.md)

## License

MIT
