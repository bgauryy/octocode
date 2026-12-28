# Octocode configuration

Inspect or edit configuration from the directory where your agent starts Octocode (without a global install, prefix commands with `npx -y`):

```bash
octocode-mcp config list        # every setting: effective value, source, default, and warnings
octocode-mcp config             # interactive browser UI (or loaded files and diagnostics with --json)
octocode-mcp config home        # active global directory (~/.octocode, %USERPROFILE%\.octocode, or $OCTOCODE_HOME)
```

## Where every value comes from

Octocode resolves configuration across three scopes: the **process environment**, the **global home** (`~/.octocode` or `$OCTOCODE_HOME`), and the **workspace** (`<launch-dir>/.octocode`).

### Files and scopes

| Layer | Location and format | What belongs here |
|---|---|---|
| **Process environment** | Shell `KEY=VALUE`, CI secrets, or MCP server `env` (`environment` in OpenCode) | Per-command or per-client overrides, CI tokens, `OCTOCODE_HOME`, proxies, TLS certificates, and toolchain paths. |
| **Global `.env`** | `~/.octocode/.env` (`KEY=VALUE`, optional `export `, `#` comments, quotes stripped, no shell expansion, mode `0600`) | Personal API keys, endpoints (`GITHUB_API_URL`, `OCTOCODE_TYPESAFE_HOST`, `*_BASE_URL`), and user-wide environment toggles (`OCTOCODE_ENABLE_LOCAL`, `OCTOCODE_TOOLS_PRESET`). |
| **Workspace `.env`** | `<launch-dir>/.octocode/.env` (read from the startup directory, even when `WORKSPACE_ROOT` points elsewhere) | Project-level setting variables, narrowing overrides (`OCTOCODE_STORAGE_MODE=memory`), and fallback team API keys not set in global `.env`. |
| **Global `.octocoderc`** | `~/.octocode/.octocoderc` (JSON object; `//` and `/* */` comments and trailing commas accepted) | User-wide structured settings (`local`, `tools`, `lsp`, `output`, `security`, `storage`, `github`, `network`, `classification`), including `classification.api` fallback. |
| **Workspace `.octocoderc`** | `<launch-dir>/.octocode/.octocoderc` (JSON object with comments and trailing commas) | Project-allowed structured settings (`tools.enabled`, `tools.disabled`, `lsp.prewarm`, `classification.model`) and narrowing overrides (`{"local":{"enabled":false}}`). |
| **Language servers** | `~/.octocode/lsp-servers.json` (global) and `<project-root>/.octocode/lsp-servers.json` (project) | Custom language server commands by file extension. Project `lsp-servers.json` applies only when `lsp.trustProjectConfig` is `true`, and overrides the global file. |
| **Global state** | `~/.octocode/` | Encrypted GitHub logins (`credentials.json` and `.key`), managed language servers (`lsp/`, `lsp-workspaces/`), installed `skills/`, `clones/` and `clone-store/`, `cache/`, `tmp/`, VS Code IDE bridge (`ide/`), and graph caches (`graph-cache/`, `graph-registry/`). [Storage details](STORAGE_AND_LIMITS.md) |
| **Project state** | `<project-root>/.octocode/` | Engine graph snapshots (`graph/`, unless `local.graphHome` redirects them) and saved graphs (`octocode-graph/`). |

When `<launch-dir>/.octocode` and the global home resolve to the same directory, Octocode reads the files once as global configuration. Invalid or unreadable files and invalid fields are skipped with warnings rather than stopping startup.

### Precedence: settings vs API keys

Settings let a workspace override global defaults (within workspace permissions), whereas API keys let your global `.env` beat a repository's `.env` so a project can supply a missing key without replacing yours:

| Priority | Settings (`.octocoderc` + setting env vars) | API keys (`GH_TOKEN`, `GITHUB_TOKEN`, search and scraping keys) |
|---:|---|---|
| 1 (highest) | Process environment / MCP `env` | Process environment / MCP `env` |
| 2 | **Workspace** `<launch-dir>/.octocode/.env` | **Global** `~/.octocode/.env` |
| 3 | **Global** `~/.octocode/.env` | **Workspace** `<launch-dir>/.octocode/.env` |
| 4 | **Workspace** `<launch-dir>/.octocode/.octocoderc` | Saved logins (`GitHub`: encrypted home → OS keychain → `gh` CLI) |
| 5 | **Global** `~/.octocode/.octocoderc` | File fallback (`OCTOCODE_TYPESAFE_KEY` only: global `classification.api`) |
| 6 (lowest) | Built-in default | Unset |

Blank or invalid values fall through to the next layer, with one exception: setting `OCTOCODE_TYPESAFE_KEY=""` in the process environment disables classification and blocks file fallbacks.

### Workspace vs global permissions

A checked-out repository cannot widen file access, turn on network egress or code execution, or redirect credentials to another host. Ignored workspace entries emit a `workspace_config_protected` warning:

