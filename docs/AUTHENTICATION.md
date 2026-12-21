# Authentication

Sign in to GitHub, see which reads need a token, and set the credentials for classification and private npm registries.

## What needs a token

Without a token, the GitHub tools read public repositories. Repository search, trees, refs, file reads, commits, pull requests, workflow runs, clones, package lookups and advisories work. GitHub allows 60 of these requests an hour for each IP address, and one tool call can send several. Searches of repositories, issues, pull requests and commits have their own limit: 10 a minute.

GitHub refuses these reads without a token:

| Read | What it needs |
|---|---|
| Code search: `ghSearchCode` | A token |
| One Actions job's log: `ghGetHistoryItem` `workflowRun` with `jobId`, or a failed job's `next.log` | A token |
| Security alerts: `ghSearchHistory` `dependabotAlert` and `codeScanningAlert` | A token with the `security_events` or `repo` scope (`public_repo` is enough for public repositories), from an account that can see the repository's alerts |
| A pull request's total comment count: `totalCommentsCount` in `ghSearchHistory` and `ghGetHistoryItem`. `sections: ["stats"]` also leaves out the counts of bot comments. | A token |
| What closed an issue and its state history: `closedBy` and `stateEvents` in `ghGetHistoryItem` `issue` | A token |
| A pull request's merge commit, and its base branch when the query searches: `mergeCommitSha` and `baseRef` in `ghSearchHistory` `fields`. `ghGetHistoryItem` reads both without a token. | A token |
| Anything in a private repository | A token whose account can read the repository |

When GitHub refuses a code search in one repository, the reply's `related` call reaches a public repository's files without a token: it fetches them for `localSearch`, or lists them for `ghGetFileContent` on a server without local tools. A search across an owner has no such route; name one `repo`. A search whose `path` names one file reads that file, so it needs no token.

## OAuth device login

This is the one sign-in for the CLI and the MCP server: both are the `octocode-mcp` package and read the login from the same Octocode home. From an interactive terminal, run the first command below, open the URL it prints, and enter the one-time code. Review the requested `repo`, `read:org` and `gist` scopes before approving. Octocode stores the login for that host.

```bash
npx -y @octocodeai/octocode-mcp auth login
npx -y @octocodeai/octocode-mcp auth status --json
```

