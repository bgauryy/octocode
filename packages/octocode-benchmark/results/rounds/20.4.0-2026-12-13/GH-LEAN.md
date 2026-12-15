# Octocode 20.4.0 and a lean GitHub CLI

For a narrow answer, an expert with `gh` can usually return less text. Octocode makes the path from a search to a cited implementation easier. Both tools found the requested facts on this pass. Neither demonstrated better overall answer quality.

This is a manual capability check, separate from the [30-question agent study](../20.4.0-2026-12-12/GITHUB-30.md). The [comparison method](../../../COMPARISONS.md#github-and-package-tools) calls for an expert baseline. We used a cached API client, narrow GraphQL selections, completeness guards, a saved result for the union, and a sparse clone. We also tried the shorter built-in commands.

## Live results

Each cell gives **Octocode / gh**. Times are one initial observation and one immediate repeat in milliseconds from the shell. The first native invocation includes starting its worker. Later invocations can reuse it. Each gh API command starts a new process with a ten-minute cache. Responses include standard output and error, including metadata, continuation handles and warnings. Token counts use o200k_base and include output only. The commands below let readers assess input complexity.

| ID | Requested evidence | Characters | Tokens | First ms | Repeat ms | Finding |
|---|---|---:|---:|---:|---:|---|
| Q1 | Vite default branch and license | 54 / 9 | 13 / 4 | 349 / 419 | 10 / 34 | Both gave main and MIT. gh wins on brevity. |
| Q2 | ripgrep paths containing fn main | 255 / 201 | 89 / 56 | 439 / 462 | 10 / 46 | Same seven paths. gh wins for paths alone. Octocode included the commit. |
| Q3 | Add fn run as an alternative | 366 / 269 | 131 / 78 | 489 / 513 | 11 / 42 | Same ten unique paths. Octocode handles merging and deduplication. gh reused the previous file list and sorted the union. |
| Q4 | Read the pinned main implementation | 1,233 / 1,118 | 310 / 271 | 368 / 317 | 10 / 33 | Lines 43–66 matched after normalizing line separators. Octocode included the doc line and the block range. The gh filter relies on a top-level closing brace in column one. |
| Q5 | Sibling names and sizes at that commit | 239 / 103 | 98 / 39 | 379 / 338 | 14 / 34 | Same six files and one directory. gh wins on brevity. Octocode included a summary and SHA. |
| Q6 | Three newest Vite PR numbers and titles | 383 / 212 | 120 / 48 | 484 / 391 | 14 / 32 | Same three PRs, 24422, 24421 and 24420. gh wins on brevity. Octocode included total, cursor and two dashes per row for unselected fields. |
| Q7 | Changed files and line deltas in Vite PR 24422 | 537 / 225 | 172 / 74 | 385 / 335 | 13 / 34 | Same four changes and counts. gh wins for file rows. Octocode added head and base commits, title, author, state and count. |
| Q8 | Sparse ripgrep checkout at 14.1.1 | 270 / 125 | 121 / 64 | 2,069 / 2,102 | 100 / 19 | Same peeled commit and identical globset subtree. Octocode supplied the checkout path and metadata. gh emitted an annotated-tag warning. Repeat semantics differ. |
| Q9 | Combine Q1 and Q6 | 437 / 221 | 133 / 52 | n/a / 385 | n/a / 36 | One gh GraphQL invocation returned the same facts as two Octocode calls. Octocode counts add Q1 and Q6. The calls could run concurrently. |
| Q10 | Read just main logic after Q4 | 464 / 536 | 158 / 142 | 46 / 33 | 11 / 34 | Both preserved the same logic for this Rust example. Octocode compact kept structural line numbers. The gh filter omitted line comments. |

On Q1–Q7 Octocode returned **933 tokens** versus **570** for the lean projections. The median initial invocation took 385 / 391 ms. Median repeat time was 11 / 34 ms. The mixed-task medians describe this sequence only. The sequence includes the incremental OR query. The clone and overlapping tasks are excluded. A repeat can be avoided entirely by retaining the previous answer.

A commit-aware gh search via the URLs below returned seven paths plus the SHA in 84 tokens. On a two-step search and pinned function read, that makes **399 / 355** reply tokens including the commit on both sides. No extra gh request for HEAD is required. Both alternatives had the same commit in this snapshot. A production union should group by repository, revision and path or revalidate mixed revisions before reading. A search result alone does not prove absence in unindexed files.

### What an agent has to write

Counting each displayed command line independently with o200k_base, excluding newlines and shell setup, gives 326 command tokens for Octocode and 567 for the cached gh API commands in Q1–Q7. Including initial replies gives **1,259 / 1,137** tokens. The advantage of shorter requests only partially offsets the extra reply text. For Q2 and Q4 with the shorter commit-aware gh built-in, command plus reply is **513 / 502** tokens. The useful difference is how much parsing and source-specific filtering the agent must get right. For Q6 and Q7 alone the replies differ by 170 tokens, 47% of the seven-task output gap. Start there.

These totals approximate one shell interaction per task. They exclude schema discovery, tool wrappers, system instructions, reasoning, and prompt caching. Substituting built-ins or retaining shell variables changes the input count. The ten-minute cache applies to the API commands only.

## Comparative ratings

These are provisional 1–10 engineering judgments about the **tested use case**, with no composite release score. Nine means strong with a small tradeoff. Eight indicates a meaningful cost or extra step. Seven indicates recurring orchestration work. The task rows above are the evidence. The full [rating rubric](../../../RATINGS.md) requires additional near misses, pagination and freshness checks for a release rating.

| Tool | Octocode | Lean gh | Evidence and deduction |
|---|---:|---:|---|
| ghSearchRepo | 8 | 9 | Q1 and Q9. Projected metadata is shorter in gh and can share a query with the PR list. |
| ghSearchCode | 9 | 8 | Q2 and Q3. Octocode accepts alternatives directly. gh needs a union and a URL projection for equivalent handoff. |
| ghStructure | 8 | 9 | Q5. An exact tree endpoint is economical when the path and revision are known. |
| ghGetFileContent | 9 | 8 | Q4 and Q10. An explicit block selector is easier to reuse than rules about indentation, braces and comments. |
| ghSearchHistory | 8 | 9 | Q6 and Q9. Total and continuation help deeper work but add substantial text to a top-three answer. |
| ghGetHistoryItem | 8 | 9 | Q7. An expert can project only the changed paths and counts. |
| ghCloneRepo | 9 | 8 | Q8. Octocode prepared a reusable checkout in one request. gh needed Git options and a separate sparse-checkout step. |

### What to improve first

1. **Projected history.** Title-only rows still contain two empty positions on both Vite and ripgrep. Preserve IDs, accurate totals and executable continuation, and remove placeholders in a version-compatible presentation. For file-only detail, preserve commit identity and measure the benefit of trimming repeated context.
2. **Search to source.** Keep path output cheap. Deduplicate hits and use the exact revision for follow-up blocks. Compare the cost of fetching a chosen hit with expanding all hits, including provider bytes and model-visible evidence. Avoid speculative content fetches.
3. **Provider batching.** For compatible reads with the same authorization and freshness requirements, test combining GraphQL selections. Keep per-item errors, retry accounting, cancellation and pagination independent. The combined Q9 request proves feasibility for this pair only.
4. **Model behavior.** Repeat the blind 30-question comparison with a new release and the same judge. Include both cached and fresh sessions. Record missed evidence, total input and output, tool failures and cost. The current per-call numbers cannot predict a whole agent bill.

## Scope and prior evidence

The [December 12 study](../20.4.0-2026-12-12/GITHUB-30.md#result) compared 30 questions. On the same morning judging panel, v20 scored 9.60 and gh 9.73. The evening v20 revision scored 9.70 against the earlier v20 on a different panel. Its 138 tool calls and 132 model calls compare with 204 and 155 in the gh run. The recorded costs were $2.18 and $1.91. Do not combine judge scores across panels. Those were different builds from the current CLI check.

The December 13 check used macOS arm64, gh 2.96.0 and native octocode-mcp 20.4.0+09c92cb5, SHA-256 `bfaea678ae3869d9542d3ddbc7ad2e0ca8010e9dc5bbbede4052da1f2cc41529`. Direct CLI text was judged manually. There was no paid model campaign. Native requests used a disposable home and socket directory. gh API timings used an isolated home with caching enabled. Q8 used a separate disposable checkout with the existing gh configuration. Q10 reused the gh download, and ran with a different HOME from the original native file read, so it is not part of the timing aggregate. Live results and timings can change. We counted visible text. HTTP transfer sizes, provider rate costs and peak memory were outside this comparison. No inference about universal reliability or speed follows from this one pass.

The previous native workflow checks covered all seven tool definitions, 128 visibility combinations and 799 release checks. Those are Octocode regression checks. They do not establish comparative superiority over gh.

## Reproduce the comparison

Use an authenticated GitHub CLI, an authenticated native Octocode CLI with cloning enabled and an empty working directory. The commands write a path list and a sparse checkout there. The first seven commands in each block are in table order. Measure each separately, then repeat it before advancing. For Q2 the measured run saved stdout for Q3. The example uses tee to also display the paths. For a new run, replace the pinned revision with the one returned by Q2 when it changes. Check that all matched URLs have the same commit before reusing it. The historical PR number is fixed, while live titles and diffs can change.

### Octocode Q1–Q8

~~~sh
octocode-mcp ghSearchRepo '{"queries":[{"owner":"vitejs","repo":"vite","operation":"get","fields":["defaultBranch","license"]}]}'
octocode-mcp ghSearchCode '{"queries":[{"owner":"BurntSushi","repo":"ripgrep","matchString":["fn main"],"fields":["path"],"limit":100}]}'
octocode-mcp ghSearchCode '{"queries":[{"owner":"BurntSushi","repo":"ripgrep","matchString":["fn main","fn run"],"fields":["path"],"limit":100}]}'
octocode-mcp ghGetFileContent '{"queries":[{"owner":"BurntSushi","repo":"ripgrep","ref":"3e85c6c148fdce38a99ceeb9d2780dc7b03b4a4f","path":"crates/core/main.rs","matchString":["fn main("],"block":true}]}'
octocode-mcp ghStructure '{"queries":[{"owner":"BurntSushi","repo":"ripgrep","ref":"3e85c6c148fdce38a99ceeb9d2780dc7b03b4a4f","path":"crates/core","maxDepth":1}]}'
octocode-mcp ghSearchHistory '{"queries":[{"owner":"vitejs","repo":"vite","operation":"pullRequest","limit":3,"fields":["title"]}]}'
octocode-mcp ghGetHistoryItem '{"queries":[{"owner":"vitejs","repo":"vite","number":24422,"operation":"pullRequest","sections":["files"]}]}'
octocode-mcp ghCloneRepo '{"queries":[{"owner":"BurntSushi","repo":"ripgrep","ref":"14.1.1","paths":["crates/globset"]}]}'
~~~

For Q10 add "view":"compact" to the Q4 query object. Q9 is the sum of Q1 and Q6 responses.

### GitHub CLI Q1–Q9

~~~sh
gh api --cache 10m graphql -f query='{repository(owner:"vitejs",name:"vite"){defaultBranchRef{name}licenseInfo{spdxId}}}' -q '.data.repository|[.defaultBranchRef.name,.licenseInfo.spdxId]|@tsv'
gh api --cache 10m 'search/code?q=%22fn+main%22+in%3Afile+repo%3ABurntSushi%2Fripgrep&per_page=100' -q 'if .incomplete_results or .total_count>(.items|length) then error("partial") else .items[].path end' | tee paths
gh api --cache 10m 'search/code?q=%22fn+run%22+in%3Afile+repo%3ABurntSushi%2Fripgrep&per_page=100' -q 'if .incomplete_results or .total_count>(.items|length) then error("partial") else .items[].path end' | sort -u - paths
gh api --cache 10m 'repos/BurntSushi/ripgrep/contents/crates/core/main.rs?ref=3e85c6c148fdce38a99ceeb9d2780dc7b03b4a4f' -H 'Accept: application/vnd.github.raw' |grep -n '^'|sed -n '/^[0-9]*:fn main(/,/^[0-9]*:}/p'
gh api --cache 10m 'repos/BurntSushi/ripgrep/git/trees/3e85c6c148fdce38a99ceeb9d2780dc7b03b4a4f:crates/core' -q 'if .truncated then error("partial") else .tree[]|[.path,(.size//"dir")]|@tsv end'
gh api --cache 10m graphql -f query='{repository(owner:"vitejs",name:"vite"){pullRequests(first:3,orderBy:{field:CREATED_AT,direction:DESC}){nodes{number title}}}}' -q '.data.repository.pullRequests.nodes[]|[.number,.title]|@tsv'
gh api --cache 10m graphql -f query='{repository(owner:"vitejs",name:"vite"){pullRequest(number:24422){files(first:100){pageInfo{hasNextPage}nodes{path additions deletions changeType}}}}}' -q '.data.repository.pullRequest.files|if .pageInfo.hasNextPage then error("partial") else .nodes[]|[.changeType[0:1],.additions,.deletions,.path]|@tsv end'
gh repo clone BurntSushi/ripgrep rip -- --quiet --depth 1 --branch 14.1.1 --filter=blob:none --sparse -c advice.detachedHead=false && git -C rip sparse-checkout set crates/globset && git -C rip rev-parse HEAD
gh api --cache 10m graphql -f query='{repository(owner:"vitejs",name:"vite"){defaultBranchRef{name}licenseInfo{spdxId}pullRequests(first:3,orderBy:{field:CREATED_AT,direction:DESC}){nodes{number title}}}}' -q '.data.repository|([.defaultBranchRef.name,.licenseInfo.spdxId],(.pullRequests.nodes[]|[.number,.title]))|@tsv'
~~~

For Q8 both checkouts had the same 11 tracked files under crates/globset at 4649aa9700619f94cf9c66876e9549d83420e16c. The gh repeat used a local status and HEAD check. It did not check the remote tag for changes. For Q10 append the following filter to the Q4 pipeline. It drops full-line Rust comments and is specific to this example.

~~~sh
| grep -v '^[0-9]*: *//'
~~~

### Shorter built-ins and commit-aware search

These alternatives reproduce the requested facts on this snapshot. The search needs only one request for both paths and revision here. The built-ins have different caching and completeness behavior from the timed API commands.

~~~sh
gh repo view vitejs/vite --json defaultBranchRef,licenseInfo -q '[.defaultBranchRef.name,(.licenseInfo.key|ascii_upcase)]|@tsv'
gh search code 'fn main' --repo BurntSushi/ripgrep --limit 100 --json path,url -q '([.[].url|split("/blob/")[1]|split("/")[0]]|unique[]),.[].path'
gh pr list -R vitejs/vite --state all -L 3 --json number,title -q '.[]|[.number,.title]|@tsv'
gh pr view 24422 -R vitejs/vite --json files -q '.files[]|[.changeType[0:1],.additions,.deletions,.path]|@tsv'
~~~
