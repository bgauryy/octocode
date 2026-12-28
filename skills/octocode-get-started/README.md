# Octocode Get Started

Use Octocode locally from the command line or connect it to an MCP client. The same package provides both. A local read works without a GitHub account.

The agent follows the steps that apply to your setup.

1. Identifies your client and project, and asks when the client is unknown.
2. Tries the CLI with a local read, which works before sign-in.
3. For GitHub access, guides you through device login in your browser.
4. For MCP, connects your client and checks the entry.
5. After the client restarts, verifies that it can read the first line of `README.md`.

Verify a local setup by comparing the returned line with the file. For GitHub access also check that `auth status --json` shows `verified`. See [SKILL.md](SKILL.md) for the setup procedure.

## When to use it

- "Set up Octocode for Cursor."
- "Sign me in to GitHub for Octocode."
- "Octocode tools are missing in my client. Fix it."
- "Enable local tools and add a provider key."
- "Install the Octocode skills for this project."

For research once set up, use `octocode-research`.

## Install

```sh
npx -y @octocodeai/octocode-mcp skill install octocode-get-started --platform codex --project-dir .
```

- `--platform` accepts `pi`, `cursor`, `claude`, `codex`, `opencode`, `copilot`, `gemini` or `all`.
- `--global` installs for every project, and `--dry-run` previews the install.
- See the [skills overview](https://github.com/bgauryy/octocode/blob/main/skills/README.md) and the [CLI guide](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_CLI.md).

To try Octocode without the skill: `npx -y @octocodeai/octocode-mcp --version`. For a global CLI, run `npm install -g @octocodeai/octocode-mcp` and drop `npx -y`.

## Requirements

| Need | Required | Notes |
|---|---|---|
| Node.js 24.15 or later | Yes | Runs the npm package. An MCP entry from `install` also starts through `npx` (or `bunx` or `pnpm`), so the client needs that runner on its `PATH`. The standalone native binary needs no Node.js; write its entry by hand. |
| GitHub account | For GitHub tools | Code search and private repositories need a login; local reads and public endpoints with anonymous access do not. See [authentication](https://github.com/bgauryy/octocode/blob/main/docs/AUTHENTICATION.md). |
| An interactive terminal | For device login | `auth login` runs on the machine that runs Octocode. |
| Git and persistent storage | For cloning | Needed only if you enable `tools.enableClone`. |
| `gh` (GitHub CLI) | No | An existing `gh` login is used as a fallback credential. |

## Configuration

The agent walks you through these settings. Full list: [configuration](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md). Restart the MCP client after you change any of them.

| Setting | What it does | Default |
|---|---|---|
| `OCTOCODE_ENABLE_LOCAL` (`local.enabled`) | Lists the tools that search and read code on this machine. Install writes it with `--enable-local true`. | `false` |
| `OCTOCODE_TOOLS_PRESET` (`tools.preset`) | Picks a whole tool set: `default`, `full`, `local` or `github`. It overrides the other tool settings. Install takes `--preset full\|local\|github`. | `default` |
| `WORKSPACE_ROOT` (`local.workspaceRoot`) | Absolute project path for local reads when the client starts the server elsewhere. Workspace settings are still loaded from the server's launch folder. | the working directory |
| `OCTOCODE_ENABLE_CLONE` (`tools.enableClone`) | Lists `ghCloneRepo` in MCP; needs local tools, Git and persistent storage. | `false` |
| `OCTOCODE_ENABLE_SECURITY` (`tools.enableSecurity`) | Lists `securityCheck` in MCP. It sends each public package name and version to OSV (api.osv.dev). | `false` |
| `OCTOCODE_TYPESAFE_KEY` (`classification.api`) | A trusted key enables `clasify` when the session allows it. Live calls share evidence with the provider and may incur charges. The offline exercise needs no key. | not set |
| `GH_TOKEN`, `GITHUB_TOKEN` | A GitHub token for CI or personal use. `GH_TOKEN` wins within a layer. An environment token beats a device login. | not set |
| `GITHUB_API_URL` (`github.apiUrl`) | The GitHub REST API root, for GitHub Enterprise (often `/api/v3`). | `https://api.github.com` |
| `OCTOCODE_GITHUB_CLIENT_ID` | OAuth client for device login on a GitHub Enterprise host. | the built-in GitHub app |
| `OCTOCODE_HOME` | The folder for shared settings, saved logins, installed skills and caches. | `~/.octocode` |

Graphs are not an `octocode-mcp` setting. Add the separate server as its own MCP entry: `npx -y @octocodeai/octocode-graph mcp`.

### Where settings live

Settings, highest priority first: process environment or the `env` block of your MCP entry → project `<project>/.octocode/.env` → home `~/.octocode/.env` (or `$OCTOCODE_HOME/.env`) → project `.octocoderc` → home `.octocoderc` → default.

API keys (`GH_TOKEN`, `GITHUB_TOKEN`, and the skills' search and scraping keys) use another order: process environment → home `.env` → project `.env`, so a repository cannot replace your key. Some values are home-only, so a cloned repository cannot set them at all; `OCTOCODE_TYPESAFE_KEY` is one. Run `npx -y @octocodeai/octocode-mcp config list` to see each effective value and its source, and `config home` to find the active home. Details: [configuration](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md).

For GitHub credentials, Octocode checks process tokens, home `.env`, project `.env`, the saved device login, the OS credential store, then the `gh` login. Run `auth status --json` to see the `tokenSource`. Details: [authentication](https://github.com/bgauryy/octocode/blob/main/docs/AUTHENTICATION.md).

### Set a value

```sh
npx -y @octocodeai/octocode-mcp config set OCTOCODE_TYPESAFE_KEY --stdin   # you enter the secret; saved to the home .env
npx -y @octocodeai/octocode-mcp config set tools.enableClone true          # a non-secret setting
npx -y @octocodeai/octocode-mcp config check OCTOCODE_TYPESAFE_KEY         # exit 0 when set; never prints the value
npx -y @octocodeai/octocode-mcp config unset OCTOCODE_TYPESAFE_KEY         # remove it
```

`config check` shows a key is present, not that it works. Get a classification key from [TypeSafe](https://docs.typesafe.ai/introduction). A saved `GH_TOKEN` sits in plain text in the home `.env`; `auth login` avoids that.

## What you get

A working setup, then a short report. It names the interface, the project and the passing checks, or the failing command, its error and the setup part it affects. It omits tokens and device codes.

| Step | Command | Pass when |
|---|---|---|
| CLI | `npx -y @octocodeai/octocode-mcp --version` | A version prints. |
| Sign-in | `npx -y @octocodeai/octocode-mcp auth login`, then `auth status --json` | `verification` is `verified`, with the expected `hostname` and `username`. |
| MCP entry | `npx -y @octocodeai/octocode-mcp install --list`, then `install --ide <client-id> --check` | The client shows an Octocode entry. |
| End to end | Ask the client: "Use Octocode to read the first line of README.md." | It calls `localFetch` and returns the line. |

Add `--scope workspace` to `install` for a project entry where the client supports it, and `--dry-run` to preview. If your client has no ID, use the [stdio configuration](references/configure.md#manual-mcp-configuration):

```json
{
  "mcpServers": {
    "octocode": {
      "command": "npx",
      "args": ["-y", "@octocodeai/octocode-mcp"],
      "env": {"OCTOCODE_ENABLE_LOCAL": "true"}
    }
  }
}
```

### Where files go

| Path | Contents |
|---|---|
| `~/.octocode/` (or `$OCTOCODE_HOME`) | Shared `.env` and `.octocoderc`, saved logins, installed skills and caches. |
| `<project>/.octocode/` | Project `.env` and `.octocoderc`, where workspace overrides are permitted. |
| Your client's MCP config file | The Octocode entry that `install` writes. |

This skill writes no reports.

### Add skills

```sh
npx -y @octocodeai/octocode-mcp skill list
npx -y @octocodeai/octocode-mcp skill install <name> --platform <platform> --project-dir .   # or --global
npx -y @octocodeai/octocode-mcp skill check <name>
```

Use `skill info <name>` to see a skill's requirements before you add keys.

## Scripts

Run the [offline exercise](references/rank-sources.md#try-it-offline) with [rank-sources.mjs](scripts/rank-sources.mjs) from this skill's directory. It generates a preview request for a synthetic research question. For project work see the [CLI guide](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_CLI.md).

## Troubleshooting

| You see | Fix |
|---|---|
| No Octocode tools in the client | Do not reinstall. Run `install --ide <client-id> --check`. |
| GitHub tools but no `localFetch` | The entry lacks `OCTOCODE_ENABLE_LOCAL=true`, or sets `OCTOCODE_TOOLS_PRESET=github`. Rerun `install` with `--force`, or with `--preset full`. |
| The client cannot start the server | Check that it can run `npx` with Node.js 24.15 or later on its `PATH`, then read the client's MCP log. `--check` does not test this. |
| `No GitHub token found` in the MCP log | Run `auth login`, or add a token to the server's `env`, then restart the client. |
| 401 or `verification: "invalid"` | Replace an environment token at its source, run `auth login --force`, or sign in again through `gh`, according to `tokenSource`. |
| A login has no effect | If `tokenSource` is `env`, replace or remove that variable. Otherwise compare the host and Octocode home of the process making the call. |
| Device login needs a terminal | Run it from an interactive terminal, or pass a token as a CI secret. |
| The agent reads a different project | Set the server's working directory or `WORKSPACE_ROOT`, restart, and ask again. |
| A setting has no effect | Restart the MCP server. |
| An enterprise request goes to github.com | Set `GITHUB_API_URL` in the process or home configuration. |

More: [MCP troubleshooting](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_MCP.md#troubleshooting), [authentication troubleshooting](https://github.com/bgauryy/octocode/blob/main/docs/AUTHENTICATION.md#troubleshooting), [configure](references/configure.md), [tools and keys](references/tools-and-keys.md).

## Learn more

- [SKILL.md](SKILL.md): the steps the agent follows.
- [Authentication](https://github.com/bgauryy/octocode/blob/main/docs/AUTHENTICATION.md), [configuration](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md) and [MCP server](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_MCP.md).
- [Octocode documentation](https://github.com/bgauryy/octocode/blob/main/docs/README.md).
