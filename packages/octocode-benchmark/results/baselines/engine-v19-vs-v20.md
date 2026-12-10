# Engine cost per tool: `v19.1.0` vs local `v20.4.0`

This baseline compares what one tool call costs the server: CPU (retired instructions), peak memory and wall time. Every tool kind both versions have gets one flow, measured on its first call on a fresh server and on a repeat of that call. MCP startup is measured too. It measures no model and no answer quality; those are in the [per-question baselines](../README.md#per-question-baselines-tracked).

- **v19:** published `octocode-mcp@19.1.0` (npm `latest`; integrity `sha512-PqOjDK7q…OhPQ==`; native engine `@octocodeai/octocode-engine-darwin-arm64@19.1.0`), running on Node `v26.4.0`.
- **v20:** local `octocode-mcp 20.4.0+49f2e3c1`, release profile, binary SHA-256 `56037cdacca90ce63be946014683c50d6507819e4a8ee236c59759df1e02f86e`.
- **Host:** Apple M2 Pro, 12 cores, 32 GiB, macOS `26.5.2`, `2026-12-10`.
- **Order:** the two versions ran alternately, flow by flow. The GitHub and package flows ran while another build was running; the local, LSP and startup flows ran on an idle machine.

## Result

Retired instructions: the minimum over 3 reps, each on a fresh server and home. The LSP rows include the language server each version starts (see [Not comparable](#not-comparable)).

| Flow (v20 tool · *v19 tool*) | First call, v19 → v20 | Repeat call, v19 → v20 |
|---|---|---|
| **MCP startup** (spawn → `initialize` → `tools/list`), median of 15 | **483 → 32 ms** (15× faster) · 2,689M → 146M instructions · peak 83–86 → 10 MB | — |
| structureSearch tree `crates`, depth 2 · *localSearch tree* | 1,839M → 77M (**24× less**) | 53M → 6.5M (**8.1× less**) |
| structureSearch files `crates/tool-local/src` · *localSearch files* | 1,834M → 72M (**25× less**) | 142M → 13M (**11× less**) |
| localSearch `fn ` in `crates/tools-shared/src` · *localSearch text* | 6,811M → 351M (**19× less**) | 4,808M → 49M (**98× less**) |
| localSearch `CpuBudget` over `crates`, files view · *localSearch text, files view* | 6,055M → 6,492M (**+7%**) | 3,802M → 236M (**16× less**) |
| astSearch `Arc::new($X)` in `crates/engine/src` · *localSearch structural* | 10,122M → 1,531M (**6.6× less**) | 8,206M → 146M (**56× less**) |
| localFetch lines 1–120 · *localGetFileContent startLine/endLine* | 369M → 7.9M (**47× less**) | 369M → 2.7M (**134× less**) |
| localFetch matchString ±5 lines · *localGetFileContent matchString* | 43M → 19M (**2.3× less**) | 37M → 2.4M (**15× less**) |
| localFetch symbols outline · *localGetFileContent minify: symbols* | 169M → 18M (**9.2× less**) | 84M → 2.7M (**30× less**) |
| lspSearch documentSymbols, TS · *lspGetSemantics documentSymbols* | 1,744M → 2,042M (**+17%**; server only 1,744M → 211M) | 76M → 32M (**2.4× less**) |
| lspSearch references, TS · *lspGetSemantics references* | 29,950M → 5,109M (**5.9× less**) | 1,621M → 79M (**20× less**) |
| lspSearch callers, TS · *lspGetSemantics callers* | 29,480M → 5,366M (**5.5× less**) | 852M → 78M (**11× less**) |
| ghSearchCode `router` in expressjs/express `lib` · *ghSearch code* | 1,973M → 67M (**29× less**) | 33M → 4.8M (**6.8× less**) |
| ghGetFileContent lines 1–120 at a SHA · *ghGetFileContent startLine/endLine* | 2,088M → 40M (**52× less**) | 61M → 2.1M (**29× less**) |
| ghStructure tree `lib` at a SHA · *ghSearch tree* | 2,096M → 35M (**60× less**) | 26M → 1.8M (**14× less**) |
| ghSearchRepo `http router`, JavaScript, by stars, 10 · *ghSearch repositories* | 2,162M → 68M (**32× less**) | 119M → 8.1M (**15× less**) |
| ghSearchHistory merged PRs `router`, 10 · *ghSearchHistory pullRequests* | 2,536M → 67M (**38× less**) | 164M → 15M (**11× less**) |
| ghGetHistoryItem PR #6417 · *ghGetHistoryItem pullRequest* | 2,074M → 59M (**35× less**) | 51M → 3.3M (**15× less**) |
| artifactSearch npm resolve `zod` · *npmSearch packageName* | 2,085M → 55M (**38× less**) | 42M → 2.2M (**19× less**) |
| artifactSearch npm search `schema validation`, 10 · *npmSearch keywords* | 2,245M → 128M (**17× less**) | 151M → 17M (**9.0× less**) |

Wall time, peak footprint and reply size. Wall time is the minimum over 3 reps. Peak is the server's lifetime peak footprint at the end of the flow. On GitHub and package flows, wall time is mostly network.

| Flow | First call wall, v19 → v20 | Repeat wall, v19 → v20 | Peak, v19 → v20 | Reply chars, v19 → v20 |
|---|---|---|---|---|
| structureSearch tree | 0.18 → 0.01 s | 0.01 → 0.00 s | 95 → 27 MB | 1,800 → 1,579 |
| structureSearch files | 0.17 → 0.01 s | 0.02 → 0.00 s | 95 → 28 MB | 3,609 → 7,571 |
| localSearch `fn ` | 0.74 → 0.01 s | 0.56 → 0.00 s | 112 → 41 MB | 8,013 → 6,121 |
| localSearch `CpuBudget` over `crates`, files view | 0.28 → 0.15 s | 0.09 → 0.02 s | **97 → 143 MB** | 1,000 → 262 |
| astSearch `Arc::new($X)` | 0.35 → 0.05 s | 0.17 → 0.01 s | 118 → 77 MB | 8,044 → 5,081 |
| localFetch lines 1–120 | 0.03 → 0.00 s | 0.04 → 0.00 s | 79 → 24 MB | 5,215 → 4,497 |
| localFetch matchString | 0.01 → 0.00 s | 0.01 → 0.00 s | 79 → 24 MB | 949 → 776 |
| localFetch symbols | 0.02 → 0.00 s | 0.01 → 0.00 s | 81 → 24 MB | 2,157 → 1,939 |
| lspSearch documentSymbols | 0.16 → 0.06 s | 0.01 → 0.00 s | 92 → 27 MB | 3,222 → 914 |
| lspSearch references | 1.53 → 0.67 s | 0.08 → 0.01 s | 98 → 68 MB | 3,207 → 1,797 |
| lspSearch callers | 1.50 → 0.66 s | 0.05 → 0.01 s | 97 → 63 MB | 2,778 → 1,108 |
| ghSearchCode | **0.66 → 1.70 s** | 0.00 → 0.00 s | 97 → 32 MB | 1,551 → 1,219 |
| ghGetFileContent | 1.05 → 0.34 s | 0.01 → 0.00 s | 98 → 27 MB | 3,421 → 3,278 |
| ghStructure tree | 0.47 → 0.32 s | 0.00 → 0.00 s | 97 → 27 MB | 1,030 → 299 |
| ghSearchRepo | **1.14 → 1.61 s** | 0.01 → 0.00 s | 99 → 28 MB | 6,331 → 1,503 |
| ghSearchHistory | 1.44 → 0.69 s | 0.02 → 0.00 s | 104 → 28 MB | 3,116 → 1,116 |
| ghGetHistoryItem | 0.63 → 0.40 s | 0.01 → 0.00 s | 99 → 28 MB | 3,309 → 545 |
| artifactSearch resolve | 0.36 → 0.29 s | 0.01 → 0.00 s | 99 → 27 MB | 781 → 222 |
| artifactSearch search | 0.43 → 0.25 s | 0.02 → 0.00 s | 105 → 31 MB | 6,846 → 1,662 |

Where v20 does not win:

- **Whole-tree search:** localSearch `CpuBudget` over all of `crates` costs 7% more instructions on its first call, and its peak is 143 MB against 97 MB. Its repeat call is 16× cheaper.
- **documentSymbols:** this flow costs 17% more in total on its first call. v20 starts its TypeScript language server for it, while v19 answers from its own parser (next section).
- **Two GitHub searches:** ghSearchCode and ghSearchRepo take 0.5–1.0 s longer on their first call, with 29–32× fewer instructions. The extra time is network: the instruction counts rule out CPU. The extra requests behind it are not yet identified; ghSearchCode states the default branch's `commitSha` and v19 does not, which is one candidate.
- **No failures on either side:** 0 errors and 0 rate-limited calls in every rep of both versions.

## Method

- **Counters:** `proc_pid_rusage` (`RUSAGE_INFO_V4`) on the server process gives retired instructions and lifetime peak footprint. Instructions are taken around each `tools/call`. A busy machine changes wall time, not the instruction count.
- **One rep:**
  1. Start a fresh `OCTOCODE_HOME` with memory storage and a fresh server over stdio. v19 starts through a script that `exec`s `node dist/index.js`, so the pid stays the server's.
  2. `initialize`, then one warm-up call: a 3-line read of an unrelated file.
  3. Measure the flow's first call.
  4. Wait until the server's CPU goes quiet (under 2M instructions per 200 ms, at most 10 s), so background saves and index builds are not counted against the repeat.
  5. Measure the same call again (the repeat).
  6. Stop the server.

  Each cell is the minimum of 3 reps.
- **Language servers:** LSP rows also count every child process the server started (language server, helpers): the instructions each child retired during the call. They are read while the children are live, so a child that exits during the call is not counted.
- **Same page:** v20 pages at 8,000 chars a query by default; v19 is capped to the same page with `responseCharLength: 8000`. Each flow asks both versions for the same evidence: same path or repository, same pattern, same row limit. Reply chars are in the table above.
- **Environment:** Neither side got the user's environment or tokens, except a GitHub token passed as `GITHUB_TOKEN` to both.
  - v19: `ENABLE_LOCAL=true` and `DISABLE_TOOLS=localAnalyzeGraph` (8 tools).
  - v20: `OCTOCODE_ENABLE_LOCAL=true`, and `OCTOCODE_LSP_AUTO_INSTALL=off` with `OCTOCODE_LSP_PREWARM=off` so the language server starts on the call (12 tools; clasify and securityCheck off).
- **Pacing:** GitHub search reps were 7 s apart.

### Flows

Local flows run from `packages/octocode-native` of this repository at the build's commit; LSP flows run from the repository root. GitHub flows read `expressjs/express` at `v5.2.1` (`dbac741a49a5a64336b70c06e85c2e2706e36336`); code and repository searches read the default branch, as GitHub search does.

| Flow | v19 query | v20 query |
|---|---|---|
| structure tree | `localSearch {operation: tree, path: crates, maxDepth: 2}` | `structureSearch {operation: tree, path: crates, maxDepth: 2}` |
| structure files | `localSearch {operation: files, path: crates/tool-local/src}` | `structureSearch {operation: files, path: crates/tool-local/src}` |
| text search | `localSearch {operation: text, searchText: "fn ", regex: fixed, path: crates/tools-shared/src}` | `localSearch {matchString: ["fn "], path: crates/tools-shared/src}` |
| whole-tree files view | `localSearch {operation: text, searchText: CpuBudget, regex: fixed, resultView: files, path: crates}` | `localSearch {matchString: [CpuBudget], view: files, path: crates}` |
| structural | `localSearch {operation: structural, pattern: "Arc::new($X)", langType: rust, path: crates/engine/src}` | `astSearch {operation: match, rule: {pattern: "Arc::new($X)"}, include: ["*.rs"], path: crates/engine/src}` |
| fetch range | `localGetFileContent {path: crates/engine/src/cpu.rs, startLine: 1, endLine: 120}` | `localFetch {path: …, ranges: [{startLine: 1, endLine: 120}]}` |
| fetch match | `localGetFileContent {path: …, matchString: "fn host_cores", contextLines: 5}` | `localFetch {path: …, matchString: ["fn host_cores"], contextLines: {before: 5, after: 5}}` |
| fetch symbols | `localGetFileContent {path: …, minify: symbols}` | `localFetch {path: …, view: symbols}` |
| LSP documentSymbols | `lspGetSemantics {uri: packages/octocode-graph/src/algorithms.ts, type: documentSymbols}` | `lspSearch {operation: documentSymbols, path: …}` |
| LSP references | `lspGetSemantics {uri: …, type: references, symbolName: scc, lineHint: 12}` | `lspSearch {operation: references, path: …, symbolName: scc, line: 12}` |
| LSP callers | `lspGetSemantics {uri: …, type: callers, symbolName: scc, lineHint: 12}` | `lspSearch {operation: callers, path: …, symbolName: scc, line: 12}` |
| code search | `ghSearch {operation: code, keywords: [router], owner, repo, path: lib}` | `ghSearchCode {keywords: [router], owner, repo, path: lib}` |
| file range | `ghGetFileContent {path: lib/application.js, branch: <sha>, startLine: 1, endLine: 120}` | `ghGetFileContent {path: lib/application.js, ref: <sha>, ranges: [{startLine: 1, endLine: 120}]}` |
| tree | `ghSearch {operation: tree, branch: <sha>, path: lib, maxDepth: 1}` | `ghStructure {operation: tree, ref: <sha>, path: lib, maxDepth: 1}` |
| repositories | `ghSearch {operation: repositories, keywords: [http, router], language: javascript, sort: stars, pageSize: 10}` | `ghSearchRepo {operation: search, keywords: [http, router], filters: {language: javascript}, sort: {by: stars}, limit: 10}` |
| PR search | `ghSearchHistory {operation: pullRequests, keywords: [router], state: merged, pageSize: 10}` | `ghSearchHistory {operation: pullRequest, keywords: [router], filters: {isMerged: true}, limit: 10}` |
| PR | `ghGetHistoryItem {operation: pullRequest, number: 6417}` | `ghGetHistoryItem {operation: pullRequest, number: 6417}` |
| npm package | `npmSearch {packageName: zod}` | `artifactSearch {operation: resolve, ecosystem: npm, packageName: zod}` |
| npm search | `npmSearch {keywords: [schema, validation], pageSize: 10}` | `artifactSearch {operation: search, ecosystem: npm, keywords: [schema, validation], limit: 10}` |

## Not comparable

- **One-sided tools:** tools only one version has are left out: v20's clasify, securityCheck and graph tools, and v19's localAnalyzeGraph. astSearch is included only as the counterpart of v19's structural `localSearch`; v20's directory-wide `symbols` operation has no v19 counterpart. Tool names map in [release-notes-v18-v20.md](release-notes-v18-v20.md).
- **Startup runtime:** v19 is a Node process that loads its native engine as an addon; v20 is one native binary. Startup and every first call include each runtime's own loading. On v19, the first call of each GitHub or package flow costs about 2.0G instructions, mostly Node loading its network stack.
- **Language servers:** each version starts its own TypeScript language server.
  - v19 runs `typescript-language-server` with `tsserver`, and its `typingsInstaller` ran `npm install types-registry@latest`. That is about 28G instructions on a references or callers first call.
  - v20 runs `tsgo --lsp` from the repository's `node_modules`: about 2.7G.
  - v19 answers documentSymbols from its native parser (`source: native`, syntactic). v20 asks the language server, so its documentSymbols row counts 1.8–2.3G for the server's start.
- **Answer shapes differ:** v20's replies are smaller for the same rows (reply chars above). A row count, not a byte count, is the shared unit.
