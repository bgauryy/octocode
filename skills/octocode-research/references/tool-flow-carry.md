Load when evidence moves between local code, packages and GitHub, or a route has a condition: versions, CVEs, refs, fetched code. Other parts: [routes](tool-flow.md), [shape and scout](tool-flow-shape.md), [analysis, history and recovery](tool-flow-recover.md).

## Carry evidence across

| You have | Send it as | To | You get |
|---|---|---|---|
| Import in local code | symbol + hit line | `lspSearch` definition | The installed file in `node_modules` |
| Lockfile or installed `package.json` | `packageName`, `version` | `artifactSearch` resolve | `owner`, `repo`, `ref`, `verification` |
| Lockfile or installed `package.json` | `ecosystem`, `packageName`, `version` | `securityCheck` package | `affected`, `upgradeTo` and CVE ids at that version (the `answer` sentence lists up to five; every advisory's `cves` is in the details, `advisories[].cves`) |
| Resolved `ref` | `ref` and a known path | `ghGetFileContent` directly. Use `ghStructure` for missing paths | Source at that revision |
| Two resolved versions | `baseRef`, `headRef` | `ghGetHistoryItem` compare | What changed between releases |
| Snapshot of named paths | `ref`, `include`, `materialize:true` | `ghStructure` | `location.path` for local tools |
| Git checkout, even for one directory | `ref`, `paths` for a sparse checkout | `ghCloneRepo` | `path` and `commitSha` |
| Local path + git remote | `owner`, `repo`, `path` | `ghSearchHistory` commit | Commits that touched it, then their PRs |
| A line in local code | `<start>,<end>:<path>`; else `path` | `git log -L` when a shell is available; else `ghSearchHistory` commit, then `ghGetHistoryItem` patches with `include` | The commit, then its PR |
| History `files` row | path + commit as `ref` | `ghGetFileContent` | The code at that revision |
| Local or GitHub path | `source` | `clasify` | A screen of unread files, then `next.read` |

## Batch pinned reads

Group independent files in one `ghGetFileContent` call. Use one row per owner, repository, commit and path. Combine overlapping spans within a row. Subtract only lines already verified at that same source. A search hit, outline, masked value or partial page leaves the unread lines open.

For example, you need lines 3–8 and 15, and already verified 5–6 at this commit. Request the three gaps together.

```sh
octocode-mcp ghGetFileContent '{"queries":[{"owner":"BurntSushi","repo":"ripgrep","ref":"e50df40a1967708b9781486b1c017e48040bceb0","path":"README.md","view":"content","ranges":[{"startLine":3,"endLine":4},{"startLine":7,"endLine":8},{"startLine":15,"endLine":15}]}]}'
```

Check each row for errors, revision and returned lines. Follow required continuations unchanged. Keep gaps explicit when the evidence stops short. For behavior claims, read the caller and relevant exits before deciding.

## Route conditions

- **Version in use beats latest.** Omitting `version` resolves the latest stable release, so pass the lockfile's version and read installed files first.
- **A CVE question goes to `securityCheck` when it is listed:** `package` at the lockfile's version, `url`, `advisory` with an id, or `commit`. `affected:false` with `advisoryCount:0` is none known to OSV, not proof the version is safe; `status:"error"` is not checked. When it is not listed (MCP without `OCTOCODE_ENABLE_SECURITY`; the CLI always offers it), memory is not evidence: name the gap. `artifactSearch` carries `advisories` only for PyPI and NuGet, from the registry, and elsewhere the state is unknown, never clean. With a CVE already named, prove the fix from source: the release's `ref`, then `ghSearchHistory` and `ghGetHistoryItem` compare.
- **Trust the ref by `verification`.** `provenance` and `tag` tie it to the version; with `registryRef` or `defaultBranch`, check that tree's manifest before citing. PyPI resolves only; custom registries are npm only.
- **`ghSearchCode` sees only the default branch.** Its `ref` re-reads hits without widening the search. For another revision, use `ghStructure` at that ref; paths may differ. An empty index result is not absence.
- **`ghSearchCode` requires `owner`.** With no owner, start from `artifactSearch` or `ghSearchRepo`; never guess.
- **Match search scope to the claim.** LSP references can reach workspace importers beyond the anchor package; graph, AST and text stay within their requested paths.
- **AST and graph edges are candidates.** Check grammar capabilities, parse assessment and scan coverage, then confirm with LSP. Empty LSP while `analysisContext` reports errors is not absence.
- **Graph scope.** By default `graphBuild` requires a path in the workspace. A readable clone or materialized tree outside it needs `OCTOCODE_GRAPH_HOME` set to a writable directory outside the scan. Otherwise use AST and text there.
- **Materialize until `location.coverage.state` is `complete`.** A large selection returns `partial`; follow `next.continueMaterialize`.
- **Fetched code has no LSP by default.** Text and AST work on materialized and cloned trees. `lspSearch` refuses them (`errorCode:"policy"`), and any root holding them, because a server can run repository code; only the user's `lsp.trustFetchedCode` opts in. With it on, LSP reports `inferredProject` without a tsconfig and `documentAnalysisErrors` when imported files were left out, so include project config and the source tree, then read `coverage`. A whole-repo claim needs `ghCloneRepo` (CLI, or MCP with `OCTOCODE_ENABLE_CLONE` and the local tools on); sparse paths limit what it proves.
- **Discussion lives only on GitHub.** Prefer a local checkout for code; use `ghGetHistoryItem` for PR intent.
