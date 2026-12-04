# v19 vs v20, GitHub and local tools: 68 research questions

The upgrade guide with these results is [Octocode 20](../../../../../docs/V20.md#results). This round compares only
the tools both versions have: GitHub tools and local tools. v20's `securityCheck` and `clasify`, which v19 lacks, are
off, and so is package search on both sides (v19 `npmSearch`, v20 `artifactSearch`). The two workflows that ask for a
package's security advisories (W1, W6) are left out. It replaces the
[earlier isolated round](../20.0.0-2026-12-02-v19-v20-isolated/README.md), which had those tools on, and every older
v19 vs v20 number.

**Second run:** [20.0.0-2026-12-02-v19-v20-shared-tools-2](../20.0.0-2026-12-02-v19-v20-shared-tools-2/README.md) repeats this round on a newer v20 build,
and the upgrade guide reports that run. This record stays as the first run.

## Result

v20 answered better and for less. On 68 questions it scored 9.17 against v19's 8.82 (9 wins, 1 loss, 53 ties, 5
unresolved). It cost $3.59 against $5.16 (per question 0.68×, 95% interval 0.62–0.73), read half the input tokens per
question (median), took a third less time per question (median) and failed 5% of its tool calls against 19%.

| All 68 questions | v19 (19.1.0) | v20 (20.0.0 release build) |
|---|---:|---:|
| Tools listed | 8 | 12 |
| Answer quality, mean (0–10) | 8.82 | **9.17** |
| Answers scored 10 | 30 | **34** |
| Answers scored 8 or more | 57 | **64** |
| Against the other: won / tied / lost / unresolved | 1 / 53 / 9 / 5 | **9** / 53 / 1 / 5 |
| Facts on the 43 answers with a fact key: right / missing / wrong / unsupported | 264 / 48 / 4 / 9 | **272 / 47 / 1 / 5** |
| Failed tool calls | 55 of 291 (19%) | **11 of 232 (5%)** |
| Time per question, median | 19.6 s | **13.2 s** |
| Tool time per question, median | 3.2 s | **1.1 s** |
| Input tokens per question, median | 138.4k | **69.5k** |
| ↳ new input, median | 7.6k | **4.8k** |
| ↳ cached re-reads, median | 131.8k | **64.4k** |
| Output tokens per question, median | 1.8k | **1.3k** |
| Reply characters, all questions | 0.97M | **0.58M** |
| Model cost, 68 questions | $5.16 | **$3.59** |

## By question set

| | v19 | v20 |
|---|---:|---:|
| **30 GitHub questions** | | |
| Answer quality, mean | 8.22 | **8.57** |
| Answers scored 10 / 8 or more | **6** / 21 | 4 / **27** |
| Won / tied / lost / unresolved | 1 / 19 / 6 / 4 | **6** / 19 / 1 / 4 |
| Facts right / missing / wrong / unsupported (30 answers) | 223 / 46 / 4 / 9 | **232 / 44 / 1 / 5** |
| Failed tool calls | **2 of 106** | 4 of 122 |
| Calls per question | **3.5** | 4.1 |
| Time per question, median | 22.9 s | **17.1 s** (15.4 s without quota waits) |
| Input tokens, median (new / cached) | 104.7k (8.1k / 96.6k) | **76.1k (7.6k / 66.4k)** |
| Output tokens, median | 1.8k | **1.4k** |
| Cost, 30 questions | $2.39 | **$1.93** (0.80×, 0.72–0.90; lower on 22 of 30) |
| **30 questions on code on disk** | | |
| Answer quality, mean | 9.50 | **9.82** |
| Answers scored 10 / 8 or more | 21 / 29 | **26 / 30** |
| Won / tied / lost / unresolved | 0 / 26 / 3 / 1 | **3** / 26 / 0 / 1 |
| Facts right / missing (13 answers with a fact key) | **41 / 2** | 40 / 3 |
| Failed tool calls | 46 of 134 | **5 of 73** |
| Calls per question | 4.5 | **2.4** |
| Time per question, median | 17.5 s | **9.9 s** |
| Input tokens, median (new / cached) | 139.9k (6.5k / 132.6k) | **67.9k (4.2k / 63.8k)** |
| Output tokens, median | 1.7k | **1.0k** |
| Cost, 30 questions | $1.78 | **$1.04** (0.58×, 0.53–0.63; lower on 30 of 30) |
| **4 GitHub workflows (W2–W5)** | | |
| Answer quality, mean | 8.75 | **9.25** |
| Won / tied / lost | 0 / 4 / 0 | 0 / 4 / 0 |
| Cost | $0.41 | **$0.24** (0.68×, 0.34–1.11) |
| **4 workflows on disk (W7–W10)** | | |
| Answer quality, mean | 8.25 | **8.75** |
| Won / tied / lost | 0 / 4 / 0 | 0 / 4 / 0 |
| Failed tool calls | 7 of 29 | **2 of 22** |
| Tool time per question, median | **8.7 s** | 9.4 s |
| Cost | $0.58 | **$0.38** (0.62×, 0.46–0.83) |

