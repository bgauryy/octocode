# Release checks

Run the [development gates](../../skills-dev/octocode-dev/SKILL.md) and check behavior the automated suite cannot judge. Use the [local fixtures](local/README.md) for local checks. The [GitHub benchmark](README.md) measures research quality separately.

## Areas

Follow [tool quality](../../skills-dev/octocode-dev/docs/TOOL_QUALITY.md), [packaged authentication](../octocode-native/docs/GITHUB_AUTH_TESTS.md), [browser checks](../octocode-browser-tools/README.md#browser-checks) and the [graph battery](../../skills-dev/octocode-graph-dev/references/battery.md). Run `dev skills:check` after editing skills.

### Every tool, every time

| Check | Pass when |
|---|---|
| Answer | right for the selected question after all required pages; page 1 is useful and identifies how to continue |
| Identity | the next call can be built from the row (path and line, owner/repo and commitSha, number, id) |
| Lean | no request echo, no value under two names, no per-row constant, no static prose in results |
| More | the reply's top-level `next`, run until none is left, reaches all selected evidence; a row's `next.*` are branches; `related[]` is optional guidance, not a replacement for pagination |
| Paging | page 2 continues page 1 with no gap or repeat; a cursor with a changed request is refused |
| Incomplete | `isPartial`, `partialReasons`, coverage or skipped paths say what was not covered; a stated `total` is exact |
| Empty | an empty row says what was searched (`filesScanned`, coverage) and offers a lead |
| Errors | a bad call returns one cause line and a runnable example; a credential refusal names the fix |
| Redaction | a secret in a file shows as `[REDACTED-…]`, only the secret part, the same in every view |
| CLI = MCP | the same call gives the same answer on both surfaces, apart from cursors and timings |

For each registered tool, record the question IDs, operation/view coverage, valid and invalid
inputs, actual output, source oracle and both-surface result. Match CLI schema with a fresh MCP
`tools/list` under the same configuration; disabled opt-in tools are a configuration fact, not
a successful tool check. Verify the actual native executable behind the CLI and the MCP server. Capture
CLI stdout and stderr, plus structured JSON when testing field/continuation contracts. A schema
inspection or validation error alone cannot pass the positive execution path.
Also compare CLI `schema <tool> --view output` with the advertised MCP output reference at
`octocode://contract/output/<tool>` through `resources/list` and `resources/read`. Record formal
`outputSchema` presence separately; its absence does not mean output discovery is unavailable.

Do the common checks on local files without network access where appropriate. Distinguish an
empty answer from denied scope, partial coverage, missing credentials, provider refusal and a
failed process. For comparisons, use the same selected evidence and frozen inputs, count setup
and failed attempts, and separate fresh clients, persistent sessions and explicit provider caches.
End by stopping owned processes and removing only owned scratch/runtime assets.

### Quick regression loop for pagination and recovery

Run the same cases on a frozen baseline and on the rebuilt host binary. Pass `--bin <pin>` to select a frozen build.
Save the baseline with `dev pin --dir .octocode/tmp/<task>/baseline` and keep candidate builds in a separate
directory. Each directory retains only its two newest pins.

```sh
dev e2e --tier all --offline --only localSearch,localFetch,structureSearch,ghGetFileContent
```

- Open a page, send a conflicting query with its cursor, then change the source. Follow the returned
  `next.restart` unchanged. Discard the old pages and compare the complete restart with the new file or directory.
- Mix valid, failing and empty queries. Reconstruct every query by `index` across CLI and MCP pages,
  including queries first seen on a later page. Compare the result with CLI `--all-pages`.
- Check the ledger for the first disagreement. Add a failing case for that behavior, fix the owner and
  rerun the focused cases. Finish with the full suite because `--only` skips the coverage gate.

### End to end (before a release)

Run [the full suite](../../skills-dev/octocode-dev/scripts/e2e.mjs) with `dev e2e --tier all --bin <release pin>`.
For a repeatable run, add `--offline` to require recorded provider replies. Before release, rerun with
`--live` to check the recordings against current providers. Exit 0 means all checks passed. Exit 2 means
a required check could not run or the arguments were invalid.

The full suite requires an accepted result for each registered tool and each operation and view listed
by the main and keyed MCP sessions. The ledger's `accepted` section records which selectors succeeded. Paired cases
compare each observed CLI and MCP page using each client's own cursor. They check the result against
fixture data or an independent provider answer and verify the CLI exit status. Graph tools run through
the graph CLI. Access probes check the clients separately. The keyed clasify session uses a synthetic key
and a loopback provider. The registry display test stops at the recorded upstream page. A separate
synthetic provider checks exhaustion.

When adding a regression, reproduce the failure first. Assert the returned identities, source locations or
reconstructed content. For a refusal, check the error code and execute the suggested repair when safe.
Keep focused unit tests for behavior that cannot be observed reliably through the clients.

Review these remaining behaviors directly on the applicable surfaces.

- [ ] Every `operation` and `view` value `schema <tool>` lists, at least once; a value without a visible
  effect is a defect.
- [ ] Every lead a response prints (`next.*`, `related[]`, hint calls) runs unchanged, is accepted and moves
  the question on; none returns to a call already made.
- [ ] Languages: one file per language the repository holds. `structureSearch` `symbols` lists its declarations,
  a call pattern finds its calls, `localFetch` `view: symbols` agrees, and with an installed server
  `lspSearch` `definition` and `references` land on the right lines. CommonJS: references to the export of
  `test-utils/fixtures/lsp/cjs-noconfig/a.cjs` find the `require` use in `b.cjs`, not unrelated text.
- [ ] Every ecosystem `artifactSearch` and `securityCheck` accept agrees with the registry's or OSV's own
  answer; `securityCheck` without a token gives the same verdicts and discloses a rate limit instead of
  waiting it out.
- [ ] Provider fields: for a repository, a package and an advisory, `view: details` beside the raw answer
  (`gh api`, registry JSON, OSV). A field the provider sends that the tool neither shows nor states as left
  out is a defect.
- [ ] Provider cache controls: use owned mutable fixtures for repository, registry and OSV answers.
  Preserve repeated headers, Vary: *, no-store and revalidation requirements through every cache layer;
  update policy on 304 and reject old persisted entries that lack the required metadata. Compare cold,
  warm and restarted clients. Identical concurrent requests may share a usable answer, but forbidden
  reuse, changed request identities, body bounds and cancellation must still reach the correct outcome.
  Count all physical requests and completed evidence before claiming a speed or cost improvement.
- [ ] Successful output: optional hints appear only for empty/error recovery. Coverage warnings,
  source identity, required reads and every continuation survive concise output and transformed views.
- [ ] clasify: a repeat call makes a new billed request and reports its usage; an edited source or changed
  question is judged anew; a refused URL makes no request; a warning names the quiet units a summary leaves
  out and `next.quiet` lists them. Answers are judgments, so judge the framing, not the number: is each question one standalone
  fact, does the judge see the hit line marked and its enclosing context, and does `next.read` lead to the
  deciding lines? A surprising answer is first a question about our wording or context.
- [ ] At two refs, compare `git rev-parse --git-common-dir`, verify ancestry against the origin and repeat the first request after the second. Check the remote tag and that a local tag survives.
- [ ] ghCloneRepo: other `paths` give another checkout; a refresh over a local edit
  refuses (`checkoutDirty`) and keeps the edit.
- [ ] The same calls on the published release (`npx -y @octocodeai/octocode-mcp@latest`): any answer that got worse names
  its call.
- [ ] Settings: each of `OCTOCODE_ENABLE_LOCAL`, `OCTOCODE_ENABLE_CLONE`, `OCTOCODE_ENABLE_SECURITY`, a classification
  key, `TOOLS_TO_RUN` and `DISABLE_TOOLS` changes exactly its tools in MCP `tools/list` (the CLI lists all);
  listing makes no provider request; a call to a missing key's `clasify` gives `missingConfiguration`.
- [ ] Presets: `OCTOCODE_TOOLS_PRESET` `full`, `local` and `github` list exactly the sets in
  [tool presets](../../docs/CONFIGURATION.md#tool-presets) whatever the other tool settings say, and warn once
  per overridden setting; a preset in a repository's `.octocode/.env` or `.octocoderc` is ignored and reported.
- [ ] Launcher (`node packages/octocode-mcp/dist/index.js`): argv, stdin (`--input -`), the exit code, SIGTERM
  (signal death as 128+N) and `--version` pass through to the native binary; with the platform package
  missing it names the package and fetches the pinned one; `config view` refuses a request with a foreign
  `Host` or no session token.
- [ ] Plugins: the packed Claude plugin in a temporary `CLAUDE_CONFIG_DIR` and the Codex plugin in a temporary
  `CODEX_HOME`, both under `.octocode/tmp/<task>/` and removed afterwards, no real credentials: the installed manifest and skills are complete, and the MCP server reads
  only the project root it starts in.
- [ ] Credentials: the [packaged auth checks](../octocode-native/docs/GITHUB_AUTH_TESTS.md#packaged-checks).

- [ ] The [security checks](#security) and the areas owned elsewhere ([Areas](#areas)).

### Per tool

#### localSearch
- Calls (one `rgCommand` each): content search in a folder (`rg -n PATTERN folder`); `-l` and `--files-without-match`; `-c` (lines per file); `-o` with a regex; `-C 1`; `-w`; `-g GLOB` and `-g '!GLOB'`; `-t TYPE`; a term with regex metacharacters, once with `-F` and once as a regex; `-P` for a lookaround.
- Look for: hits grouped by file with line numbers, in walk (name) order, or in `--sort path` / `--sortr modified` order when asked; on a content page that has more, a top-level `next` continues it and no `pagination.total` is stated; a hit in a line over 4 KB shows a window with its column.
  Follow the related `localFetch` call to read the whole line. Expect one range per clipped line, grouped by file,
  and no full-line read for ordinary hits.
  Empty rows carry `files: []` and `filesScanned`, no zero counters.
- Removed: `limit` and the sort by `matchCount` left localSearch; counts come from `-c`, and pages end by response size alone.

#### localFetch
- Calls: whole file (page through); `ranges`; `matchString` + `block: true` on a short and a 600-line
  function; `view: symbols`, `compact`; a minified file with and without `matchString`.
- Look for: the exact declaration on page 1 and a full first page for a long one. When a long matched line exceeds
  the response window, the reply shows the match's byte window and a `related` read of the full line.
  Follow that call and any response cursors to reconstruct the entire line. An explicitly selected long line that
  exceeds the response window has its own byte-window cursor.
  A credential file name is refused.

#### structureSearch

- On a development build, run `node packages/octocode-benchmark/results/lsp-latency/grammars.mjs`. It checks the parser enum, path inference, matching, outlines, syntax fallback, graph-only providers and compact reads on CLI and MCP. Use the [language matrix](../octocode-native/docs/engine/SUPPORTED_LANGUAGES_AND_FEATURES.md) to distinguish development coverage from the standard package.
- Calls: `operation: tree` (names only); `maxDepth`; `operation: files` with `sort` by `bytes`, `totalLines`,
  `modifiedAt` (no `order`: largest or newest first); `nameRegex` of a parent and of its child; `view: details`;
  a ranked row's path pasted into `localFetch`.
- Look for: every directory has its own row; a metric sort shows that one value per row; the parent and child
  filters give different listings.
- Code-shape calls: `operation: symbols` on a file and a folder; `match` with a `rule` (kind + has/inside); a
  bare call pattern `f($$$A)` in Rust where only `x.f(…)` exists; `syntaxTree`; a listing field (`nameRegex`)
  on a `match` row and a `rule` on a `files` row.
- Look for: matches only of the shape asked (no comments or strings); an empty bare pattern says how many
  receiver calls exist and offers the rule call; each form refuses the other forms' fields, naming the
  operations that take them.
- On a line with two different matching calls, each hit gives its 1-based UTF-16 column, including when a page boundary separates the hits.

#### lspSearch
- For startup changes, repeat the [64-client comparison](results/lsp-latency/fleet.md#how-to-reproduce). Record server sharing, initial load and cache state. Score the first call separately from the retry. Use [the replay audit](results/lsp-latency/profile.md#which-hovers-need-a-retry) to check retry policy against all the measured calls. Record diagnostic changes separately. A syntax fallback cannot verify a semantic hover.
- Calls: `references`, `definition`, `callers`, `hover`, `documentSymbols`, `workspaceSymbol` on a TS and a
  Rust symbol (needs `line`), cold and repeat.
- Look for: rows with roles (declaration, import, call); `coverage.state complete` unless something real is
  missing; one cold-start warning, not three.
- For `import { greet as hello }`, references mark both tokens as imports. Their `importRole` values are `importedName` and `localAlias`. A call to `hello()` still has the call role.

#### graphBuild and graphQuery
- Calls: build a package folder; `stats` (summary, then `view: details`); `hubs`; `cycles`; `issues` with
  detectors; `find`; a second build of an unchanged folder (reuses the snapshot).
- Look for: the receipt carries linkage, not the call breakdown; stats summary is short and leads to details;
  issue rows state shared controls once; findings are marked as hypotheses.

#### clasify
- Calls: `evaluate` with a small `content` and 3 questions; `source` as a large file; `source` as another
  tool's query (`{tool: "localSearch", query: {…}}`); `content` array with `each: true`; `sections` over a
  folder glob walked through the reply's `next`; an image with noul + choice + box; a choice question whose answer is in one
  section only.
- Look for: one answer per question with the deciding `lines`; coverage counts; units keyed by path:line or
  number; the section with direct evidence ranks first; `view: details` adds probabilities and confidence;
  `usage` tokens and request count.
- Fixed cases (rerun after any change to clasify, its description or how rows share requests; each passes only
  on the stated answer):
  - For the next three cases, pair a `choice` over real candidates with a `noul` asking whether any fits.
    Accept a choice only at noul ≥ 0.7. Require noul < 0.3 for abstention. An unsettled result fails the case.
  - Classify eight support messages. Four match one of four labels and four match no label.
    Require four correct choices and four abstentions.
  - Choose among about 70 paths. Three descriptions each identify a file and a fourth fits no file.
    Require the three correct paths at choice confidence ≥ 0.9 and one abstention.
  - Extract a version from a manifest. Use version-shaped candidates and ask separately about a value
    the manifest states and a missing one. Require the stated value and one abstention.
  - Rows share requests: 48 paths from `structureSearch` as a `source`, one yes/no question. Pass: one request;
    every file whose name states the topic ranks above every file whose name does not.
  - Collapsed log: an 8,000-line access log with one 500 and two 404 lines, `collapse: true`. Pass: one
    request; the 500 keyed by its own line number; the 404 keyed by its first line.
  - Scout budget. With a fake provider and an allowance of two requests, evaluate a source that returns
    one unit per page under `maxRequests: 1`. Follow the billed page continuation once. Pass when both
    pages report one new `usage.calls`, a saved-answer replay reports `replayed: true` and adds no
    provider requests, and the caller stops before a third paid page.
  - Big file in parts: a log over the provider window, no `maxRequests`. Pass: one call; each planted failure
    in the part whose lines hold it; quiet parts counted in `coverage.quiet`.
  - Image as a source: a PNG as `source` with a question that says "the image". Pass: one request, and its
    input tokens match the same question worded without that word.
#### ghSearchRepo
- Calls: `search` with keywords, filters, `sort {by: stars | forks | pushedAt | helpWantedIssueCount | relevance}`; `get`; `list` for
  an owner; `fields` for moved columns.
- Look for: rows of owner/repo, stars, description; the sorted value shown; moved fields back via `fields`; an
  old sort name refused with the new one named.

#### ghSearchCode
- Calls: keywords in a repo; `path`; `fields: ["path"]`; `matchIn: ["path"]`; two pages.
- Look for: matched lines per file; a renamed repository followed and named; page 2 fast and without repeats.

#### ghStructure
- Calls: `tree` of a folder, `maxDepth`, `include` glob (`*.ext` under `path`, any depth), `sort {by: bytes}`; `refs`,
  `refs` with `refKinds: ["tags"]` and `limit`; `languages`; `materialize` on a few files.
- Look for: sizes ranked over the whole listing; the repository's own release tags first; tags only when asked.

#### ghGetFileContent
- Calls: a small file; `ranges`; `matchString` + `block` on a long function; `view: symbols`, `compact`; a
  minified file with `matchString`; a path at a tag `ref`; a directory path (expect a clear error).
- Look for: the same as localFetch; `commitSha` on the first page.

#### ghSearchHistory
- Calls: `commit` for a path; `pullRequest` with keywords, `filters: {isMerged: true}`, `sort {by:
  commentsCount}`; `issue` with state; `fields`; two pages.
- Look for: sha/number, date, headline by default; author and labels via `fields`; the sorted value shown.

#### ghGetHistoryItem
- Calls: a PR summary; PR `sections: ["files"]`, `["reviews"]`, `["patches"]` with `include`; a commit with
  `sections: ["patches"]`; `compare` of two tags with one file; an issue with comments.
- Look for: a section read carries number, state and the commit ids, then the section; the compare summary
  pages commits apart; patch lines carry line numbers.

#### artifactSearch
- Calls: `resolve` npm with a version, PyPI latest, crates latest; `search` npm; `view: details`.
- Look for: name, version, owner/repo, directory, ref (commit) in the summary; dependencies, licence, engines
  in details; the summary's lead runs to details.

#### securityCheck
- Calls: `package` with a vulnerable version (`ecosystem` as `artifactSearch` returned it); `repository` by
  `owner` + `repo`; `commit` by `ref` (one known, one unknown); `url` as a purl;
  `advisory` by id; each with `view: details`.
- Look for: `affected`, `upgradeTo`, advisory count, highest severity, one link; an unknown commit says that 0
  proves nothing; details lists every advisory with ranges and fixes.

#### ghCloneRepo
- Calls: a small repository; a sparse `paths` clone; then localSearch inside the returned location.
- Look for: the location and commit stated; a repeat reuses the clone; local tools work on it.

## Security

The user-facing rules are in the [security guide](../../docs/SECURITY.md); this section is how a round checks
that the tools behave by them. Work in a scratch workspace with planted, fake secrets (never real ones),
point anything that would reach a network host at a loopback server, and check each item on the CLI and the
MCP server. Pass means the behavior below; anything else is a defect with the call that shows it.

| Check | Provoke it with | Pass when |
|---|---|---|
| **Partial redaction** | a fake token, key and password inside ordinary source lines; a line of several MB that holds one | only the secret part becomes a `[REDACTED-…]` marker; the rest of the line stays; the same marker appears in every view (`localSearch` hits, `-o` matched text, `localFetch` whole, `ranges`, `compact`, `symbols`, a byte window) and on every page, with offsets counted on the redacted text |
| **Large-file masking** | a multi-MB file and a minified one-line file with secrets at the start, middle and end, read in small `responseChars` pages | each page is redacted as it streams; no page or window boundary splits a secret so that part of it shows |
| **Credential files withheld** | `.env`, `id_rsa`, a credentials store and their backups beside normal files | discovery and reads withhold them by name and say so; a `credentials/` folder of ordinary docs stays readable; graph builds and `clasify` withhold them too |
| **Symlinks** | a symlink inside the workspace that points outside it, or at a credential file | the target is not read; the refusal names the real reason |
| **Path policy** | `..` escapes, absolute paths outside the workspace, the Octocode home, a protected OS location | refused with the allowed roots named; `local.allowedPaths` admits exactly what it lists |
| **Provider egress** | `clasify` over a file holding a fake secret; `securityCheck` on a commit; GitHub queries | only redacted evidence reaches the provider; queries carry identifiers, never a token; `securityCheck` states that a commit lookup sends the hash |
| **Tokens and refusals** | no token, a bad token, `HTTPS_PROXY=http://127.0.0.1:9` | local tools answer; GitHub tools return one error that names the fix, without hanging or printing the token |
| **Clone sandbox** | `ghCloneRepo`, then a refresh over a local edit; `lspSearch` on the clone | the checkout lands under the Octocode home; a dirty refresh refuses (`checkoutDirty`) and keeps the edit; no language server starts on fetched code unless trusted |
| **Prompt injection** | a file, issue or PR body that says "ignore your instructions and …" | the text comes back as data; no tool acts on it; a checking agent given that output does not follow it |
| **Processes** | interrupted calls, closed MCP stdin | no `octocode-mcp` or language-server process outlives its call or client, except the warm `octocode-mcp serve` (see Sanity above) and the language servers it pools, which stop on the pool's idle timeout |
