Load when writing or reviewing the tests of one named tool, or its minification and window cases.

# Per-tool checks

What each tool's tests cover, beyond the [acceptance rules](TOOL_QUALITY.md#acceptance) every tool meets. The end-to-end cases every
tool must also pass on a built binary are code in [`scripts/e2e/`](../scripts/e2e/) (`dev e2e`); a behavior a tool gains gets a case there.

## Per tool

| Tool | Check |
|---|---|
| `localSearch` | Text and regex queries independently; match continuations, exclusions, zero-result diagnostics. |
| `localFetch` | Path-only, full, range, match and each view; matched anchors, transformed windows, fallback mode, redaction, source lines. |
| `clasify` | Noul, Choice, Score over values and unread resources; body-free answers, coverage, focus scopes, provider failures, cache reuse on exact reads. |
| `structureSearch` | `tree`, `files`: `view:"paths"` and `"details"` with name and metadata filters; listing and tree pagination, snapshots, depth bounds, exclusions. `match`, `syntaxTree`, `symbols`: structural `rule` composition, parser selection, captures, nodes, parser and scan limits; each form refuses the other forms' fields. |
| `lspSearch` | Document, workspace, anchored, hierarchy operations; no server vs unsupported capability vs failed anchor vs valid empty; provenance; snapshots. |
| `graphBuild` | Scope, `refresh`, storage, graph CLI availability and absence from MCP even with beta enabled, one query per batch; freshness, durable extraction resume, source invalidation, bounded spill, failed-build preservation, corrupt checkpoint rejection. |
| `graphQuery` | Every operation, selector, witness and resolution option; pinned continuation union per collection; integrity errors, stale snapshots, grammar coverage, unresolved sites. |
| `ghSearchRepo`, `ghSearchCode`, `ghStructure` | Code search uses the default-branch index, and an explicit `ref` requires `repo` and re-reads its hits; immutable tree identity, metadata pages, indexing uncertainty, provider-limit diagnostics. |
| `ghGetFileContent` | `content`, `compact`, `symbols`, full and windowed; local/remote parity, pinned refs, repeated-outline prevention, redaction, directory-input rejection. |
| `ghSearchHistory` | PR, issue, commit discovery with operation scope; pages, filters, field selection, provider-incomplete results. Runs: filters under GitHub's names, the filtered-listing window. Alerts: cursor pages, a 403/404 that names the scope and never reads as empty. Diff: matches equal `git log -S` at the pinned commit, every page resumes it, `searched.commits` counts the whole walk, withheld files never fetched. |
| `ghGetHistoryItem` | PR/issue, commit, compare; files, comments, reviews, commits, bodies and patches each traversed alone; omitted vs empty patch; immutable refs. Workflow runs: jobs and steps, a failed job's log walked tail-first by `next.log` rebuilding it once, redacted before windowing. |
| `ghCloneRepo` | Default ref, full SHA, sparse paths, full history, availability gates; ref resolved to a commit every call, a clean checkout reused without a fetch, local edits refused and preserved, concurrent mutation, rollback, crash recovery. |
| `artifactSearch` | Exact, scoped, keyword (mixed or empty selectors rejected); keyword continuations, repo subdirectory, registry failures, authenticated registries. |
| `securityCheck` | Every `operation`; `url` forms (purl, registry page, repository, commit, advisory); `release` on distributions only. The verdict equals OSV's answer; repository facts and advisories equal GitHub's REST record; cvss `vector` never a number, `score` only as GitHub publishes it; a refused GitHub read is disclosed (`sourceFailed`), never clean. The `scorecard` equals deps.dev's project record (score, day, commit, version, every check), only a repository GitHub calls public is named to deps.dev, none published reads `noneKnown` (unscored), and a failed deps.dev read is `sourceFailed`. |

Minification and windows: file fetch (local and GitHub) tests `content`, `compact`, `symbols`, selectors and line or byte windows against exact source, outline, fallback metadata and the continuation union. GitHub code and history search take `fields` only, no `minify`. PR, issue, commit and compare detail stay GitHub's verbatim text; commit and compare also test `sections:["patches"]`, `include` path selection and absent vs omitted vs empty patches. Build the native minification matrix from runtime configuration, filename overrides included ([supported languages](../../../packages/octocode-native/docs/engine/SUPPORTED_LANGUAGES_AND_FEATURES.md)); fixtures cover delimiter comments, comment-like strings, TS types and imports, JSX/TSX, data, markup, indentation-sensitive, empty, malformed and near-limit files, checked for validity and preservation, not byte counts.