- **Wins.** v20 won GitHub Q4, Q14, Q16, Q22, Q27 and Q29 and disk Q8, Q16 and Q23, in both gradings. On Q14 v19
  again placed `vite` under `dependencies` from a line in `devDependencies` (2.5 against 9). On disk Q8 v19 put a
  `NewRangeQuery` call at `test.go:1810` in the wrong function (6 against 10).
- **Loss.** GitHub Q28, Hermes agent memory (9 against 6.5): v20 said it had not read the summarization code and
  inferred how the history is bounded from file and parameter names, so two facts count as unsupported.
- **Unresolved.** GitHub Q7, Q23, Q26 and Q30 and disk Q21: the two gradings picked different winners, so the score is
  their mean and no win counts.
- **Failed calls.** v20's 11: 3 patterns it could not use (2 `matchString`s matching a line break without `multiline`,
  1 Rust fragment that does not parse), 3 calls to a tool name the server does not have (`structureSearch`,
  `astSearch` and `localSearch` without the server prefix), 2 unknown fields (`limit` on a file read, `queryz`), 1
  invented path outside the allowed folders, 1 GitHub path that does not exist, 1 GitHub file read that timed out after
  30 s. v19's 55: 45 refused reads of `.git/HEAD` or `packed-refs` for the commit SHA, which none of its 68 successful
  local replies states (v20: 65 of 65), tried in 27 of its 30 local sessions (v20: 1); 3 inputs its schema rejected;
  7 failed searches or reads.

## Speed

Every tool call's time is the host's `tool_use` event to its `tool_result` event, from the sessions' own transcripts.

| Tool time | v19 | v20 |
|---|---:|---:|
| Per question, median (parallel calls counted once) | 3.2 s | **1.1 s** |
| GitHub file read, median (90th percentile) | 1.30 s (2.62 s) | **0.02 s (1.19 s)** |
| GitHub code search, median (90th percentile) | 2.88 s (48.1 s) | **1.26 s (25.1 s)** |
| GitHub commit and PR history, median | 1.50 s | **1.38 s** |
| Local search, median (90th percentile) | 0.17 s (0.73 s) | **0.08 s (0.57 s)** |
| Local file read, median (90th percentile) | 0.03 s (0.26 s) | **0.01 s (0.20 s)** |

- Code search 90th percentiles are waits for GitHub's limit of 10 code searches a minute, shared by six parallel
  sessions on one token: v20 waited 149 s in 7 of its 30 GitHub runs; v19 sends at once and waits only after a refusal.
