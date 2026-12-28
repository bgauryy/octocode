# Octocode MCP server

`octocode-mcp` is one npm package and one command for both ways to use Octocode:

| Run | You get |
|---|---|
| `octocode-mcp`, started by an MCP client | The MCP server over stdio |
| `octocode-mcp <command>` | The [CLI](OCTOCODE_CLI.md): research tools, `schema`, `auth`, `config`, `install`, `skill` and more |
| `octocode-mcp` typed in a terminal | Help. `octocode-mcp mcp` starts the server by hand. |

Both uses run the same native binary, tools and settings. The package needs Node.js 24.15 or later. Run it with `npx -y @octocodeai/octocode-mcp`, or install it once with `npm install -g @octocodeai/octocode-mcp` and drop `npx -y` (a global v19 `octocode-mcp` must be uninstalled first: [upgrade from 19](V20.md#upgrade-from-19)).

## Quick start

1. Run `npx -y @octocodeai/octocode-mcp install --list` to see supported clients and their configuration files.
2. Run `npx -y @octocodeai/octocode-mcp install --ide cursor --enable-local true`, replacing `cursor` with your client ID. `--enable-local true` adds the tools that search and read code on this machine; without it, the server lists only the GitHub and package tools. Or name the whole set with `--preset full`, `local` or `github` instead. [Tool presets](#choose-a-tool-preset) · [Install options](#install-options)
3. Sign in to GitHub: `npx -y @octocodeai/octocode-mcp auth login`. Without a token, the GitHub tools read public repositories only, at 60 requests an hour, and code search is refused. [What needs a token](AUTHENTICATION.md#what-needs-a-token) · [Sign-in steps](AUTHENTICATION.md#oauth-device-login) · [Other ways to add a token](CONFIGURATION.md#github-token-for-mcp)
4. Restart the client. In a project with a README, ask **"Use Octocode to read the first line of README.md."** The answer quotes that line, read with `localFetch`.

For a client that takes an `mcpServers` JSON object, add this entry by hand. Set `WORKSPACE_ROOT` in `env` if the client starts servers outside your project; leave `OCTOCODE_ENABLE_LOCAL` out for GitHub and package research only.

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

After a global install, the entry can start the installed command instead: `"command": "octocode-mcp"` with no `args` (`"args": ["mcp"]` also works).

### Install options

Add `--dry-run` to preview the entry, and run `npx -y @octocodeai/octocode-mcp install --ide <id> --check` to check an existing one. The default scope is `home`. Use `--scope workspace` for the project's configuration file, or `--scope local` for Claude Code's entry for the current directory. `--method bunx` or `--method pnpm` starts the server with that runner instead of `npx`. `--remove` deletes the entry. `--rollback <FILE>` restores a `.bak` file that an earlier install left. An entry that differs from the one Octocode writes needs `--force` to replace it.

When no GitHub token is found, `install` prints how to add one; `--json` reports it as `githubToken`. `--check` also warns when the entry's launcher (`npx`, `bunx`, `pnpm` or a native `octocode-mcp`) is not on PATH (`launcherOnPath` in JSON), and `--dry-run` says when an entry that differs needs `--force` (`needsForce`). A reinstall, `--force` included, keeps the env variables you added to the entry. `--preset <default|full|local|github>` writes `OCTOCODE_TOOLS_PRESET` into the entry ([Choose a tool preset](#choose-a-tool-preset)). `--pass-env` copies `GITHUB_TOKEN`, `OCTOCODE_ENABLE_LOCAL` and `OCTOCODE_TOOLS_PRESET` from your shell into the client's configuration file, which then stores the token in plain text. [GitHub token for MCP](CONFIGURATION.md#github-token-for-mcp)

## Tools and opt-ins

The contract has 16 tools. Fourteen run in `octocode-mcp`, and two (`graphBuild`, `graphQuery`) run in the [Octocode Graph](../packages/octocode-graph/README.md) CLI. MCP exposes 7 by default: the GitHub and package tools. Local tools need `OCTOCODE_ENABLE_LOCAL=true`, or a [tool preset](#choose-a-tool-preset) names the whole set. Saved-graph MCP tools come from the separate [Octocode Graph](../packages/octocode-graph/README.md) MCP server. Cloning, advisory lookups and classification have their own opt-ins. Check your client's tool list after a restart. [Availability and opt-ins](CONFIGURATION.md#tool-availability-cli-and-mcp)

### Choose a tool preset

`OCTOCODE_TOOLS_PRESET` picks the whole tool set in one variable, and when it is not `default` it overrides every other tool setting (`TOOLS_TO_RUN`, `DISABLE_TOOLS`, `OCTOCODE_ENABLE_LOCAL`, `OCTOCODE_ENABLE_CLONE`, `OCTOCODE_ENABLE_SECURITY`), with a startup warning for each one set.

| Preset | Tools |
|---|---|
| `default` | The GitHub and package tools, plus each section its own setting turns on |
| `full` | Every released tool |
| `local` | The local tools only: nothing leaves the machine |
| `github` | The GitHub tools only |

The exact tools of each preset: [tool presets](CONFIGURATION.md#tool-presets).

```json
{
  "env": {
    "OCTOCODE_TOOLS_PRESET": "local"
  }
}
```

`npx -y @octocodeai/octocode-mcp install --ide <id> --preset full` writes it for you. Only the home sets a preset: a repository's `.octocode/.env` or `.octocoderc` cannot. [Tool presets](CONFIGURATION.md#tool-presets)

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

Keep the tools needed for follow-up reads as part of the list. For a project-level allowlist, set `tools.enabled` in `.octocode/.octocoderc` under the server's working directory. A tool still needs its opt-in, `tools.disabled` takes precedence, and a preset other than `default` ignores both lists. Restart the MCP server after a change, then check `tools/list` again. [Configuration and opt-ins](CONFIGURATION.md#tool-availability-cli-and-mcp)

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
| The MCP log shows `No GitHub token found`, or code search fails with `authentication` | Sign in with `npx -y @octocodeai/octocode-mcp auth login` or add a token to the server's `env`, then restart the client. [GitHub token for MCP](CONFIGURATION.md#github-token-for-mcp) |
| A tool is missing | Check `tools/list`, the tool's opt-in, `tools.enabled` and `tools.disabled`. [Availability](CONFIGURATION.md#tool-availability-cli-and-mcp) |
| The agent reads a different project | Check the client's launch directory and `WORKSPACE_ROOT`. Relative paths resolve against the workspace root. |
| A setting or key changed but has no effect | Restart the MCP server. |

[All user guides](README.md) · [Configuration](CONFIGURATION.md) · [Authentication](AUTHENTICATION.md) · [Security](SECURITY.md) · [Autonomous research](OCTOCODE_ORCHESTRATION.md)
