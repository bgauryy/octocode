# Security

Octocode runs on your machine. The CLI and MCP server share one set of path, credential and content rules. Results are screened for secrets before they reach the calling agent. To report a vulnerability, use the repository's [private security advisory channel](https://github.com/bgauryy/octocode/security/advisories/new).

## What leaves your machine

| Action | Sent to |
|---|---|
| Local file search, reads and graph builds | Files are processed locally. Graph snapshots go to the configured directory. |
| GitHub search, read, history, clone | GitHub or your Enterprise host, with that host's credential |
| Package lookup | The package registry and its source host |
| `securityCheck` | OSV, GitHub, public registries; deps.dev for a public repository's OpenSSF Scorecard. [Advisory egress](#advisory-egress) |
| `clasify` | The classification provider; for a `url` source, also that page's host. [Classification egress](#classification-egress) |

### Preview an outbound query

Set `preview: true` on a query row for `artifactSearch`, `securityCheck`, or a fresh `clasify` request. Its `data.preview` describes the recipients and selected data locally. Remote source contents are known only after a live fetch. Each row in a batch is independent. Set the flag on every row you want to preview. Run a fresh query without the flag to contact the providers.

## Files and credentials

Relative paths resolve against `local.workspaceRoot` (default: the working directory); `local.allowedPaths` adds roots.

Octocode withholds credential files such as `.env` and `.env.*` (including `.env.example`), private keys and npm credentials by default in both local reads and searches and GitHub file and patch reads (`ghGetFileContent`, `ghGetHistoryItem`). Set `security.credentialFiles` (`OCTOCODE_CREDENTIAL_FILES`) to `allow` to read them in allowed local roots and GitHub repositories; recognized secret values stay redacted and opened results stay in memory only. Credential directories such as `.ssh`, `.aws` and `.git`, the Octocode home and home dot-credentials stay withheld either way. Graph snapshots and `clasify` always withhold credential files. [Configuration](CONFIGURATION.md#all-settings-and-defaults)

## Secrets in results

Recognized secrets are replaced with a redaction marker in text results, and the row carries `redacted: true`. Line numbers stay the same. Pattern matching can miss unfamiliar formats. Enable `output.redactUuid` to mask UUIDs in every result, or `output.redactEmails` to mask email addresses in GitHub tool results and in sources `clasify` captures; local tool results keep email addresses.

## Trust for project code

| Setting | Default | Effect |
|---|---|---|
| `lsp.trustProjectConfig` | `false` | A project's language-server configuration cannot launch an executable until trusted |
| `lsp.trustFetchedCode` | `false` | No language server on fetched checkouts, materialized files or URL captures |

Language servers can run project code, so use them only on projects you trust. Check routing with `octocode-mcp lsp-server status <file>`.

## Classification egress

Listing catalog tools sends nothing. A `clasify` call sends questions, context (the call's `mainGoal` and a `clasify` row's `background`, never `reasoning`) and selected evidence to the provider, after access and redaction checks. The default provider is TypeSafe at `https://api.typesafe.ai` (model `jev-latest`); set `OCTOCODE_TYPESAFE_HOST` and `OCTOCODE_TYPESAFE_KEY` in home or process configuration, then restart MCP. URL captures fetch a public HTTPS page with no stored credential. PNG and JPEG pixels are not text-redacted: treat a sent image as disclosed. [Classification guide](OCTOCODE_CLASIFY.md)

## Advisory egress

`securityCheck` is on by default in the CLI and opt-in over MCP with `tools.enableSecurity` ([availability](CONFIGURATION.md#tool-availability-cli-and-mcp)). To see what your query sends before you run it, [preview it](#preview-an-outbound-query).

| Operation | What is sent |
|---|---|
| `package` | OSV receives the name and version when supplied, including names missing from a registry. The registry and GitHub can also receive the package coordinates; for npm, the downloads API receives the name and similar names for a lookalike check. deps.dev (`api.deps.dev`) receives `github.com/owner/name` of the source repository the registry names, only after GitHub identifies it as public. |
| `url` | Octocode reads coordinates from a registry page, package URL (purl) or GitHub advisory, repository or commit URL, then sends what the matching operation in this table sends. |
| `repository` | GitHub gets `owner/name`; after GitHub identifies the repository as public, OSV gets its advisory IDs and deps.dev (`api.deps.dev`) gets `github.com/owner/name` for its OpenSSF Scorecard |
| `commit` | OSV receives the full hash. Use a public commit. When you supply a repository, GitHub also receives the repository and hash. |
| `advisory` | OSV gets the ID; for a GHSA, GitHub also gets the ID and any repository given |

## GitHub credentials

Tool queries take identifiers, never tokens. The configured GitHub host determines which credential Octocode selects and where it sends it. [Token resolution](AUTHENTICATION.md#github-token-resolution)

Octocode stores your GitHub sign-in encrypted in its home. Protect `credentials.json` and the `.key` file beside it together: the key decrypts the file. `octocode-mcp auth logout` removes the saved sign-in. Credentials supplied with `config set` are written to the home `.env` in plain text.

[All user guides](README.md) · [Configuration](CONFIGURATION.md) · [Authentication](AUTHENTICATION.md) · [Privacy](../PRIVACY.md)