| Trust rule | Scope | Settings and variables |
|---|---|---|
| **Workspace allowed** (`yes`) | Process, global, or workspace (`.env` and `.octocoderc`) | `tools.enabled`, `tools.disabled`, `lsp.prewarm`, `classification.model`, and fallback API keys (`GH_TOKEN`, `GITHUB_TOKEN`, `TAVILY_API_KEY`, `EXA_API_KEY`, `SERPER_API_KEY`, `DEEPSEEK_API_KEY`, `SCRAPING_ANT`). |
| **Workspace narrow-only** | Full control in process and global; workspace can only restrict | `local.enabled` (`false`), `tools.enableClone` (`false`), `tools.enableSecurity` (`false`), `lsp.trustFetchedCode` (`false`), `output.redactEmails` (`true`), `output.redactUuid` (`true`), `storage.mode` (`memory`). |
| **Global or process only** (`no`) | Process env or global `~/.octocode/` (`.env` and `.octocoderc`) | `github.apiUrl`, `local.allowedPaths`, `local.workspaceRoot`, `local.graphHome`, `tools.preset`, `network.allowPrivateRegistry`, `lsp.autoInstall`, `lsp.trustProjectConfig`, `storage.cloneCacheLimit`, `classification.api` (`OCTOCODE_TYPESAFE_KEY`), `classification.apiHost` (`OCTOCODE_TYPESAFE_HOST`), `*_BASE_URL`, `OCTOCODE_GITHUB_CLIENT_ID`, `OCTOCODE_CARGO`. |
| **Process only** | Shell, CI, or MCP `env` block (never read from `.env` or `.octocoderc`) | `OCTOCODE_HOME`, `HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY`, `NO_PROXY`, `SSL_CERT_FILE`, `SSL_CERT_DIR`, `GIT_SSL_CAINFO`, `GIT_SSL_CAPATH`, `CURL_CA_BUNDLE`, and OS variables (`PATH`, `HOME`, `SHELL`, `USER`, `LOGNAME`, `PWD`, `TMPDIR`, `NODE_OPTIONS`, `PYTHON`). |

## Set a value

Choose the target scope based on whether the change applies to one run, one MCP client, one repository, or your whole machine:

| Scope | How to set it |
|---|---|
| **One command** | `OCTOCODE_STORAGE_MODE=memory octocode-mcp config get storage.mode` |
| **One MCP server** | Run `npx -y @octocodeai/octocode-mcp install --ide cursor --preset full` or add `"env": {"OCTOCODE_TOOLS_PRESET": "full"}` to the server entry, then restart MCP. |
| **Global (`~/.octocode/.env`)** | `octocode-mcp config set local.enabled true` (accepts setting paths or variable names). Undo with `octocode-mcp config unset local.enabled`. |
| **Global secret (stdin)** | `octocode-mcp config set OCTOCODE_TYPESAFE_KEY --stdin` (keeps the secret out of shell history; verify with `octocode-mcp config check OCTOCODE_TYPESAFE_KEY`). |
| **Global or workspace UI** | `octocode-mcp config view` opens a local loopback page to edit global and workspace `.env`, `.octocoderc`, and MCP client entries. |
| **Workspace files** | Edit `<launch-dir>/.octocode/.octocoderc` (JSON) or `<launch-dir>/.octocode/.env` (`KEY=VALUE`). Keep secrets out of version control. |

Example `.octocoderc` (`~/.octocode/.octocoderc` or `<launch-dir>/.octocode/.octocoderc`):

```json
{
  // Global settings example; workspace files accept allowed or narrowing keys only
  "local": { "enabled": true },
  "tools": { "disabled": ["ghSearchHistory"] },
  "lsp": { "prewarm": "targeted" },
  "storage": { "mode": "persistent" }
}
```

Example `.env` (`~/.octocode/.env` or `<launch-dir>/.octocode/.env`):

```dotenv
OCTOCODE_TOOLS_PRESET="full"
OCTOCODE_CLASSIFICATION_MODEL="jev-1.13.0"
```

### Configuration CLI commands

Every `config` command accepts `--json` and masks secret values in output:

| Command | Effect |
|---|---|
| `octocode-mcp config` | Open the browser settings page in an interactive terminal; headless or with `--json`, print file paths, loaded key names, skipped keys, and diagnostics. |
| `octocode-mcp config view [--no-open] [--idle-timeout <30..3600>]` | Start the local loopback management UI (default idle timeout: `900` seconds). |
| `octocode-mcp config home` | Print the active Octocode home path. |
| `octocode-mcp config list` | Print every setting's effective value, source (`process`, `workspaceEnv`, `homeEnv`, `workspaceSettings`, `homeSettings`, `default`), default, and diagnostics. |
| `octocode-mcp config get <KEY>` | Print the effective value of a setting path or environment variable (masks secrets with their source file; exits `1` when unset). |
| `octocode-mcp config check <KEY>` | Exit `0` if set or `1` if unset without printing the value (for unset GitHub token variables, reports active `githubTokenSource`). |
| `octocode-mcp config set <KEY> <VALUE \| --stdin>` | Validate and write the variable to global `~/.octocode/.env` with owner-only permissions. |
| `octocode-mcp config unset <KEY>` | Remove `KEY` from global `~/.octocode/.env`, or remove an unknown/retired dotted key (such as a v19 key) from global and workspace `.octocoderc`. |

### Configure MCP clients (`octocode-mcp install`)

