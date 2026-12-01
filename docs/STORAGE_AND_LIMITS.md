# Storage and caches

Run `octocode-mcp config home` to find your Octocode home and `octocode-mcp config get storage.mode` to see how results are stored.

## Where files live

The default home is `~/.octocode` on macOS and Linux or `%USERPROFILE%\.octocode` on Windows. Set `OCTOCODE_HOME` to an absolute path to use another location.

| What you want to find | Where to look |
|---|---|
| User settings | `.octocoderc` and `.env` in the Octocode home. Project settings come from `.octocode/` under the launch directory. [Settings precedence](CONFIGURATION.md#where-every-value-comes-from) |
| Saved GitHub login | `credentials.json` and the `.key` file that decrypts it, in the home. Use `octocode-mcp auth logout` to clear the saved login. |
| Cloned or materialized files | `clones/` (checkouts from `ghCloneRepo`, backed by shared bare stores in `clone-store/`) and `tmp/materialize/v5/` (files written by `ghStructure` with `materialize: true`), in the home; use the `location.path` each call returns. |
| Saved pages and provider caches | `cache/provider-answers-v3/` for cacheable GitHub and registry HTTP replies, and `tmp/` for resumable cursors and captures, in the home. `octocode-mcp cache clear` removes both. |
| Language servers and outlines | Managed binaries in `lsp/`, isolated server workspaces in `lsp-workspaces/`, and cached `documentSymbols` and `workspaceSymbol` outlines in `cache/lsp-symbols-v2/` (7-day idle expiry) in the home. |
| Code graphs | Engine snapshots in `.octocode/graph/` in the workspace, or under `local.graphHome`. The graph package saves graphs in `.octocode/octocode-graph/` and keeps its registry and shared cache in `graph-registry/` and `graph-cache/` in the home. |

<a id="materialize-git-store"></a>

## Git checkouts and history

`ghCloneRepo` resolves the requested ref with your credential on every call. One bare Git store per host and repository (`clone-store/` in the home) holds the commit history. The first fetch imports branch heads and tags with `--filter=blob:none`. A checkout downloads the file content its scope needs. A pin missing from the store triggers a fetch that refreshes the remote refs. Each checkout stays detached at the commit in its receipt.

Use `git log HEAD` in the returned path to walk the pinned history. Branches from the last fetch are under `refs/remotes/origin/` and remote tags under `refs/octocode/tags/`. Local branches and tags remain user-owned. Every checkout holds the commit's full history from the shared store, so one commit and one `paths` scope share one checkout path. Checkout paths returned by earlier releases remain usable.

Clean checkouts in the home are capped at 5 GiB by `storage.cloneCacheLimit`. After each checkout is added, the least recently used ones are removed until the total fits; a checkout in use or with local changes stays. The shared Git stores do not count toward the cap.

`ghStructure` with `materialize: true` fetches only the requested blob IDs into a per-call bare store under `tmp/materialize-git/` in the home, writes verified files under `tmp/materialize/v5/`, and deletes that temporary Git store when the call ends (stores left by exited processes, or older than 24 hours, are swept automatically). When Git is unavailable, it falls back to per-file REST reads.

## Cache storage and lifecycle

Persistent storage lets another CLI call resume a saved page and lets GitHub tools save checkouts and selected files. Memory mode (`OCTOCODE_STORAGE_MODE=memory`) executes CLI calls directly in-process without starting a detached warm socket server and keeps cached results in the running process's sharded memory budget: keep the same MCP session open for an in-memory continuation. In memory mode, `ghCloneRepo` and `ghStructure` with `materialize: true` are refused. Requested graph snapshots still write to disk.

To use memory mode for a project, put this in `.octocode/.octocoderc` and restart MCP.

```json
{"storage":{"mode":"memory"}}
```

### Clear cached work

Stop any separate MCP processes first. Then run this from the workspace whose graph checkpoints you want to clear, and restart MCP:

```bash
octocode-mcp cache clear --json
```

The command removes saved pages, provider answers, captures and materialized files in the home, plus this workspace's graph checkpoints. Cursors issued before the clear can stop working. Clones, their Git stores, published graphs, credentials and installed language servers survive. The graph package's `graph-cache` also survives; prune it with `octocode-graph cache prune --max-bytes N`. [CLI cache command](OCTOCODE_CLI.md#clear-tool-caches)

[All user guides](README.md) · [Configuration](CONFIGURATION.md) · [Read paged results](TOOL_DATA_CONTRACT.md#executable-continuations)
