# Octocode MCP for VS Code

`octocode-mcp-vscode` signs you in to GitHub and adds the Octocode MCP server to
the MCP configuration of your editor and of Cline, Roo Code and Trae. It runs no
research tools itself: your editor's agent starts the `octocode-mcp` server from
that configuration.

## Requirements

- VS Code 1.107 or later, or an editor built on VS Code 1.107 or later
  (Cursor, Windsurf, Antigravity, Trae).
- Node.js 24.15 or later, with `npx` on the `PATH` your editor sees: every entry
  the extension writes runs `npx -y @octocodeai/octocode-mcp@latest`.

## Set up Octocode

1. Install the extension. On startup it adds an `octocode` entry to the MCP
   configuration of the editor you are running, unless that file already has
   one (`octocode.autoInstallMcp`).
2. Run **Octocode MCP: Sign in to GitHub** from the Command Palette and approve
   the request for the `repo` and `read:user` scopes. The notification
   `Signed in to GitHub as <account>. MCP configs updated!` confirms that the
   token reached each Octocode entry.
3. Restart the editor, open a project, and ask the agent: **"Use Octocode to
   read the first line of README.md."** The agent calls `localFetch` and quotes
   the line. If it reports a missing file, the server started outside the
   project: add `"WORKSPACE_ROOT": "/absolute/path/to/project"` to the entry's
   `env` and restart.

The entry the extension writes looks like this:

```json
"octocode": {
  "command": "npx",
  "type": "stdio",
  "args": ["-y", "@octocodeai/octocode-mcp@latest"],
  "env": {"GH_TOKEN": "TOKEN_FROM_SIGN_IN", "OCTOCODE_ENABLE_LOCAL": "true"}
}
```

`OCTOCODE_ENABLE_LOCAL=true` lists the tools that search and read code on this
machine (`localSearch`, `localFetch`, `lspSearch` and others); without it the
server lists the GitHub and package tools only. To keep them off, set the value
to `"false"`: the extension keeps a value you set. To name the whole tool set
instead, add `"OCTOCODE_TOOLS_PRESET"`: `full`, `local` or `github`; it then
overrides the other tool settings, this one included
([tool presets](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md#tool-presets)). The configuration files are
written owner-only, and signing out removes `GH_TOKEN` from them.
[Tool availability](../../docs/CONFIGURATION.md#tool-availability-cli-and-mcp)

| Editor or client | Configuration file |
|---|---|
| VS Code | `CONFIG/Code/User/mcp.json` (`Code - Insiders` for Insiders), key `servers` |
| Cursor | `~/.cursor/mcp.json` (Windows: `CONFIG/Cursor/mcp.json`) |
| Windsurf | `~/.codeium/windsurf/mcp_config.json` |
| Antigravity | `~/.gemini/antigravity/mcp_config.json` |
| Trae | `CONFIG/Trae/mcp.json` |
| Cline | `EDITOR/User/globalStorage/saoudrizwan.claude-dev/settings/cline_mcp_settings.json` |
| Roo Code | `EDITOR/User/globalStorage/rooveterinaryinc.roo-cline/settings/mcp_settings.json` |

`CONFIG` is `~/Library/Application Support` on macOS, `%APPDATA%` on Windows
and `~/.config` on Linux. `EDITOR` is the folder of the editor running the
extension, such as `CONFIG/Code`, `CONFIG/Code - Insiders` or `CONFIG/Cursor`:
Cline and Roo Code keep their settings there. Every file except VS Code's uses
the key `mcpServers`.

## Commands

Open the Command Palette and search for `Octocode MCP`:

| Command | What it does |
|---|---|
| **Sign in to GitHub** | Signs in with the editor's GitHub account and writes `GH_TOKEN` into every Octocode entry |
| **Sign out of GitHub** | Removes `GH_TOKEN` from those entries. To end the editor's GitHub session too, sign out from the editor's Accounts menu. |
| **Show GitHub Auth Status** | Shows the account and whether the token comes from OAuth or `octocode.githubToken` |
| **Show Status** | Shows whether the **Start Server** process is running |
| **Install MCP Server** | Writes the entry for the editor you are running |
| **Install for Cline**, **Install for Roo Code**, **Install for Trae** | Writes the entry for that client |
| **Install for All Clients** | Writes the entry for the editor you are running and for each of Cline, Roo Code and Trae that is installed; the summary lists the others as not installed |
| **Start Server**, **Stop Server** | Runs `npx -y @octocodeai/octocode-mcp@latest` as a child process of the editor and logs its output to the `Octocode MCP` output channel. Clients start their own server from their entry. |

| Setting | Default | What it controls |
|---|---|---|
| `octocode.autoInstallMcp` | `true` | Adds the entry for the running editor on startup when its configuration has none. |
| `octocode.ideBridge.enabled` | `true` | Lets `lspSearch` use this editor's language providers. |
| `octocode.githubToken` | Empty | A personal access token, used when you are not signed in. A machine setting: Settings Sync never uploads it and a workspace cannot set it. |

Prefer **Sign in to GitHub** over `octocode.githubToken`: the setting stores the
token in your user settings, and the extension still writes it into each entry.

## IDE bridge

While `octocode.ideBridge.enabled` is on, Octocode's `lspSearch` asks this
editor's own language providers for definitions, references, hover text,
symbols, call and type hierarchy, and diagnostics, instead of starting a
separate language server. The bridge listens on `127.0.0.1` only, requires a
random bearer token, and publishes the port and token in an owner-only file,
`~/.octocode/ide/<pid>.json` (`OCTOCODE_HOME` moves it), which it removes when
the extension stops or you turn the setting off. It runs no research tools and
no repository code. Errors appear in the `Octocode MCP` output channel.

## Development

From the repository root:

```bash
yarn workspace octocode-mcp-vscode build
yarn workspace octocode-mcp-vscode test
yarn workspace octocode-mcp-vscode lint
yarn workspace octocode-mcp-vscode typecheck
yarn workspace octocode-mcp-vscode package   # writes a local .vsix
```

See the repository [MCP guide](../../docs/OCTOCODE_MCP.md) and
[configuration reference](../../docs/CONFIGURATION.md).

## License

MIT
