# Octocode for Codex

This plugin adds Octocode's local MCP server and every public Octocode skill to Codex, plus an onboarding skill that sets up your project and GitHub sign-in.

## Install

Prerequisites: a Codex client that supports plugins, and Node.js 24.15 or later with `npx` on your `PATH`.

1. Add the marketplace:

   ```sh
   codex plugin marketplace add bgauryy/octocode
   ```

2. Install **Octocode** from that marketplace in the Plugins Directory, or from the command line:

   ```sh
   codex plugin add octocode@octocode
   ```

3. Open your project, start a chat with Octocode enabled, and ask: **Set up Octocode for this project.** The onboarding skill checks the MCP server with a real local read, signs you in to GitHub, and reports each result.

The marketplace installs the `@octocodeai/codex-plugin` package from npm. If the install reports that the package is not found, it is not published yet. Until it is, add the same server and skills without the plugin:

```sh
npx -y @octocodeai/octocode-mcp install --ide codex --enable-local true
npx -y @octocodeai/octocode-mcp skill install --all --platform codex --global
```

For a fixed tool set, replace `--enable-local true` with `--preset full`, `--preset local` or `--preset github`.

## Sign in to GitHub

Local code research works without signing in. GitHub code search and private repositories need a login on the computer that runs the MCP server. In your own terminal, run Octocode's device login, which onboarding also uses:

```sh
npx -y @octocodeai/octocode-mcp auth login
```

Never paste a token into chat or the plugin files. [Sign-in steps, token sources and GitHub Enterprise](https://github.com/bgauryy/octocode/blob/main/docs/AUTHENTICATION.md)

## Use the skills

The plugin includes every public skill with its references and helpers. Research, architecture, code review, documentation, evaluation and other workflows start when a request matches a skill's description. The MCP server runs an exact `octocode-mcp` version through `npx`, with the local tools turned on (`OCTOCODE_ENABLE_LOCAL=true`). To choose a different tool set, set `OCTOCODE_TOOLS_PRESET` (`full`, `local` or `github`) in `~/.octocode/.env` or with `npx -y @octocodeai/octocode-mcp config set tools.preset full`; it overrides the plugin's setting. [Tool presets](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md#tool-presets) Some workflows need language servers, browser tools, local model services or provider credentials that you set up separately; each skill lists its prerequisites.

If you already installed Octocode skills individually, remove one of the installations to avoid duplicate skill entries. If you also added the server with `octocode-mcp install --ide codex`, remove that entry with `codex mcp remove octocode` so Codex does not list every Octocode tool twice. Installing the plugin does not remove your existing skills or add hooks.

## Troubleshoot

- **MCP does not start:** check that `node` and `npx` run in the environment Codex starts from, then read the MCP startup error before retrying.
- **Project access denied:** confirm Codex opened the intended project; if needed, set `WORKSPACE_ROOT` to the project's absolute path in the MCP configuration. Do not point it at the plugin cache or widen access to the whole filesystem.
- **Wrong GitHub account:** run `npx -y @octocodeai/octocode-mcp auth status --json`; an environment token or an Octocode login overrides GitHub CLI.
- **Private repository denied:** confirm the account has access and meets the organization's authorization rules, such as SSO.
- **Optional tool missing:** complete that skill's prerequisites. Other workflows keep working.

## Update or remove

Each plugin release pins its `octocode-mcp` version. To update, refresh the marketplace, install the updated release from the Plugins Directory, and start a new chat:

```sh
codex plugin marketplace upgrade octocode
```

To remove the plugin, use the Plugins Directory or `codex plugin remove octocode@octocode`. Removing it keeps your GitHub logins and Octocode settings.

This GitHub marketplace is separate from OpenAI's public plugin directory. A listing there needs OpenAI's approval, which this package does not claim.
