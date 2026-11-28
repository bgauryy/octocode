# Octocode MCP server

`octocode-mcp` is one npm package and one command for both ways to use Octocode:

| Run | You get |
|---|---|
| `octocode-mcp`, started by an MCP client | The MCP server over stdio |
| `octocode-mcp <command>` | The [CLI](OCTOCODE_CLI.md): research tools, `schema`, `auth`, `config`, `install`, `skill` and more |
| `octocode-mcp` typed in a terminal | Help. `octocode-mcp mcp` starts the server by hand. |

Both uses run the same native binary, tools and settings. The package needs Node.js 24.15 or later. Run it with `npx -y octocode-mcp`, or install it once with `npm install -g octocode-mcp` and drop `npx -y`.

## Quick start

1. Run `npx -y octocode-mcp install --list` to see supported clients and their configuration files.
2. Run `npx -y octocode-mcp install --ide cursor --enable-local true`, replacing `cursor` with your client ID. `--enable-local true` adds the tools that search and read code on this machine; without it, the server lists only the GitHub and package tools. [Install options](#install-options)
3. Sign in to GitHub: `npx -y octocode-mcp auth login`. Without a token, GitHub tools run anonymously, with no code search or private repositories. [Sign-in steps](AUTHENTICATION.md#oauth-device-login) · [Other ways to add a token](CONFIGURATION.md#github-token-for-mcp)
4. Restart the client. In a project with a README, ask **"Use Octocode to read the first line of README.md."** The answer quotes that line, read with `localFetch`.

For a client that takes an `mcpServers` JSON object, add this entry by hand. Set `WORKSPACE_ROOT` in `env` if the client starts servers outside your project; leave `OCTOCODE_ENABLE_LOCAL` out for GitHub and package research only.

```json
{
  "mcpServers": {
    "octocode": {
      "command": "npx",
      "args": ["-y", "octocode-mcp@latest"],
      "env": {"OCTOCODE_ENABLE_LOCAL": "true"}
    }
  }
}
```

After a global install, the entry can start the installed command instead: `"command": "octocode-mcp"` with no `args` (`"args": ["mcp"]` also works).

### Install options

Add `--dry-run` to preview the entry, and run `npx -y octocode-mcp install --ide <id> --check` to check an existing one. The default scope is `home`. Use `--scope workspace` for the project's configuration file, or `--scope local` for Claude Code's entry for the current directory. `--method bunx` or `--method pnpm` starts the server with that runner instead of `npx`. `--remove` deletes the entry. `--rollback <FILE>` restores a `.bak` file that an earlier install left. An entry that differs from the one Octocode writes needs `--force` to replace it.

When no GitHub token is found, `install` prints how to add one; `--json` reports it as `githubToken`. `--check` also warns when the entry's launcher (`npx`, `bunx`, `pnpm` or a native `octocode-mcp`) is not on PATH (`launcherOnPath` in JSON), and `--dry-run` says when an entry that differs needs `--force` (`needsForce`). A reinstall, `--force` included, keeps the env variables you added to the entry. `--pass-env` copies `GITHUB_TOKEN` and `OCTOCODE_ENABLE_LOCAL` from your shell into the client's configuration file, which then stores the token in plain text. [GitHub token for MCP](CONFIGURATION.md#github-token-for-mcp)

## Tools and opt-ins

The contract has 17 tools. MCP exposes 7 by default: the GitHub and package tools. Local tools need `OCTOCODE_ENABLE_LOCAL=true`. Graph tools come from the separate [Octocode Graph](../packages/octocode-graph/README.md) MCP server. Cloning, advisory lookups and classification have their own opt-ins. Check your client's tool list after a restart. [Availability and opt-ins](CONFIGURATION.md#tool-availability-cli-and-mcp)

If the same workspace appears twice in your client, check whether both a plugin and a manual entry connect it. Keep one entry for that workspace and configuration.

### Select the tools for a workflow

Set `TOOLS_TO_RUN` to a comma-separated list in the existing server entry's `env`. This example keeps the three local reading tools.

```json
{
  "env": {
    "TOOLS_TO_RUN": "structureSearch,localSearch,localFetch"
  }
}
```

Keep the tools needed for follow-up reads as part of the list. For a project-level allowlist, set `tools.enabled` in `.octocode/.octocoderc` under the server's working directory. A tool still needs its opt-in, and `tools.disabled` takes precedence. Restart the MCP server after a change, then check `tools/list` again. [Configuration and opt-ins](CONFIGURATION.md#tool-availability-cli-and-mcp)

### Example: a localFetch call

Pass this object as the tool arguments. The result contains the first line of the README. For paged answers, send the returned `next.input` to `next.tool`. [Read tool results](TOOL_DATA_CONTRACT.md)

```json
{"queries":[{"path":"README.md","ranges":[{"startLine":1,"endLine":1}]}]}
```

## Troubleshooting

| Symptom | Check |
|---|---|
| The client cannot start the server | Check that the client can run `npx` with Node.js 24.15 or later on its `PATH` (or, for a native entry, `octocode-mcp`), and that the native package for your platform installed. Startup errors appear in the client's MCP log. |
| `octocode-mcp` typed in a terminal prints help | An MCP client runs it with stdin connected to the client, not a terminal. Run `octocode-mcp mcp` to start the server by hand. |
| The MCP log shows `No GitHub token found`, or code search fails with `authentication` | Sign in with `npx -y octocode-mcp auth login` or add a token to the server's `env`, then restart the client. [GitHub token for MCP](CONFIGURATION.md#github-token-for-mcp) |
| A tool is missing | Check `tools/list`, the tool's opt-in, `tools.enabled` and `tools.disabled`. [Availability](CONFIGURATION.md#tool-availability-cli-and-mcp) |
| The agent reads a different project | Check the client's launch directory and `WORKSPACE_ROOT`. Relative paths resolve against the workspace root. |
| A setting or key changed but has no effect | Restart the MCP server. |

[Configuration](CONFIGURATION.md) · [Authentication](AUTHENTICATION.md) · [Security](SECURITY.md)
