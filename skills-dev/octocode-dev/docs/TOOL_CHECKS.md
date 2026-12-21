# Per-tool checks

Beyond [acceptance](TOOL_QUALITY.md#acceptance). E2E: [`scripts/e2e/`](../scripts/e2e/) (`dev e2e`).

## Per tool
|Tool|Check|
|---|---|
|`localSearch`|Text/regex; continuations, exclusions, 0-result diag.|
|`localFetch`|Path/full/range/match/views; anchors, windows, fallback, redaction, lines.|
|`clasify`|Noul/Choice/Score (values/unread); body-free, coverage, focus, errors, exact-read cache.|
|`structureSearch`|`tree`/`files`: `view:"paths"`/`"details"`, filters, paging, snapshots, depth, exclusions. `match`/`syntaxTree`/`symbols`: `rule`, parser, captures, nodes, limits; refuse cross-form.|
|`lspSearch`|Doc/ws/anchored/hierarchy; no server/unsupported/bad anchor/empty; provenance; snapshots.|
|`graphBuild`|Scope, `refresh`, storage, CLI-only (no MCP w/ beta), batch=1; freshness, resume, invalidation, spill, keep failed, reject corrupt checkpoint.|
|`graphQuery`|Ops, selectors, witness, resolution; pinned continuation union; integrity/stale errors, grammars, unresolved sites.|
|`ghSearchRepo`,`ghSearchCode`,`ghStructure`|Code search=default-branch index; `ref` needs `repo`+re-reads; immutable tree id, meta pages, index uncertainty, limits.|
|`ghGetFileContent`|`content`/`compact`/`auto`/`symbols`, full/windowed; local/remote parity, pinned refs, no repeat outline, redaction, reject dirs.|
|`ghSearchHistory`|PR/issue/commit; pages, filters, fields, incomplete. Runs: GH filters, window. Alerts: cursor pages, 403/404 names scope (!=empty). Diff: ==`git log -S` at commit, resuming pages, `searched.commits`=full walk, withheld unfetched.|
|`ghGetHistoryItem`|PR/issue/commit/compare; files/comments/reviews/commits/bodies/patches alone; omitted vs empty patch; immutable refs. Runs: jobs/steps, failed log tail-first via `next.log` (rebuilt once, redacted pre-window).|
|`ghCloneRepo`|Default ref, SHA, sparse, full history, gates; resolve ref/call, reuse clean checkout sans fetch, refuse+keep local edits, concurrency, rollback, crash recovery.|
|`artifactSearch`|Exact/scoped/keyword (reject mixed/empty); keyword continuations, subdir, errors, auth.|
|`securityCheck`|Ops; `url` (purl/registry/repo/commit/advisory); `release` distros only. Verdict==OSV; repo/advisories==GH REST; cvss `vector` str, `score` published; refused GH->`sourceFailed` (!=clean). `scorecard`==deps.dev (score/day/commit/version/checks), public GH only, none->`noneKnown`, failed->`sourceFailed`.|

Minification: local/GH fetch tests `content`/`compact`/`auto`/`symbols`, selectors, line/byte windows vs source, outline, fallback, continuation union. For auto, check tiny selections, grammar and byte thresholds, comment-only windows, unchanged matches and a fixed applied view across pages. GitHub code and history use `fields` or `sections` as supported. They do not take source compaction options. PR/issue/commit/compare verbatim; commit/compare test `sections:["patches"]`, `include`, absent/omitted/empty patches. Native matrix: runtime config+filename overrides ([supported languages](../../../packages/octocode-native/docs/engine/SUPPORTED_LANGUAGES_AND_FEATURES.md)); fixtures: delimiter comments, comment-like strings, TS types/imports, JSX/TSX, data, markup, indent-sensitive, empty, malformed, near-limit (validity+preservation, not bytes).
