# Octocode for Claude Code

This plugin adds Octocode's local MCP server and every public Octocode skill to Claude Code. Use it to trace an implementation, investigate a regression, compare repositories, review architecture, or follow a documented research workflow.

## Install

Prerequisites: a local Claude Code session, and Node.js 24.15 or later with `npx` on your `PATH`.

```sh
claude plugin marketplace add bgauryy/octocode
claude plugin install octocode@octocode
```

Restart Claude Code, then run `/octocode:octocode-get-started`. The setup skill checks the MCP server with a real local read, signs you in to GitHub, and reports each result.

The marketplace installs the `@octocodeai/claude-plugin` package from npm; installing that package with `npm install` alone does not enable a plugin. If the install reports that the package is not found, it is not published yet. Until it is, add the same server and skills without the plugin:

```sh
npx -y @octocodeai/octocode-mcp install --ide claude-code --enable-local true
npx -y @octocodeai/octocode-mcp skill install --all --platform claude --global
```

For a fixed tool set, replace `--enable-local true` with `--preset full`, `--preset local` or `--preset github`.

## Sign in to GitHub

Local code research works without signing in. GitHub code search and private repositories need a login on this computer. In your own terminal, run Octocode's device login, which the setup skill also uses:

```sh
npx -y @octocodeai/octocode-mcp auth login
```

Never paste a token into chat or a configuration file. [Sign-in steps, token sources and GitHub Enterprise](https://github.com/bgauryy/octocode/blob/main/docs/AUTHENTICATION.md)

## Use

Open Claude Code in your project directory, then ask it to research code with Octocode or run `/octocode:octocode-research`.

- **Server:** the plugin starts an exact `octocode-mcp` version with `npx`, with the local tools turned on (`OCTOCODE_ENABLE_LOCAL=true`). npm downloads that version on first use. To choose a different tool set, set `OCTOCODE_TOOLS_PRESET` (`full`, `local` or `github`) in `~/.octocode/.env` or with `npx -y @octocodeai/octocode-mcp config set tools.preset full`; it overrides the plugin's setting. [Tool presets](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md#tool-presets)
- **Data:** local tools read the open project; GitHub tools contact GitHub or your configured Enterprise host. Some skills fetch package registries or web pages, drive your browser, or call a model or classification service you configure. Tool results become part of your conversation.
- **Skills:** every public skill is included with its scripts and references. Optional language servers, browser tools and services are set up only when a workflow needs them. Repository development skills are not included.
- **Scope:** the plugin adds no hooks, remote MCP servers or credential store. It targets local Claude Code sessions; other Claude surfaces are not tested.

## Troubleshoot

- Tools missing: run `/mcp`, check that `node` and `npx` run in the shell Claude Code starts from, read the server's start error, then restart the session.
- Local reads denied: open Claude Code in the intended project and check its workspace configuration. Do not point the workspace at the plugin cache or allow the whole filesystem.
- GitHub access fails: run `npx -y @octocodeai/octocode-mcp auth status --json` to see the account and token source, and check that the account can read the repository.
- Duplicate skills: if you also installed Octocode skills separately, remove one of the installations.
- Tools listed twice: if you also added the server with `octocode-mcp install`, the agent sees two Octocode servers. Keep the plugin's and remove the other with `claude mcp remove octocode`, then restart.

## Update or remove

Claude Code does not update plugins from third-party marketplaces automatically by default. Refresh the marketplace, then update the plugin:

```sh
claude plugin marketplace update octocode
claude plugin update octocode@octocode
claude plugin disable octocode@octocode     # turn it off
claude plugin uninstall octocode@octocode   # remove it
```

Uninstalling the plugin keeps your GitHub logins. Report issues at [Octocode issues](https://github.com/bgauryy/octocode/issues). Packaging and publication: [architecture guide](https://github.com/bgauryy/octocode/blob/main/packages/octocode-claude-plugin/ARCHITECTURE.md).
