# octocode-mcp

Octocode's GitHub, package and local code research tools, as an MCP server and a CLI in one package and one command. Run bare by an MCP client, `octocode-mcp` is the MCP server over stdio; `octocode-mcp <command>` runs a CLI command (a research tool, `schema`, `auth`, `config`, `install`, `skill` and more). Typed bare in a terminal, it prints help; `octocode-mcp mcp` starts the server by hand.

The package requires Node.js 24.15 or later and runs the native Octocode binary for your platform. Run it with `npx -y @octocodeai/octocode-mcp`, or install it with `npm install -g @octocodeai/octocode-mcp` and drop `npx -y`. The installed command starts the platform binary through a Node launcher. Keep the MCP session open to reuse the process. Integrations can use `resolveInstalledNativeBin()` from `@octocodeai/octocode-mcp/native` to start an installed binary directly. Fall back to the launcher when it returns `undefined`.

## Connect a client

1. In a terminal, run `npx -y @octocodeai/octocode-mcp install --enable-local true` and choose a client. `--enable-local true` adds the tools that search and read code on this machine; without it, the server lists only the GitHub and package tools. `--preset full`, `--preset local` or `--preset github` picks a whole tool set instead (every tool, local tools only, GitHub tools only) and overrides the other tool settings. [Tool presets](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md#tool-presets)
2. Sign in to GitHub: `npx -y @octocodeai/octocode-mcp auth login`. Without a token, GitHub tools run anonymously, with no code search or private repositories. [Sign-in steps](https://github.com/bgauryy/octocode/blob/main/docs/AUTHENTICATION.md#oauth-device-login)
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

The package ships `dist/index.js` as its launcher and `out/octocode-mcp` as its bin. `manifest.json` describes the desktop extension and `server.json` describes the MCP registry package. Run `yarn workspace octocode-mcp build` and `yarn workspace octocode-mcp test` from the repository root. [Launcher architecture](https://github.com/bgauryy/octocode/blob/main/packages/octocode-mcp/ARCHITECTURE.md)

## License

MIT