The `octocode-mcp` server always returns [lean JSON](TOOL_DATA_CONTRACT.md#lean-json) for research tools. The CLI defaults to text and supports `--json` and `--lean`.

Use `install` to register or inspect the `octocode-mcp` stdio server across supported coding agents:

```bash
npx -y @octocodeai/octocode-mcp install --list                                  # show all 14 clients and status
npx -y @octocodeai/octocode-mcp install --ide cursor --preset full              # write user entry with preset
npx -y @octocodeai/octocode-mcp install --ide claude-code --scope workspace     # write project .mcp.json
npx -y @octocodeai/octocode-mcp install --ide cursor --check                    # validate existing entry and PATH
```

Key `install` flags:

- `--ide <ID>`: `cursor`, `claude-code`, `claude-desktop`, `codex`, `windsurf`, `zed`, `opencode`, `gemini-cli`, `kiro`, `trae`, `antigravity`, `vscode-cline`, `vscode-roo`, or `vscode-continue`.
- `--scope <home|workspace|local>`: `home` (default user configuration), `workspace` (project configuration for `cursor`, `claude-code`, `codex`, `kiro`, `vscode-continue`), or `local` (`claude-code` per-directory user configuration).
- `--preset <default|full|local|github|githubcode|githubhistory>` and `--enable-local <true|false>`: write tool visibility into the server's `env` (`environment` in OpenCode, `[mcp_servers.octocode]` TOML in Codex).
- `--pass-env`: copy `GITHUB_TOKEN`, `OCTOCODE_ENABLE_LOCAL`, and `OCTOCODE_TOOLS_PRESET` from the current shell into the client configuration file (stores the token in plain text).
- `--method <npx|bunx|pnpm>`, `--dry-run`, `--force` (preserves extra `env` keys you added), `--remove`, and `--rollback <FILE.bak>`. [MCP server guide](OCTOCODE_MCP.md)

### Language servers (`lsp-servers.json`)

For semantic `lspSearch` queries, Octocode tries the VS Code IDE bridge first (when active), then resolves a language server in this order:

1. `<project-root>/.octocode/lsp-servers.json` (only when `lsp.trustProjectConfig` is `true`).
2. `~/.octocode/lsp-servers.json`.
3. Built-in routes: `tsgo` when available, otherwise `typescript-language-server` (TypeScript), `typescript-language-server` (JavaScript), `basedpyright-langserver` / `pyright-langserver` / `pylsp` (Python), `rust-analyzer` (Rust), `gopls` (Go), `jdtls` (Java), `clangd` (C/C++/CUDA), `csharp-ls` (C#), and `metals` (Scala).

To add a language or override a built-in server, map file extensions under `languageServers` (`command` and `languageId` are required; `args`, `initializationOptions`, `fetchedInitializationOptions`, `maxMemoryMb` where `0` disables the cap, `env`, and `rootMarkers` are optional):

```json
{
  "languageServers": {
    ".php": {
      "command": "intelephense",
      "args": ["--stdio"],
      "languageId": "php",
      "rootMarkers": ["composer.json"],
      "maxMemoryMb": 4096
    }
  }
}
```

On macOS, an on-demand `rust-analyzer` launch uses one main request worker and skips background cache priming even when a burst of new sessions has yet to register in the load average. If the server supports semantic token ranges, Octocode tries to queue one point before the first position query or diagnostic. Concurrent requests cannot overtake this step. A full queue or exhausted request budget skips the optional hint. Only the original request supplies the answer. The caller's deadline stays the same.

When the one-minute macOS load average exceeds the logical CPU count, on-demand servers also use these defaults for their lifetime.

| Server | Default for N logical CPUs | Example for 12 | Override in the server entry |
|---|---|---|---|
| Go (`gopls` and its Go tools) | Half of N rounded up per runtime | 6 | `env.GOMAXPROCS` |
| Native TypeScript (`tsgo` or `tsc --lsp`) | N minus the rounded-down square root of N, at least one | 9 | `env.GOMAXPROCS` |

Use strings for environment values. One Rust worker can serialize simultaneous requests to the same server. Set `initializationOptions.numThreads` to a different count or `null` for automatic sizing. The separate Rayon pool uses rust-analyzer’s own sizing unless you configure it in the server entry. Explicit `initializationOptions.cachePriming` opts out of the Rust adjustments. Prewarmed servers keep their usual indexing behavior.

With a memory budget, Go and native TypeScript also default to `GOGC=200` under the same load condition. This allows more heap growth between collections during package loading. The memory limit stays in effect. Set `env.GOGC` to choose a different target.

For parallel research on the same trusted workspace, keep one MCP session open or let compatible Unix clients reuse the [workspace server](../packages/octocode-native/README.md#warm-tool-server). Separate temporary directories or memory-only stores can force every agent to index the project independently. Preserve isolation across trust boundaries. If several Rust sessions report waiting on the package-cache lock, let the project finish resolving its dependencies before launching more servers. See the [concurrent hover profile](../packages/octocode-benchmark/results/lsp-latency/profile.md).

If isolation is required, finish each independent task and close its session when the evidence is complete. Keeping idle servers open while every other task finishes costs memory. A Cargo package-cache lock can still serialize multiple isolated servers on the same machine. Keep an indexing session open for a pending retry. See the [64-client measurements](../packages/octocode-benchmark/results/lsp-latency/fleet.md).

Keep trusted dependency caches available across sessions. Rust servers inherit `CARGO_HOME` and respect `CARGO_NET_OFFLINE`. Only use offline mode with a complete cache. It can affect dependency resolution in unlocked projects. Go servers inherit `GOCACHE` for builds and `GOMODCACHE` for modules.

A background Go launch uses `GOPROXY=off`. When an explicitly configured module cache is absent or empty, Octocode defers that launch so the first requested lookup can use the configured proxy. Explicit offline mode remains offline. If the cache setting is omitted, Octocode leaves cache selection to Go. A nonempty cache can still lack a required dependency.

Empty caches can make dependency downloads outlast the first request. If `partialReasons` includes `languageServerIndexing`, use the wait to inspect source and retry the same query after progress in the same session. A syntax fallback cannot confirm a semantic result. For an unchanged hover, keep a verified answer. Ask for diagnostics explicitly if you need them. The [retry audit](../packages/octocode-benchmark/results/lsp-latency/profile.md#which-hovers-need-a-retry) shows how diagnostic evidence can change while the hover stays identical.

Inspect and provision managed servers (`rust-analyzer`, `clangd`) from the CLI:

```bash
octocode-mcp lsp-server status src/main.rs --live   # verify route and startup
octocode-mcp lsp-server list                        # managed server status
octocode-mcp lsp-server install rust-analyzer       # governed by lsp.autoInstall
octocode-mcp lsp-server clean --yes                 # remove unused downloads and LSP caches
```

### Change the classification host

Use `octocode-mcp config set classification.apiHost https://gateway.example.com` (or `OCTOCODE_TYPESAFE_HOST`) in global or process configuration to route `clasify` to a compatible gateway; unset, calls go to `https://api.typesafe.ai`. It receives your key and selected evidence. Supply an HTTPS root URL without credentials, query, or path (HTTP is permitted on loopback). [Classification guide](OCTOCODE_CLASIFY.md)

## Authentication flows

Octocode manages credentials per provider without exposing secret values in `config list`, `config --json`, or tool schemas. [Full authentication guide](AUTHENTICATION.md)

### GitHub authentication and token resolution

Octocode resolves credentials for the host in `GITHUB_API_URL` / `github.apiUrl` (default `github.com`). Inspect the active selection with `npx -y @octocodeai/octocode-mcp auth status --json`:

| Priority | `tokenSource` | How Octocode resolves it |
|---:|---|---|
| 1 | `env` | First layer with a nonblank token wins: **process env** → **global `~/.octocode/.env`** → **workspace `<launch-dir>/.octocode/.env`**. Within the winning layer, `GH_TOKEN` beats `GITHUB_TOKEN`. A rejected `env` token fails closed without falling back. |
| 2 | `octocode-storage` | Encrypted OAuth device login in `~/.octocode/credentials.json` + `.key` from `npx -y @octocodeai/octocode-mcp auth login` (scopes: `repo`, `read:org`, `gist`). Tool calls auto-refresh expiring tokens and can fall back to `gh-cli`. |
| 3 | `platform` | Host entry in macOS Keychain, Windows Credential Manager, or Linux Secret Service. |
| 4 | `gh-cli` | `gh auth token --hostname <host>` (with token environment variables cleared). |
| 5 | `none` | Anonymous access to public repositories. [What needs a token](AUTHENTICATION.md#what-needs-a-token) |

GitHub authentication commands:

| Goal | Command |
|---|---|
| Sign in once for CLI and MCP (OAuth device flow) | `npx -y @octocodeai/octocode-mcp auth login` |
| Verify account, `tokenSource`, and rate-limit quota | `npx -y @octocodeai/octocode-mcp auth status --json` |
| Refresh an expiring stored OAuth token | `npx -y @octocodeai/octocode-mcp auth login --refresh` |
| Switch stored accounts | `npx -y @octocodeai/octocode-mcp auth login --force` |
| Remove stored login from `~/.octocode/` and OS store | `npx -y @octocodeai/octocode-mcp auth logout` |
| Save a personal access token in `~/.octocode/.env` | `npx -y @octocodeai/octocode-mcp config set GH_TOKEN --stdin` |
| Sign in to GitHub Enterprise | Export `GITHUB_API_URL="https://github.example.com/api/v3"` and `OCTOCODE_GITHUB_CLIENT_ID="OAUTH_CLIENT_ID"` (home/process only), then run `npx -y @octocodeai/octocode-mcp auth login` (or supply `GH_TOKEN` / `gh auth login --hostname <host>`; `GH_ENTERPRISE_TOKEN` and `GITHUB_ENTERPRISE_TOKEN` are ignored). |

### GitHub token for MCP

Without a GitHub token, GitHub tools run anonymously ([what needs a token](AUTHENTICATION.md#what-needs-a-token)), the MCP server logs `No GitHub token found`, and anonymous replies prompt the agent to notify you.

Give the MCP server a token in one of three ways, then restart your MCP client:

1. **OAuth sign-in (recommended):** run `npx -y @octocodeai/octocode-mcp auth login`. Both CLI and MCP read the encrypted login from `~/.octocode/`, keeping tokens out of client JSON files.
2. **MCP server `env`:** add `GITHUB_TOKEN` or `GH_TOKEN` to the server's `env` block (or run `GITHUB_TOKEN=YOUR_TOKEN npx -y @octocodeai/octocode-mcp install --ide <id> --pass-env --force`), which stores the token in plain text:

```json
{
  "mcpServers": {
    "octocode": {
      "command": "npx",
      "args": ["-y", "@octocodeai/octocode-mcp@latest"],
      "env": {"GITHUB_TOKEN": "YOUR_TOKEN"}
    }
  }
}
```

3. **VS Code extension (`octocode-mcp-vscode`):** run **Octocode MCP: Sign in to GitHub** from the Command Palette to write `GH_TOKEN` into managed editor entries.

A token exported only in your shell profile can be missed when an editor launches from the Dock or Start menu. `auth status` checks saved and shell credentials; it does not read a client's MCP configuration file.

### Classification, skill API keys, and private npm registries

| Service | Credential and endpoint | How to configure and precedence |
|---|---|---|
| **Classification (`clasify`)** | `OCTOCODE_TYPESAFE_KEY` (`classification.api`), `OCTOCODE_TYPESAFE_HOST` (`classification.apiHost`) | **Home or process only.** Run `octocode-mcp config set OCTOCODE_TYPESAFE_KEY --stdin` and restart MCP. Order: process env → `~/.octocode/.env` → global `.octocoderc` `classification.api`. Setting `OCTOCODE_TYPESAFE_KEY=""` in process env disables classification. |
| **Web search (`octocode-brainstorming`, `octocode-hypothesis`)** | `TAVILY_API_KEY`, `EXA_API_KEY`, `SERPER_API_KEY`, `DEEPSEEK_API_KEY` + home-only `*_BASE_URL` | **API key order:** process env → global `~/.octocode/.env` → workspace `<launch-dir>/.octocode/.env`. Save globally with `octocode-mcp config set TAVILY_API_KEY --stdin`, or with the skill helper: `node <skill>/scripts/keys.mjs set TAVILY_API_KEY --stdin [--workspace]` (`list` and `get` inspect status). |
| **Scraping (`octocode-scraping`)** | `SCRAPING_ANT` | **API key order:** process env → global `~/.octocode/.env` → workspace `<launch-dir>/.octocode/.env`. Set with `octocode-mcp config set SCRAPING_ANT --stdin` or `keys.mjs set SCRAPING_ANT --stdin [--workspace]`. |
| **Private npm (`artifactSearch`)** | `_authToken` in user `.npmrc` + query `registryUrl` | Selected from `NPM_CONFIG_USERCONFIG` → `npm_config_userconfig` → `~/.npmrc` (for example `//registry.example.com/npm/:_authToken=${NPM_TOKEN}`). Private or loopback hosts also require `network.allowPrivateRegistry: true` (`OCTOCODE_ALLOW_PRIVATE_REGISTRY=true`) in global or process configuration. |

## Tool availability: CLI and MCP

The CLI has 13 tools by default. MCP starts with 7: the external section.

Choose the MCP tools in one of two ways:

- **Name a set (we recommend presets):** set `OCTOCODE_TOOLS_PRESET` (`tools.preset`) to `full`, `local`, `github`, `githubcode` or `githubhistory`. It overrides all other MCP tool-selection settings. [Tool presets](#tool-presets)
- **Build the set (`default`):** start from the external section and enable optional sections individually:

| Section | MCP tools | Availability |
|---|---|---|
| External (GitHub and packages) | `ghSearchRepo`, `ghSearchCode`, `ghStructure`, `ghGetFileContent`, `ghSearchHistory`, `ghGetHistoryItem`, `artifactSearch` | Always on under `default`. |
| Local | `structureSearch`, `localSearch`, `localFetch`, `lspSearch` | Off by default on MCP. Set `local.enabled=true` (`OCTOCODE_ENABLE_LOCAL=true`). [Turn local tools on](#turn-local-tools-on) |
| Local (clone) | `ghCloneRepo` | Set `tools.enableClone=true` (`OCTOCODE_ENABLE_CLONE=true`) with `local.enabled=true`. Requires `storage.mode=persistent` on both CLI and MCP. |
| Security | `securityCheck` | Off by default on MCP. Set `tools.enableSecurity=true` (`OCTOCODE_ENABLE_SECURITY=true`). [Advisory egress](SECURITY.md#advisory-egress) |
| Clasify | `clasify` | On whenever a nonblank `OCTOCODE_TYPESAFE_KEY` is set (CLI and MCP); exclude on MCP with `tools.disabled` or the `local` / `github` presets. |

Under `default`, MCP applies `tools.enabled` (`TOOLS_TO_RUN`) as an allowlist (prerequisites still apply) and `tools.disabled` (`DISABLE_TOOLS`) takes priority. The CLI includes local, clone, and security tools by default and ignores MCP presets and lists. The two native graph commands (`graphBuild`, `graphQuery`) run in `@octocodeai/octocode-graph`, which also provides its own saved-graph MCP server (`octocode-graph mcp`). [Tool reference](OCTOCODE_TOOLS.md)

`ghStructure`'s `materialize` field writes files for the local tools to read, so MCP lists it only beside `localFetch` and with `storage.mode=persistent`. Without local tools on (`OCTOCODE_ENABLE_LOCAL`, or the `github` preset), MCP omits the field and refuses a call that sends it before any GitHub request, naming the setting.

### Tool presets

Set `tools.preset` (`OCTOCODE_TOOLS_PRESET`) in global or MCP `env` configuration to choose the complete MCP surface in one setting:

For a known repository, use `githubcode` to find a path, search and read at the hit SHA. Use `githubhistory` to find an issue or change, inspect its details and verify the source. For discovery or mixed tasks use `github`. Presets are fixed for the session.

<!-- tool-presets-table:start (generated from the config and tool contracts; do not edit) -->
| Preset | MCP tools | Count |
|---|---|---:|
| `default` | The external section, plus each section its own setting turns on ([table above](#tool-availability-cli-and-mcp)) | 7–14 |
| `full` | Every released tool | 14 |
| `local` | `localSearch`, `structureSearch`, `localFetch`, `lspSearch` | 4 |
| `github` | `ghSearchRepo`, `ghSearchCode`, `ghStructure`, `ghGetFileContent`, `ghSearchHistory`, `ghGetHistoryItem` | 6 |
| `githubcode` | `ghSearchCode`, `ghStructure`, `ghGetFileContent` | 3 |
| `githubhistory` | `ghGetFileContent`, `ghSearchHistory`, `ghGetHistoryItem` | 3 |
<!-- tool-presets-table:end -->

Preset rules:

- Any preset other than `default` overrides `tools.enabled`, `tools.disabled`, `local.enabled`, `tools.enableClone`, and `tools.enableSecurity`, logging a warning for each overridden setting that is set.
- Under `full`, `clasify` still requires `OCTOCODE_TYPESAFE_KEY` (13 tools without it) and `ghCloneRepo` requires persistent storage.
- `local` keeps everything on-machine (omitting `ghCloneRepo` and `clasify`); `github` keeps GitHub readers only (omitting `artifactSearch` and `ghCloneRepo`).
- Home or process only (`octocode-mcp install --ide <id> --preset full` or `octocode-mcp config set tools.preset full`); workspaces cannot set a preset, and the CLI ignores it. Restart MCP after changing.

### Turn local tools on

When using `tools.preset=default`, add local filesystem tools to one MCP server or globally, then restart MCP:

```json
"env": {"OCTOCODE_ENABLE_LOCAL": "true"}
```

Or run `octocode-mcp config set local.enabled true` (global) or `octocode-mcp install --ide <id> --enable-local true` (per client). A workspace `.octocoderc` can set `local.enabled` to `false`, never `true`.

| Surface metric | Default (`external` only) | With `OCTOCODE_ENABLE_LOCAL=true` |
|---|---:|---:|
| MCP tools listed | 7 | 12 |
| `tools/list` JSON size | 21.6k characters | 41.9k characters |

Measured on November 27, 2026 (version 20.0.0); add `OCTOCODE_ENABLE_CLONE=true` to expose `ghCloneRepo`. Hosts that load tool schemas on demand (such as Claude Code) pay only for tools used.

<a id="all-settings-reference"></a>

## All settings and defaults

Every `.octocoderc` setting and contract-declared environment variable:

<!-- settings-table:start (generated from the config contract; do not edit) -->

| `.octocoderc` setting | Environment variable | Type | Default | Sensitive | Workspace can set | What it does |
|---|---|---|---|---|---|---|
| `github.apiUrl` | `GITHUB_API_URL` | url | `https://api.github.com` | no | no | GitHub REST API root. GitHub Enterprise commonly uses /api/v3. |
| `local.enabled` | `OCTOCODE_ENABLE_LOCAL` | boolean | `false` | no | only `false` | Expose the local section through the octocode-mcp MCP server: the local filesystem tools and ghCloneRepo (with tools.enableClone). Off, that server lists the GitHub and package tools only. Native graph tools run through the octocode-graph CLI; its saved-graph MCP tools use a separate server. CLI tools remain available; path and content security apply on both surfaces. Restart MCP after changing this setting. Home-only, so a repository can turn it off for MCP but cannot turn it on. |
| `local.allowedPaths` | `ALLOWED_PATHS` | list | `[]` | no | no | Extra absolute or home-relative roots added to the allowed roots (workspace root and OCTOCODE_HOME). The environment value is a comma-separated list. |
| `local.workspaceRoot` | `WORKSPACE_ROOT` | path | `the working directory` | no | no | Optional absolute or home-relative workspace root. |
| `local.graphHome` | `OCTOCODE_GRAPH_HOME` | path | `<workspace>/.octocode/graph` | no | no | Directory in which graphBuild keeps its snapshots, in place of the workspace's .octocode/graph, shared by every workspace: a build then writes nothing in the repository and can scan any allowed directory, such as a ghCloneRepo checkout. Octocode creates the directory if needed and writes only in its own octocode-graph folder there, never reading or removing anything else; the setting grants local tools no read access to it. A build of a path that contains it is refused. Home-only, so a repository cannot choose where Octocode writes. |
| `tools.preset` | `OCTOCODE_TOOLS_PRESET` | default \| full \| local \| github \| githubcode \| githubhistory | `default` | no | no | Which tools the octocode-mcp MCP server lists. default: the other tool settings decide, as without a preset. full: every released tool that can run here (clasify needs its key, ghCloneRepo persistent storage). local: the local filesystem tools only (localSearch, structureSearch, localFetch, lspSearch), so nothing leaves the machine. github: the GitHub readers only (ghSearchRepo, ghSearchCode, ghStructure, ghGetFileContent, ghSearchHistory, ghGetHistoryItem). githubcode: search, tree and file reads. githubhistory: history search, item details and file reads. Any preset but default ignores tools.enabled, tools.disabled, local.enabled, tools.enableClone and tools.enableSecurity, with a warning for each one set. The CLI ignores this setting. Restart MCP after changing it. Home-only, so a repository cannot choose a preset. |
| `tools.enabled` | `TOOLS_TO_RUN` | list | `unset (every tool)` | no | yes | Strict MCP tool allowlist; other MCP prerequisites still apply. The CLI ignores this list. |
| `tools.disabled` | `DISABLE_TOOLS` | list | `unset (none)` | no | yes | Tools removed from MCP discovery and admission. The CLI ignores this list. |
| `tools.enableClone` | `OCTOCODE_ENABLE_CLONE` | boolean | `false` | no | only `false` | Expose ghCloneRepo through MCP, with the local tools that read its checkout (local.enabled). CLI remains available. Clone execution requires persistent storage on both surfaces. Restart MCP after changing this setting. |
| `tools.enableSecurity` | `OCTOCODE_ENABLE_SECURITY` | boolean | `false` | no | only `false` | Expose securityCheck through MCP: it asks OSV (api.osv.dev, operated by Google) about packages, sending each public package name and version it checks, and deps.dev (api.deps.dev, operated by Google) for the OpenSSF Scorecard of a repository GitHub reports as public, sending its github.com/<owner>/<repo> name. Off, MCP leaves it out and sends nothing. The CLI always offers it, and a CLI call sends the package name to OSV only when you run it. Restart MCP after changing this setting. Home-only, so a repository can turn it off for MCP but cannot turn it on. |
| `network.allowPrivateRegistry` | `OCTOCODE_ALLOW_PRIVATE_REGISTRY` | boolean | `false` | no | no | Allow private, loopback, or link-local artifact registries. Security-sensitive SSRF escape hatch; opt in only for trusted enterprise registries. |
| `lsp.autoInstall` | `OCTOCODE_LSP_AUTO_INSTALL` | prompt \| off \| auto | `prompt` | no | no | Whether `octocode-mcp lsp-server install` can download a managed language server: prompt (ask), off, or auto. |
| `lsp.trustProjectConfig` | `OCTOCODE_TRUST_PROJECT_LSP_CONFIG` | boolean | `false` | no | no | Trust a project .octocode/lsp-servers.json. Security-sensitive: a trusted project configuration can launch server binaries. |
| `lsp.trustFetchedCode` | `OCTOCODE_LSP_TRUST_FETCHED_CODE` | boolean | `false` | no | only `false` | Let lspSearch start language servers on code Octocode fetched: ghCloneRepo and ghStructure materialize checkouts and URL captures under its home. Off by default, because a language server can run code from the repository it opens; text, AST and graph tools read that code without running anything. Security-sensitive: turning it on lets a repository you fetched run code on this machine when lspSearch opens it. Home-only, so a repository cannot turn it on. |
| `lsp.prewarm` | `OCTOCODE_LSP_PREWARM` | targeted \| all \| off | `targeted` | no | yes | Language-server prewarm: targeted, once the session made its first lspSearch call, warms the server of the file a localSearch, localFetch or structureSearch match, syntaxTree or symbols row names and of an lspSearch call the response offers, and starts a server when a local tool row names a project manifest (Cargo.toml, package.json, go.mod, a lsp-servers.json rootMarkers entry; not one under dependency or build directories); all does so from the first call, also warms files named by other local tools and, at MCP initialize, the workspace's top three languages; off disables prewarm. A one-shot CLI call never prewarms, and a prewarmed server downloads no Go module (GOPROXY=off). Only languages with a configured server start, and each start indexes a whole project: a session that never calls lspSearch starts none under targeted, and its first lspSearch call starts its server cold. |
| `output.redactEmails` | `OCTOCODE_REDACT_EMAILS` | boolean | `false` | no | only `true` | Mask email addresses in GitHub tool results, such as commit authors, and in sources clasify captures. Local tool results keep them. |
| `output.redactUuid` | `OCTOCODE_REDACT_UUID` | boolean | `false` | no | only `true` | Mask UUIDs (8-4-4-4-12 hexadecimal) in every tool result. Off by default: a UUID is an identifier, not a secret. |
| `output.minifyDefault` | `OCTOCODE_MINIFY_DEFAULT` | boolean | `false` | no | yes | false (the default): a localFetch read that omits view is served exact, to quote or edit; a ghGetFileContent read that omits view is served auto (spare layout dropped, every comment kept, only when that is smaller) when it reads a whole file, ranges or a block, and exact when it is a plain matchString quote. true: both readers serve compact instead: comments other than docs, safety notes and directives (# noqa) and spare whitespace stripped, source line numbers kept; a matchString read still searches the exact source and is served exact when minifying would change a match. A row that was transformed says minified: true. view: content, auto or compact always wins. |
| `storage.cache` | `OCTOCODE_CACHE` | boolean | `true` | no | only `false` | Reuse cached local indexes, walk snapshots, parsed outlines, LSP symbol and answer caches, provider answers and warm CLI daemon sessions across calls. Off bypasses cross-request RAM and disk reuse caches while keeping within-turn pagination cursors and explicit ghCloneRepo checkouts working. |
| `storage.mode` | `OCTOCODE_STORAGE_MODE` | persistent \| memory | `persistent` | no | only `memory` | Persistent saves continuation state and provider answers to disk; memory retains them only in the current runtime. Fresh local requests reuse only in-memory results keyed by the content they read; GitHub and registry answers repeat as their origin allows. Explicit graph snapshots are outputs; interrupted extraction checkpoints follow this setting. |
| `storage.cloneCacheLimit` | `OCTOCODE_CLONE_CACHE_LIMIT` | string | `5GiB` | no | no | Byte cap for the clean ghCloneRepo checkouts under the Octocode home, as a whole number with an optional binary unit (B, KiB, MiB, GiB, TiB; K, M, G, T, KB, MB, GB and TB mean the same): "5GiB", "512MiB", "1073741824". After a new checkout is published, the least recently used checkouts are removed until the total fits. A checkout in use, one with local changes, and the newly published one stay. 0 means no cap. An invalid value is reported and the default applies. The shared object stores behind the checkouts are not counted. Home-only, so a repository cannot make Octocode discard your checkouts. |
| `classification.api` | `OCTOCODE_TYPESAFE_KEY` | key | `unset (classification off)`; [get a key](https://docs.typesafe.ai/introduction) | yes | no | TypeSafe classification API key. A nonblank value exposes clasify and read-tool classifiers in MCP and the CLI; without one, a CLI clasify call answers where to get a key. Discovery makes no provider request. Credential values are omitted from resolved configuration and diagnostics. Home-only, so a repository cannot turn classification on or send your evidence under its own provider account. |
| `classification.apiHost` | `OCTOCODE_TYPESAFE_HOST` | url | `https://api.typesafe.ai` | no | no | TypeSafe classification API root, for a proxy, gateway or compatible provider that serves the same API. Calls require HTTPS except on loopback, and an API root with no path. Home-only, so a repository cannot redirect your key. |
| `classification.model` | `OCTOCODE_CLASSIFICATION_MODEL` | string | `jev-latest` | no | yes | Classification model for read-tool classifiers and clasify; a clasify row's model overrides it. Pin an exact model (for example jev-1.13.0) for reproducible results; an alias can change between fresh evaluations. |
| — | `TAVILY_API_KEY` | key | `unset`; [get a key](https://app.tavily.com/) | yes | yes | Tavily search API credential used by octocode-brainstorming and octocode-hypothesis. |
| — | `EXA_API_KEY` | key | `unset`; [get a key](https://dashboard.exa.ai/) | yes | yes | Exa search API credential used by octocode-brainstorming and octocode-hypothesis. |
| — | `SERPER_API_KEY` | key | `unset`; [get a key](https://serper.dev/) | yes | yes | Serper search API credential used by octocode-brainstorming and octocode-hypothesis. |
| — | `DEEPSEEK_API_KEY` | key | `unset`; [get a key](https://platform.deepseek.com/api_keys) | yes | yes | DeepSeek search API credential used by octocode-brainstorming and octocode-hypothesis. |
| — | `TAVILY_BASE_URL` | url | `https://api.tavily.com` | no | no | Tavily API root; receives TAVILY_API_KEY. Home-only, so a repository cannot redirect your key. |
| — | `EXA_BASE_URL` | url | `https://api.exa.ai` | no | no | Exa API root; receives EXA_API_KEY. Home-only, so a repository cannot redirect your key. |
| — | `SERPER_BASE_URL` | url | `https://google.serper.dev` | no | no | Serper API root; receives SERPER_API_KEY. Home-only, so a repository cannot redirect your key. |
| — | `DEEPSEEK_BASE_URL` | url | `https://api.deepseek.com` | no | no | DeepSeek API root; receives DEEPSEEK_API_KEY. Home-only, so a repository cannot redirect your key. |
| — | `GH_TOKEN` | key | `unset (npx -y @octocodeai/octocode-mcp auth login also works)` | yes | yes | GitHub CLI token |
| — | `GITHUB_TOKEN` | key | `unset (npx -y @octocodeai/octocode-mcp auth login also works)` | yes | yes | GitHub Actions token |
| — | `SCRAPING_ANT` | key | `unset`; [get a key](https://app.scrapingant.com/) | yes | yes | ScrapingAnt API credential used by the octocode-scraping skill. |
| — | `HTTPS_PROXY` | url | `unset` | yes | no | Proxy for HTTPS requests and clone git. Shell, CI or MCP env block only. |
| — | `HTTP_PROXY` | url | `unset` | yes | no | Proxy for HTTP requests and clone git. Shell, CI or MCP env block only. |
| — | `ALL_PROXY` | url | `unset` | yes | no | Proxy for every protocol. Shell, CI or MCP env block only. |
| — | `NO_PROXY` | string | `unset` | no | no | Hosts that skip the proxy. Shell, CI or MCP env block only. |
| — | `SSL_CERT_FILE` | path | `the OS trust store` | no | no | Extra PEM certificates for native HTTP clients and clone git. Shell, CI or MCP env block only. |
| — | `SSL_CERT_DIR` | path | `the OS trust store` | no | no | Directories of extra PEM certificates. Shell, CI or MCP env block only. |
| — | `OCTOCODE_GITHUB_CLIENT_ID` | string | `the built-in GitHub app` | no | no | GitHub OAuth client override, for GitHub Enterprise. |
| — | `OCTOCODE_HOME` | path | `~/.octocode` | no | no | Overrides the Octocode configuration directory (default: <os-home>/.octocode) |

<!-- settings-table:end -->

## Proxies, certificates, toolchain, and companion settings

Additional process variables, toolchain pass-throughs, and editor or companion package settings outside `.octocoderc`:

| Variable or setting | Scope | Purpose |
|---|---|---|
| `GIT_SSL_CAINFO`, `GIT_SSL_CAPATH`, `CURL_CA_BUNDLE` | Process env only | Extra CA bundle or directory passed to Git during `ghCloneRepo` and `ghStructure` materialization (alongside `SSL_CERT_FILE` and `SSL_CERT_DIR`). |
| `OCTOCODE_CARGO` | Process or global `.env` | Override the `cargo` executable used for Rust dependency-graph analysis. |
| `NPM_CONFIG_USERCONFIG`, `npm_config_userconfig` | Process env | Path to the user `.npmrc` read for npm registry `_authToken` credentials (default `~/.npmrc`). |
| `GIT_CONFIG_GLOBAL`, `GIT_CONFIG_SYSTEM`, `XDG_CONFIG_HOME` | Caller env | Locate global Git ignore files applied during local file walks (`XDG_CONFIG_HOME` also locates Linux MCP client configuration files). |
| `CODEX_HOME`, `APPDATA`, `CLAUDE_CONFIG_DIR` | Process env | Client configuration directory overrides respected by `octocode-mcp install`. |
| `RUSTUP_HOME`, `CARGO_HOME`, `CARGO_NET_OFFLINE`, `RUSTUP_TOOLCHAIN`, `VIRTUAL_ENV`, `CONDA_PREFIX`, `PYTHONPATH`, `GOPATH`, `GOCACHE`, `GOMODCACHE`, `GOFLAGS`, `GOWORK`, `GOPROXY`, `GOPRIVATE`, `GONOSUMDB`, `JAVA_HOME`, `DOTNET_ROOT*`, `LANG`, `LC_ALL` | Caller env | Toolchain and locale variables forwarded from the caller to spawned language servers (`PATH`, `HOME`, `USERPROFILE`, `TMPDIR`/`TEMP`/`TMP` included; credentials are stripped). |
| `PATH`, `HOME`, `SHELL`, `USER`, `LOGNAME`, `PWD`, `TMPDIR`, `NODE_OPTIONS`, `PYTHON` | Process env only | Protected OS and runtime variables; ignored if placed in any `.env` file. |
| `octocode.autoInstallMcp`, `octocode.ideBridge.enabled`, `octocode.githubToken` | VS Code user/machine settings | [VS Code extension](../packages/octocode-vscode/README.md): auto-register MCP (`true`), expose editor LSP providers over `~/.octocode/ide/<pid>.json` (`true`), or set a machine-scoped fallback GitHub token. |
| `OCTOCODE_CLI`, `GRAPH_VIEW_NO_OPEN` | Process env | [Octocode Graph](OCTOCODE_GRAPH.md): override the `octocode-mcp` executable path (`OCTOCODE_CLI`) or keep the graph viewer from opening a browser (`GRAPH_VIEW_NO_OPEN=1`). |

## Troubleshooting

| Symptom | Check and fix |
|---|---|
| Unexpected value, ignored `.env` line, or v19 key warning | Run `octocode-mcp config get <KEY> --json` and `octocode-mcp config --json` to see winning sources, `skippedProtected`, `skippedExisting`, and `diagnostics`. Remove stale v19 `.octocoderc` keys with `octocode-mcp config unset <dotted.key>`. |
| Changed setting or token has no effect in MCP | Restart the MCP client: MCP loads tools, server instructions, and environment at startup. |
| Missing MCP tool | Compare `tools/list` against `tools.preset`, section opt-ins (`OCTOCODE_ENABLE_LOCAL`, `OCTOCODE_ENABLE_CLONE`, `OCTOCODE_ENABLE_SECURITY`, `OCTOCODE_TYPESAFE_KEY`), `tools.enabled`, and `tools.disabled`. [Availability table](#tool-availability-cli-and-mcp) |
| `No GitHub token found` or `401` / `verification: "invalid"` | Check `npx -y @octocodeai/octocode-mcp auth status --json`. If `tokenSource` is `env`, replace or unset the winning variable; otherwise run `npx -y @octocodeai/octocode-mcp auth login --force` or add a token to the MCP server's `env`. |
| Language server missing or project `lsp-servers.json` ignored | Run `octocode-mcp lsp-server status <file> --live`. Enable `lsp.trustProjectConfig` in global configuration to trust `<project-root>/.octocode/lsp-servers.json`, or `lsp.trustFetchedCode` to run LSP on `ghCloneRepo` checkouts. |
| Stale cached pages or graph checkpoints | Stop MCP processes, run `octocode-mcp cache clear --json` from the workspace, and restart MCP. [Cache lifecycle](STORAGE_AND_LIMITS.md#clear-cached-work) |

[All user guides](README.md) · [MCP server](OCTOCODE_MCP.md) · [CLI](OCTOCODE_CLI.md) · [Authentication](AUTHENTICATION.md) · [Security](SECURITY.md) · [Autonomous research](OCTOCODE_ORCHESTRATION.md)
