# Storage and caches

Run `octocode-mcp config home` to find your Octocode home and `octocode-mcp config get storage.mode` to see how results are stored.

## Where files live

The default home is `~/.octocode` on macOS and Linux or `%USERPROFILE%\.octocode` on Windows. Set `OCTOCODE_HOME` to an absolute path to use another location.

| What you want to find | Where to look |
|---|---|
| User settings | `.octocoderc` and `.env` in the Octocode home. Project settings come from `.octocode/` under the launch directory. [Settings precedence](CONFIGURATION.md#where-every-value-comes-from) |
| Saved GitHub login | `credentials.json` and the `.key` file that decrypts it, in the home. Use `octocode-mcp auth logout` to clear the saved login. |
| Cloned or materialized files | `clones/` (checkouts from `ghCloneRepo`, backed by shared bare stores in `clone-store/`) and `tmp/materialize/trees/` (files written by `ghStructure` with `materialize: true`), in the home; use the `path` (`ghCloneRepo`) or `location.path` (`ghStructure`) each call returns. |
| Saved pages and provider caches | `cache/provider-answers/` for cacheable GitHub and registry HTTP replies, `cache/judgment-windows/` for learned model context-window bounds, and `tmp/` for resumable cursors and captures, in the home. `octocode-mcp cache clear` removes all of them. |
| Language servers, outlines and search indexes | Managed binaries in `lsp/`, isolated server workspaces in `lsp-workspaces/`, and cached `documentSymbols`, `workspaceSymbol` and `definition` answers in `cache/lsp-symbols/` (7-day idle expiry) in the home. `localSearch` and `structureSearch` (`match`, `symbols`) keep subtree trigram and judgment packs in `cache/local-index/`: no source text, but a small file's exact trigrams spell much of it, so a pack holds only text a read shows unredacted (a file whose path or text a reply shows redacted is indexed in memory only), and `localSearch` keeps the declaration outlines behind `enclosing` names in `cache/structural-outlines/` (7-day idle expiry): line and byte positions and declaration kinds only, with no source text or names. |
| Code graphs | Engine snapshots in `.octocode/graph/` in the workspace, or under `local.graphHome`. The graph package saves graphs in `.octocode/octocode-graph/` and keeps its registry and shared cache in `graph-registry/` and `graph-cache/` in the home. |

<a id="materialize-git-store"></a>

## Git checkouts and history

`ghCloneRepo` resolves the requested ref with your credential on every call. One bare Git store per host and repository (`clone-store/` in the home) holds the commit history. A fetch imports the pinned commit and its full history with `--filter=blob:none`; the remote's other branches and tags are not fetched. A checkout downloads the file content its scope needs. A pin missing from the store (a branch or tag resolves to a commit through the API first) triggers a fetch of that commit, the first time a call needs it. Each checkout stays detached at the commit in its receipt. For a repository the GitHub API reported private, git 2.46 or newer sends your credential with its first request to GitHub instead of after GitHub refuses an anonymous one; a public repository is fetched anonymously first, as before.

Use `git log HEAD` in the returned path to walk the pinned history. Each fetched pin is kept under `refs/octocode/pins/<commit>`; other branches and tags are absent until a call pins them (stores made by earlier releases may still hold `refs/remotes/origin/` and `refs/octocode/tags/`). Local branches and tags remain user-owned. Every checkout holds the commit's full history from the shared store, so one commit and one `paths` scope share one checkout path. Checkout paths returned by earlier releases remain usable.

Clean checkouts in the home are capped at 5 GiB by `storage.cloneCacheLimit`. After each checkout is added, the least recently used ones are removed until the total fits; a checkout in use or with local changes stays. The shared Git stores do not count toward the cap.

`ghStructure` with `materialize: true` fetches only the requested blob IDs into a per-call bare store under `tmp/materialize-git/` in the home, writes verified files under `tmp/materialize/trees/`, and deletes that temporary Git store when the call ends (stores left by exited processes, or older than 24 hours, are swept automatically). When Git is unavailable, it falls back to per-file REST reads.

## Cache storage and lifecycle

Persistent storage lets another CLI call resume a saved page and lets GitHub tools save checkouts and selected files. Memory mode (`OCTOCODE_STORAGE_MODE=memory`) executes CLI calls directly in-process without starting a detached warm socket server and keeps cached results in the running process's sharded memory budget: keep the same MCP session open for an in-memory continuation. In memory mode, `ghCloneRepo` and `ghStructure` with `materialize: true` are refused. Requested graph snapshots still write to disk.

To use memory mode for a project, put this in `.octocode/.octocoderc` and restart MCP.

```json
{"storage":{"mode":"memory"}}
```

A GitHub search answer is reused for 5 minutes and a pull-request read for 1 minute when GitHub's own cache lifetime does not cover the repeat; a reply served from such a reuse states `observedAt`, the time GitHub gave it, so later changes are not shown.

### Narrow a read without downloading it again

Keep the same endpoint, credentials, repository and revision while [selecting evidence](OCTOCODE_TOOLS.md#select-paths-then-search-text). Pin a commit when comparing answers. Use a new search after an edit or when a fresh view matters. Treat `observedAt` as the time of the evidence.

| What is already available | What to do next |
| --- | --- |
| GitHub search results or a directory | Reuse the same search and narrow the returned paths with `pathRegex` where supported. Changing the provider query or following another page may need another request. |
| A file or a commit patch | Use `ranges` for known source lines. Use `matchString` and an explicit `regexEngine` for selected text. Reading different windows can reuse the same source bytes. |
| A PR file list | A complete, fresh inventory can serve another files-only request with a different path or status filter. Missing old names, incomplete lists, hunk headers and patch text can require REST reads. |
| A pinned Git history | A repeated `ghSearchHistory` diff reuses counts while checking current access on each page. Omitted and explicit literal engines share counts. Changing the terms or engine can require new transfers. |
| Many files to search repeatedly | Materialize a selected tree when persistent storage is available. Use local search on those paths. A sparse tree covers only the files it holds. |

A continuation resumes one selection. To change the filter, start a new query with the same source locator. A fresh provider cache hit can still return a large reply. Measure provider requests, reply size and the model’s input minus cached input separately.

### Turn off result reuse

`storage.cache` (`OCTOCODE_CACHE`, default `true`) decides whether a call can reuse what an earlier call computed. With `storage.cache = false`, every call computes its answer again: it reads no saved provider answer, outline, symbol, index or graph checkpoint, from memory or disk, and saves none. Cursors still page: the pages a call issues for its own `next` calls stay where `storage.mode` keeps them. `storage.mode` alone decides whether `ghCloneRepo` and `materialize: true` run. Some session state is not a reused result, so it is kept: language servers an MCP session already started and how they were found, the GitHub credential, refused credentials, learned model context limits, and clones.

| `storage.mode` | `storage.cache` | Reuse across calls | Cursors and `next` pages | `ghCloneRepo`, `materialize` | CLI warm socket server |
|---|---|---|---|---|---|
| `persistent` (default) | `true` (default) | Memory and `cache/` on disk | Disk (`tmp/`), across processes | Run | Started and reused |
| `persistent` | `false` | None | Disk (`tmp/`), across processes | Run | Not used: each CLI call runs in its own process |
| `memory` | `true` | This process's memory only | This process's memory | Refused | Not used |
| `memory` | `false` | None | This process's memory | Refused | Not used |

```json
{"storage":{"cache":false}}
```

### Clear cached work

Stop any separate MCP processes first. Then run this from the workspace whose graph checkpoints you want to clear, and restart MCP:

```bash
octocode-mcp cache clear --json
```

The command removes saved pages, provider answers, captures and materialized files in the home, plus this workspace's graph checkpoints. The checkpoint of a graph build that is still running stays, so the build can finish: `inUse` in the JSON reply lists each one, and the text reply gives their number. Repeat the command after those builds end to clear them too. Cursors issued before the clear can stop working. Clones, their Git stores, published graphs, credentials and installed language servers survive. The graph package's `graph-cache` also survives; prune it with `octocode-graph cache prune --max-bytes N`. [CLI cache command](OCTOCODE_CLI.md#clear-tool-caches)

[All user guides](README.md) · [Configuration](CONFIGURATION.md) · [Read paged results](TOOL_DATA_CONTRACT.md#executable-continuations)