Check for `verification: "verified"` and the expected account and host. A saved device login reports `tokenSource: "octocode-storage"` when selected. An existing GitHub CLI login is also used ([token resolution](#github-token-resolution)). To save a personal token locally, use `npx -y @octocodeai/octocode-mcp config set GH_TOKEN --stdin`. In CI, pass a secret as `GH_TOKEN` or `GITHUB_TOKEN` to the process.

## GitHub token resolution

Octocode selects credentials for the host named by `GITHUB_API_URL` or `github.apiUrl` (default `github.com`). Run `npx -y @octocodeai/octocode-mcp auth status --json` to see the `hostname`, `username`, `tokenSource` and verification result.

| Priority | `tokenSource` | Where Octocode looks |
|---:|---|---|
| 1 | `env` | Process environment, then user `.env`, then workspace `.octocode/.env`. The first layer with a nonblank token wins, so a repository's `.env` cannot replace a token you set. Within that layer: `GH_TOKEN`, then `GITHUB_TOKEN`. |
| 2 | `octocode-storage` | The host's encrypted login in the Octocode home, saved by `npx -y @octocodeai/octocode-mcp auth login`. |
| 3 | `platform` | An existing Octocode entry for the host in macOS Keychain, Windows Credential Manager or Linux Secret Service. |
| 4 | `gh-cli` | The saved login returned by `gh auth token --hostname <host>`. Octocode clears token environment variables for this lookup. |
| 5 | `none` | Anonymous access to public repositories. [What needs a token](#what-needs-a-token) |

An explicit environment token that GitHub rejects stops the request. Replace it at its source to switch accounts. When GitHub rejects a saved or `gh` login and no other login works, requests run anonymously until you sign in again. For a saved login that is due for refresh, a tool request tries to refresh it and can fall back to the host's `gh` login. Inspecting status does not refresh the login. [Configuration file locations](CONFIGURATION.md#where-every-value-comes-from)

### Status and logout

| Goal | Command | What to expect |
|---|---|---|
| Verify the active credential | `npx -y @octocodeai/octocode-mcp auth status --json` | Reports host, account, source and verification. Available quota buckets include remaining requests and reset times. |
| Refresh an expiring saved login | `npx -y @octocodeai/octocode-mcp auth login --refresh` | Renews a saved OAuth token in place when it has a refresh token. |
| Switch stored accounts | `npx -y @octocodeai/octocode-mcp auth login --force` | Replaces the saved login after successful approval. An environment token still takes priority. |
| Remove the host's saved login | `npx -y @octocodeai/octocode-mcp auth logout` | Clears the Octocode and OS entries for the configured host. Manage environment tokens and `gh` logins at their source. |

## GitHub Enterprise

Set the enterprise API root in the process or home configuration. For device login or refresh, replace `OAUTH_CLIENT_ID` with the client ID of an OAuth app registered on that host. The built-in client is for `github.com`.

```bash
export GITHUB_API_URL="https://github.example.com/api/v3"
export OCTOCODE_GITHUB_CLIENT_ID="OAUTH_CLIENT_ID"
npx -y @octocodeai/octocode-mcp auth login
npx -y @octocodeai/octocode-mcp auth status --json
```

For token-based access, set the same API root and supply `GH_TOKEN` or `GITHUB_TOKEN` for that host. Octocode ignores `GH_ENTERPRISE_TOKEN` and `GITHUB_ENTERPRISE_TOKEN`, including during the `gh` fallback. For a saved GitHub CLI account, use `gh auth login --hostname <host>`. `npx -y @octocodeai/octocode-mcp auth login --hostname <host>` overrides the hostname for one login. Set `GITHUB_API_URL` or home `github.apiUrl` so later requests, status, and logout target that host.

## MCP clients and the VS Code extension

The MCP server uses the saved login from `npx -y @octocodeai/octocode-mcp auth login`, an existing `gh` login, or a token in its `env`. Restart MCP after changing its environment or `.env`. The VS Code extension signs in through the editor and writes `GH_TOKEN` to the MCP configurations it manages. [GitHub token for MCP](CONFIGURATION.md#github-token-for-mcp) · [MCP setup](OCTOCODE_MCP.md)

## Classification key (`clasify`)

Classification is off by default. Set a TypeSafe API key in your Octocode home to enable `clasify` in the CLI and MCP. Supply the key on standard input and restart MCP. [Get a key](https://docs.typesafe.ai/introduction)

```bash
npx -y @octocodeai/octocode-mcp config set OCTOCODE_TYPESAFE_KEY --stdin
npx -y @octocodeai/octocode-mcp config check OCTOCODE_TYPESAFE_KEY
```

A nonblank key enables discovery. A provider call verifies access. The key can also come from the process environment or home `classification.api`. A blank process variable explicitly disables classification. [Classification guide](OCTOCODE_CLASIFY.md) · [Change the provider host](CONFIGURATION.md#change-the-classification-host)

## npm registry credentials

For `artifactSearch`, select `ecosystem: "npm"` and set `registryUrl` for a custom registry. The default is `https://registry.npmjs.org/`. Put the registry's credential in your **user npmrc**, selected by `NPM_CONFIG_USERCONFIG`, then `npm_config_userconfig`, then `~/.npmrc`.

```ini
//registry.example.com/npm/:_authToken=${NPM_TOKEN}
```

Set `NPM_TOKEN` in the environment for this example. The npmrc entry's host and path must match your registry. A private or loopback registry also needs `network.allowPrivateRegistry: true` in trusted configuration. [Configuration](CONFIGURATION.md#all-settings-and-defaults)

## Troubleshooting

| Symptom | Next step |
|---|---|
| A login has no effect | If `tokenSource` is `env`, replace or remove the winning variable. Otherwise check the host and the Octocode home of the process making the call. |
| 401 or `verification: "invalid"` | Replace an environment token at its source, renew a saved login with `npx -y @octocodeai/octocode-mcp auth login --force`, or sign in again through `gh`, according to `tokenSource`. |
| The MCP log shows `No GitHub token found` | Sign in with `npx -y @octocodeai/octocode-mcp auth login` or add a token to the server's `env`, then restart the client. [GitHub token for MCP](CONFIGURATION.md#github-token-for-mcp) |
| Device login requires a terminal | Run the login interactively or pass a token through the CI secret store. |
| An enterprise request goes to github.com | Set `GITHUB_API_URL` in the process or home configuration. Workspace files cannot select the credential host. |
| A private npm lookup fails | Check the query's registry URL against the user npmrc scope and confirm any referenced token variable is set. |

[All user guides](README.md) · [Configuration](CONFIGURATION.md) · [MCP server](OCTOCODE_MCP.md) · [Security](SECURITY.md)