- Language servers ran on one question only, W7 (callers of Prometheus's `Head.Appender`, Go). The first call waits
  for `gopls` to load the repository: v19's first references call took 18.8 s and the next 6.7 s; v20's took 40.2 s,
  then 4.0 s and 2.2 s. v20 does not pass `GOCACHE` to language servers, so its `gopls` started with an empty build
  cache in the session's HOME, which is why v20's tool time on the on-disk workflows is higher than v19's.

## Caching

| | v19 | v20 |
|---|---:|---:|
| Fixed prompt read from cache on the first call (tool descriptions and instructions) | 30.5k tokens | **19.7k tokens** |
| Sessions whose first call wrote the fixed prompt (cold) | 3 of 68 | 3 of 68 |
| Share of input tokens read from cache | 92.8% | 90.8% |
| Repeat reads of a GitHub file in a session answered in under 50 ms | 3 of 13 | **22 of 23** |
| First reads of a GitHub file answered in under 50 ms (fetched by an earlier call) | 1 of 37 | **19 of 46** |

The cold sessions are the same three questions for both versions (GitHub Q1–Q3, the first of the round), so each cold
run is compared with a cold run. Without those three pairs the cost ratio is the same, 0.68× ($3.26 against $4.65 on
65 questions).

## Setup

As in the [earlier isolated round](../20.0.0-2026-12-02-v19-v20-isolated/README.md#setup), with these tool settings:

| | |
|---|---|
| Root | `~/octocode-bench-20261202/`, outside the repository, with no `AGENTS.md` or `CLAUDE.md` above it |
| v19 | `octocode-mcp@19.1.0` from npm, `dist/index.js` SHA-256 `89d8d7b1…5574`; `ENABLE_LOCAL`, `ENABLE_CLONE`, `DISABLE_TOOLS=localAnalyzeGraph,npmSearch`: 8 tools |
| v20 | `npm pack` of the local release build, `octocode-mcp 20.0.0+3de4132e`, native SHA-256 `fc270795…01ff` (tree at `17cc0ec48` with uncommitted changes); `OCTOCODE_ENABLE_LOCAL`, `OCTOCODE_ENABLE_CLONE`, `DISABLE_TOOLS=artifactSearch`, no security opt-in, no `clasify` key: 12 tools |
| Tool check | before the round, each server's `tools/list` and instructions, read over MCP: neither names a tool it does not list |
| Both | HOME set to the session's own folder, with the same Rust and Go toolchain locations; local tools limited to copies of the 15 pinned clones; `GITHUB_TOKEN` from `gh auth token` |
| Session | a fresh `claude -p` per question and version, in an empty folder, with its own `TMPDIR`, no project settings, no skills or slash commands, only its version's MCP tools; all 136 start events show 8 or 12 tools, 0 skills and no path in this repository |
| Runner, judge | `claude-sonnet-5-5`; `claude-opus-5-5`, blind, checking against the clones and read-only `gh` with the answer keys; every gap of 2 or more points graded again in reverse order (15 questions) |
| Load | 6 sessions at a time on one GitHub token, one pass |
| Cost of the round | runs $8.75, judging $13.00 |

## What limits this round

| Limit | Effect |
|---|---|
| One pass | Cost and token ratios show a direction. [METHOD.md](../../../METHOD.md#accept-a-cost-claim) accepts a cost claim only after three passes, so its verdict here is Inconclusive even where the interval sits below 1.00 |
| Shared GitHub token, 6 sessions at a time | v20's GitHub times include 149 s of code-search waits |
| Questions Octocode is developed against | The tool instructions were not searched for the questions' terms before the round |
| Language servers | One question used them; too few calls to time languages. v20's `gopls` had no shared build cache (`GOCACHE` is not passed) |
| v20's background server | v20's MCP process hands calls to an `octocode-mcp serve` process, one per HOME and settings, which stays up 10 minutes after its last client. With `lsp.prewarm` `targeted` it starts the language server of a file a search names, so the homes of 7 v20 local sessions were still being written after their sessions ended, beside the next sessions |
| Host plugins | The host's built-in plugins still load in every session, the same for both versions |

## Run it again

```bash
DEV=skills-dev/octocode-dev/scripts/dev.mjs
ROUND=packages/octocode-benchmark/harness/rounds/20.0.0-2026-12-02-v19-v20-shared-tools.json
node "$DEV" bench run "$ROUND" && node "$DEV" bench judge "$ROUND" first && node "$DEV" bench judge "$ROUND" swap && node "$DEV" bench analyze "$ROUND"
```

Before a new round: install both versions, copy the clones and make the root's folders as the earlier round's setup
says, put the new paths and SHA-256s in a copy of the manifest under a new `round` name, read each server's
`tools/list`, and run one probe session per version that tries to read this repository.

Raw records (answers, transcripts, verdicts, `analysis/numbers.json`, `analysis/tables.md`):
`~/octocode-bench-20261202/campaign-shared-tools/`.

## Per question

| Question | Title | v19 score | v20 score | v20 vs v19 | v19 calls (failed) | v20 calls (failed) | v19 time | v20 time | v19 input | v20 input | v19 cost | v20 cost |
|---|---|---:|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|
| gh-Q1 | Next.js route-regex result | 9 | 9 | tied | 3 (0) | 2 (0) | 13 s | 9 s | 99.3k | 66.4k | $0.156 | $0.102 |
| gh-Q2 | Repository discovery and bounded absence | 8 | 7 | tied | 4 (0) | 4 (1) | 22 s | 15 s | 182.5k | 89.6k | $0.192 | $0.111 |
| gh-Q3 | Flask route history | 10 | 9 | tied | 3 (0) | 3 (0) | 14 s | 13 s | 102.2k | 71.0k | $0.161 | $0.117 |
| gh-Q4 | Axios redirect implementation across repositories | 6.5 | 8.5 | won | 4 (1) | 16 (1) | 72 s | 39 s | 138.4k | 271.4k | $0.068 | $0.146 |
| gh-Q5 | Vue hydration diff review | 9 | 9 | tied | 2 (0) | 2 (0) | 26 s | 18 s | 107.7k | 75.3k | $0.082 | $0.071 |
| gh-Q6 | Express router cross-repository trace | 8 | 8 | tied | 7 (1) | 6 (1) | 60 s | 22 s | 215.1k | 137.7k | $0.075 | $0.046 |
| gh-Q7 | Zustand's Next.js integration contract | 7 | 8.5 | unresolved | 2 (0) | 1 (0) | 16 s | 10 s | 67.7k | 45.2k | $0.041 | $0.028 |
| gh-Q8 | VS Code keybinding dispatch | 8 | 8 | tied | 3 (0) | 4 (0) | 30 s | 34 s | 101.6k | 67.6k | $0.047 | $0.034 |
| gh-Q9 | Fastify lifecycle contract | 9 | 9 | tied | 2 (0) | 4 (1) | 12 s | 42 s | 66.8k | 69.0k | $0.035 | $0.039 |
| gh-Q10 | Axios repository and Node entry chain | 8 | 8 | tied | 5 (0) | 4 (0) | 17 s | 13 s | 141.7k | 69.3k | $0.061 | $0.038 |
| gh-Q11 | Esbuild JavaScript-to-Go service boundary | 7 | 8 | tied | 4 (0) | 9 (0) | 73 s | 67 s | 142.8k | 121.3k | $0.077 | $0.066 |
| gh-Q12 | Stream and EventEmitter wiring | 9 | 8 | tied | 3 (0) | 1 (0) | 16 s | 11 s | 102.0k | 44.6k | $0.047 | $0.029 |
| gh-Q13 | Redis security issue and fix PR | 10 | 10 | tied | 2 (0) | 3 (0) | 18 s | 16 s | 105.1k | 76.7k | $0.060 | $0.063 |
| gh-Q14 | Vitest’s dependency on Vite | 2.5 | 9 | won | 2 (0) | 1 (0) | 14 s | 9 s | 67.3k | 44.4k | $0.040 | $0.024 |
| gh-Q15 | Hono JSX array component PR | 9 | 8 | tied | 3 (0) | 1 (0) | 17 s | 12 s | 118.3k | 52.2k | $0.081 | $0.058 |
| gh-Q16 | ESLint parser dependency chain | 6 | 9 | won | 5 (0) | 3 (0) | 21 s | 14 s | 138.5k | 89.1k | $0.054 | $0.031 |
| gh-Q17 | Next.js fetch request memoization | 10 | 10 | tied | 3 (0) | 5 (0) | 30 s | 24 s | 102.4k | 97.0k | $0.067 | $0.058 |
| gh-Q18 | Vite dependency-section membership | 10 | 10 | tied | 2 (0) | 2 (0) | 23 s | 14 s | 68.7k | 68.0k | $0.059 | $0.035 |
| gh-Q19 | Node child-process async and sync paths | 7 | 8 | tied | 4 (0) | 8 (0) | 24 s | 25 s | 151.2k | 124.7k | $0.089 | $0.080 |
| gh-Q20 | Actions toolkit exec output path | 10 | 9 | tied | 6 (0) | 5 (0) | 26 s | 21 s | 173.9k | 96.3k | $0.075 | $0.064 |
| gh-Q21 | LangChain createAgent flow and graph | 9 | 9 | tied | 7 (0) | 11 (0) | 72 s | 60 s | 295.8k | 203.1k | $0.196 | $0.166 |
| gh-Q22 | Axios release-range compare | 7.5 | 9.5 | won | 2 (0) | 3 (0) | 18 s | 18 s | 103.9k | 110.3k | $0.056 | $0.065 |
| gh-Q23 | Linux write() syscall to VFS dispatch flow | 8.5 | 10 | unresolved | 3 (0) | 4 (0) | 33 s | 20 s | 101.7k | 96.7k | $0.057 | $0.062 |
| gh-Q24 | Axios buildFullPath blast radius | 9 | 8 | tied | 4 (0) | 2 (0) | 24 s | 20 s | 176.1k | 68.1k | $0.073 | $0.038 |
| gh-Q25 | Axios PR selected-patch and review thread | 9 | 8 | tied | 2 (0) | 2 (0) | 18 s | 14 s | 102.4k | 75.4k | $0.050 | $0.051 |
| gh-Q26 | Zustand documentation surface | 10 | 8.5 | unresolved | 5 (0) | 3 (0) | 18 s | 12 s | 166.8k | 89.0k | $0.049 | $0.031 |
| gh-Q27 | React Query public API surface | 6.5 | 9 | won | 2 (0) | 2 (0) | 19 s | 16 s | 66.7k | 71.9k | $0.047 | $0.053 |
| gh-Q28 | Hermes agent memory management | 9 | 6.5 | lost | 6 (0) | 6 (0) | 104 s | 53 s | 230.5k | 111.8k | $0.157 | $0.096 |
| gh-Q29 | MCP HTTP transport authorization flow | 7 | 9 | won | 3 (0) | 3 (0) | 44 s | 40 s | 103.8k | 101.4k | $0.066 | $0.076 |
| gh-Q30 | Chromium inter-process communication | 8 | 6.5 | unresolved | 3 (0) | 2 (0) | 40 s | 13 s | 104.3k | 49.7k | $0.072 | $0.052 |
| lc-Q1 | Tokio's free spawn_blocking function | 10 | 10 | tied | 6 (2) | 3 (0) | 19 s | 9 s | 204.6k | 70.7k | $0.056 | $0.035 |
| lc-Q2 | Lodash chunk body | 10 | 10 | tied | 7 (3) | 2 (0) | 22 s | 9 s | 170.4k | 66.3k | $0.056 | $0.027 |
| lc-Q3 | Prometheus chunk encoding directory | 10 | 9 | tied | 4 (1) | 2 (0) | 16 s | 7 s | 100.5k | 44.3k | $0.041 | $0.024 |
| lc-Q4 | Redis listpack encoding constant | 10 | 10 | tied | 2 (1) | 1 (0) | 10 s | 6 s | 98.4k | 43.8k | $0.031 | $0.018 |
| lc-Q5 | Cats Functor type class | 10 | 10 | tied | 4 (2) | 2 (0) | 13 s | 8 s | 132.2k | 67.9k | $0.044 | $0.028 |
| lc-Q6 | Django get_random_string | 10 | 10 | tied | 3 (2) | 2 (0) | 14 s | 7 s | 100.3k | 67.8k | $0.039 | $0.029 |
| lc-Q7 | Excalidraw isTextBindableContainer call sites | 10 | 10 | tied | 2 (1) | 1 (0) | 14 s | 10 s | 103.9k | 44.6k | $0.052 | $0.028 |
| lc-Q8 | Prometheus NewRangeQuery callers | 6 | 10 | won | 5 (2) | 1 (0) | 18 s | 8 s | 140.0k | 44.4k | $0.063 | $0.023 |
| lc-Q9 | Tokio fs functions that skip asyncify | 9 | 10 | tied | 7 (3) | 5 (1) | 30 s | 20 s | 202.4k | 156.1k | $0.118 | $0.089 |
| lc-Q10 | Django SuspiciousOperation subclasses | 10 | 10 | tied | 3 (1) | 2 (0) | 14 s | 11 s | 105.5k | 46.2k | $0.051 | $0.035 |
| lc-Q11 | Django query.py outline | 8 | 8 | tied | 5 (1) | 2 (0) | 19 s | 11 s | 140.3k | 74.6k | $0.063 | $0.048 |
| lc-Q12 | Excalidraw package dependency sections | 10 | 10 | tied | 4 (1) | 2 (0) | 21 s | 7 s | 146.8k | 44.7k | $0.076 | $0.025 |
| lc-Q13 | Tokio backtrace dependency | 10 | 10 | tied | 5 (2) | 3 (0) | 17 s | 8 s | 174.0k | 68.9k | $0.056 | $0.033 |
| lc-Q14 | Guava ForwardingCollection subclasses | 9 | 10 | tied | 6 (2) | 1 (0) | 33 s | 9 s | 215.2k | 44.7k | $0.086 | $0.027 |
| lc-Q15 | Redis setGenericCommand callers | 10 | 10 | tied | 4 (2) | 1 (0) | 17 s | 10 s | 139.9k | 44.8k | $0.057 | $0.027 |
| lc-Q16 | Newtonsoft license headers behind a BOM | 8 | 10 | won | 6 (2) | 4 (0) | 22 s | 13 s | 173.7k | 70.9k | $0.067 | $0.045 |
| lc-Q17 | Checker declarations in an 8 MB fixture | 10 | 10 | tied | 4 (3) | 4 (2) | 16 s | 11 s | 100.9k | 67.9k | $0.042 | $0.031 |
| lc-Q18 | LangChain v1 langgraph pin and lock | 10 | 10 | tied | 4 (2) | 3 (0) | 15 s | 8 s | 138.0k | 44.9k | $0.052 | $0.027 |
| lc-Q19 | TypeScript assignability diagnostic codes | 10 | 10 | tied | 6 (3) | 2 (0) | 33 s | 8 s | 174.2k | 45.7k | $0.060 | $0.030 |
| lc-Q20 | Histogram in Rust versus Go | 10 | 9 | tied | 4 (1) | 3 (0) | 17 s | 10 s | 139.1k | 70.2k | $0.061 | $0.035 |
| lc-Q21 | Django non-ASCII static file | 10 | 8.5 | unresolved | 3 (1) | 3 (1) | 17 s | 11 s | 102.4k | 68.2k | $0.046 | $0.031 |
| lc-Q22 | pkg/errors in Prometheus | 10 | 10 | tied | 4 (1) | 2 (0) | 20 s | 16 s | 106.8k | 45.1k | $0.063 | $0.032 |
| lc-Q23 | Prometheus target relabeling function | 8 | 10 | won | 6 (2) | 3 (0) | 26 s | 11 s | 215.8k | 68.9k | $0.079 | $0.038 |
| lc-Q24 | TypeScript compiler pins across three repos | 10 | 10 | tied | 4 (2) | 2 (0) | 19 s | 11 s | 140.9k | 45.9k | $0.064 | $0.033 |
| lc-Q25 | Kubelet eviction decisions | 10 | 10 | tied | 3 (1) | 2 (0) | 15 s | 11 s | 104.6k | 69.9k | $0.056 | $0.039 |
| lc-Q26 | Sorted-set add option conflicts | 10 | 10 | tied | 4 (1) | 2 (0) | 15 s | 10 s | 138.0k | 68.2k | $0.051 | $0.032 |
| lc-Q27 | Tokio work-stealing search | 9 | 10 | tied | 4 (0) | 4 (0) | 25 s | 15 s | 143.8k | 94.2k | $0.073 | $0.053 |
| lc-Q28 | Django CSRF checks on HTTPS | 9 | 10 | tied | 5 (1) | 2 (0) | 20 s | 11 s | 142.4k | 68.7k | $0.063 | $0.036 |
| lc-Q29 | Guava cache weight eviction | 10 | 10 | tied | 6 (0) | 4 (1) | 23 s | 16 s | 141.9k | 92.9k | $0.068 | $0.047 |
| lc-Q30 | JSON lexer surrogate pairs | 9 | 10 | tied | 4 (0) | 3 (0) | 14 s | 10 s | 102.9k | 69.6k | $0.046 | $0.037 |
| wf-W2 | Click 8.1.7 to 8.1.8 | 8 | 8 | tied | 11 (0) | 2 (0) | 48 s | 15 s | 451.9k | 72.9k | $0.238 | $0.059 |
| wf-W3 | Vite's server.warmup option | 8 | 9 | tied | 6 (0) | 6 (0) | 24 s | 21 s | 142.9k | 141.4k | $0.076 | $0.098 |
| wf-W4 | Pallets repositories and their Python floor | 10 | 10 | tied | 3 (0) | 3 (0) | 16 s | 12 s | 100.6k | 68.0k | $0.045 | $0.033 |
| wf-W5 | Go http.Server.Shutdown | 9 | 10 | tied | 2 (0) | 4 (0) | 18 s | 14 s | 67.9k | 71.6k | $0.051 | $0.046 |
| wf-W7 | Callers of Head.Appender | 5 | 6 | tied | 7 (1) | 5 (0) | 59 s | 77 s | 251.4k | 157.3k | $0.146 | $0.135 |
| wf-W8 | Django's largest modules | 10 | 10 | tied | 8 (2) | 3 (0) | 32 s | 31 s | 262.5k | 68.9k | $0.100 | $0.041 |
| wf-W9 | Unsafe code in Tokio's AsyncRead impls | 8 | 9 | tied | 6 (2) | 6 (2) | 48 s | 24 s | 234.3k | 136.2k | $0.183 | $0.093 |
| wf-W10 | Excalidraw's delete action | 10 | 10 | tied | 8 (2) | 8 (0) | 40 s | 28 s | 255.2k | 173.4k | $0.151 | $0.113 |
