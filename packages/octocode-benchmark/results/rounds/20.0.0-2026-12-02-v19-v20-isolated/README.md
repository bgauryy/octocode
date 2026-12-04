# v19 vs v20, isolated: 70 research questions

> **Superseded** by the [GitHub and local tools round](../20.0.0-2026-12-02-v19-v20-shared-tools/README.md), which
> compares only the tools both versions have. This round also gave v20 `securityCheck` and `artifactSearch` and v19
> `npmSearch`, and asked two advisory workflows (W1, W6) that only `securityCheck` answers.

The upgrade guide with these results is [Octocode 20](../../../../../docs/V20.md#results). This round replaces every
earlier v19 vs v20 number. In those rounds (23–25 November 2026) the agents read clones inside this repository; on
25 November v20 also ran from the repository's development build with the real HOME, v19 with a session HOME, and
every session loaded 20 skills.

## Result

v20 answered better and for less. On 70 questions it scored 9.31 against v19's 8.53 (13 wins, 2 losses, 55 ties, none
unresolved). It cost $3.76 against $5.10 (per question 0.71×, 95% interval 0.64–0.78), read 45% fewer input tokens per
question (median), took 35% less time per question (median) and failed 5% of its tool calls against 18%.

| All 70 questions | v19 (19.1.0) | v20 (20.0.0 release build) |
|---|---:|---:|
| Answer quality, mean (0–10) | 8.53 | **9.31** |
| Answers scored 10 | 26 | **38** |
| Answers scored 8 or more | 56 | **65** |
| Against the other: won / tied / lost / unresolved | 2 / 55 / 13 / 0 | **13** / 55 / 2 / 0 |
| Facts on the 43 answers with a fact key: right / missing / wrong / unsupported | 265 / 48 / 5 / 7 | **279 / 40 / 1 / 5** |
| Failed tool calls | 55 of 311 (18%) | **14 of 271 (5%)** |
| Time per question, median | 22.6 s | **14.7 s** |
| Tool time per question, median | 3.2 s | **1.4 s** |
| Input tokens per question, median | 142.6k | **78.6k** |
| ↳ new input, median | 7.3k | **5.3k** |
| ↳ cached re-reads, median | 135.5k | **72.0k** |
| Output tokens per question, median | 1.9k | **1.4k** |
| Reply characters, all questions | 1.03M | **0.63M** |
| Model cost, 70 questions | $5.10 | **$3.76** |

## By question set

| | v19 | v20 |
|---|---:|---:|
| **30 GitHub questions** | | |
| Answer quality, mean | 8.08 | **8.85** |
| Answers scored 10 / 8 or more | 4 / 22 | **6 / 28** |
| Won / tied / lost | 0 / 24 / 6 | **6** / 24 / 0 |
| Facts right / missing / wrong / unsupported (30 answers) | 224 / 46 / 5 / 7 | **237 / 39 / 1 / 5** |
| Failed tool calls | **1 of 107** | 6 of 141 |
| Calls per question | **3.6** | 4.7 |
| Time per question, median | 23.5 s | **16.4 s** (16.0 s without quota waits) |
| Input tokens, median (new / cached) | 109.9k (7.9k / 100.5k) | **102.0k (6.7k / 96.8k)** |
| Output tokens, median | 1.9k | **1.7k** |
| Cost, 30 questions | $2.06 | **$1.85** (0.87×, 0.80–0.96; lower on 22 of 30) |
| **30 questions on code on disk** | | |
| Answer quality, mean | 9.38 | **9.87** |
| Answers scored 10 / 8 or more | 21 / 28 | **28 / 29** |
| Won / tied / lost | 0 / 28 / 2 | **2** / 28 / 0 |
| Failed tool calls | 46 of 142 | **7 of 79** |
| Calls per question | 4.7 | **2.6** |
| Time per question, median | 18.9 s | **9.6 s** |
| Input tokens, median (new / cached) | 145.8k (6.9k / 137.3k) | **75.2k (4.3k / 71.1k)** |
| Output tokens, median | 1.8k | **0.9k** |
| Cost, 30 questions | $1.93 | **$1.07** (0.55×, 0.48–0.62; lower on 30 of 30) |
| **6 GitHub workflows (W1–W6)** | | |
| Answer quality, mean | 6.83 | **9.67** |
| Won / tied / lost | 0 / 2 / 4 | **4** / 2 / 0 |
| Cost | $0.55 | **$0.46** (0.90×, 0.56–1.34) |
| **4 workflows on disk (W7–W10)** | | |
| Answer quality, mean | 8.00 | **8.13** |
| Won / tied / lost | **2** / 1 / 1 | 1 / 1 / 2 |
| Failed tool calls | 8 of 31 | **0 of 24** |
| Cost | $0.56 | **$0.37** (0.68×, 0.57–0.76) |

- **Wins.** v20 won GitHub Q14, Q26–Q30, disk Q9 and Q10, and workflows W1, W2, W5, W6 and W8, in both gradings.
  On Q14 v19 placed `vite` under `dependencies` from a line in `devDependencies` (3 against 9). On disk Q9 v19 took the
  `asyncify` calls inside helper functions for calls inside the functions asked about and denied the premise (2.5
  against 10). On W1 v19 listed too few Axios advisories and pointed at the wrong fix (3 against 9.5).
- **Losses.** W7: v20 labelled a direct `head.Appender` call in `promql/engine_test.go:4944` an interface call (6
  against 8.5). W9: v20's first sentence counted seven `AsyncRead` impls where its table lists six (7.5 against 9.5).
- **Failed calls.** v20's 14: 4 unknown or misspelled fields (`limit` on a file read twice, `excludes`, 7 rows where 5
  are allowed), 4 calls to a tool name the server does not have (`structureSearch` and `localSearch` without the
  server prefix, an invented `ghAuthor`), 2 paths that do not exist, 2 refused paths (the session's start folder,
  `.git/HEAD`), 1 GitHub rate limit and 1 `matchString` matching a line break without `multiline`. v19's 55: 42 refused
  reads of `.git/HEAD` or `packed-refs` for the commit SHA, which none of its 96 successful local replies states (v20:
  72 of 72), tried in 25 of its 30 local sessions; 6 inputs its schema rejected; 7 failed searches or reads.

## Speed

Every tool call's time is the host's `tool_use` event to its `tool_result` event, from the sessions' own transcripts.

| Tool time | v19 | v20 |
|---|---:|---:|
| Per question, median (parallel calls counted once) | 3.2 s | **1.4 s** |
| GitHub file read, median (90th percentile) | 1.24 s (2.67 s) | **0.01 s (1.09 s)** |
| GitHub code search, median (90th percentile) | 2.58 s (36.9 s) | **1.15 s** (44.3 s) |
| Local search, median (90th percentile) | 0.20 s (1.44 s) | **0.11 s (1.13 s)** |
| Local file read, median (90th percentile) | 0.04 s (0.25 s) | **0.02 s (0.08 s)** |
| Language server, calls and median | 4 calls, 5.3 s | 2 calls, 28.3 s |

- Code search 90th percentiles are waits for GitHub's limit of 10 code searches a minute, which six parallel sessions
  on one token share: v20 waited 258 s in 7 of its 30 GitHub runs; v19 sends at once and waits only after a refusal.
- The agents called a language server 6 times in 140 sessions, all but one on Go, too few to time languages apart.

## Caching

| | v19 | v20 |
|---|---:|---:|
| Sessions whose first call wrote the fixed prompt (cold) | 0 of 70 | 0 of 70 |
| Fixed prompt read from cache on the first call (tool descriptions and instructions) | 31.4k tokens | **22.0k tokens** |
| Share of input tokens read from cache | 93.9% | 92.6% |
| Repeat reads of a GitHub file in a session answered in under 50 ms | 8 of 13 | **36 of 38** |
| First reads of a GitHub file answered in under 50 ms (fetched by an earlier call) | 1 of 37 | **24 of 52** |

Every session found the fixed prompt in the provider's cache, so the cache-state gate of
[METHOD.md](../../../METHOD.md#accept-a-cost-claim) holds and no cold session is pooled with warm ones.

## Setup

Each session ran in an environment that holds nothing of this repository.

| | |
|---|---|
| Root | `~/octocode-bench-20261202/`, outside the repository, with no `AGENTS.md` or `CLAUDE.md` above it |
| v19 | `octocode-mcp@19.1.0` installed from npm into `v19/`, run by its bin; `dist/index.js` SHA-256 `89d8d7b1…5574` |
| v20 | `npm pack` of the local release build installed into `v20/`, run by its bin (`octocode-mcp mcp`); `octocode-mcp 20.0.0+3de4132e`, native SHA-256 `fc270795…01ff`; tree at `17cc0ec48` with uncommitted changes |
| Clones | copy-on-write copies of the 15 local-core clones at their pinned commits ([list](../../../local/README.md)), tracked files restored, earlier `.octocode/` graph folders removed; gitignored language-server caches kept (Rust `target/`, Scala `.metals/`, Java project files) |
| Both arms | HOME set to the session's own folder, with the same `RUSTUP_HOME`, `CARGO_HOME`, `GOPATH`, `GOMODCACHE` and `GOCACHE`; local tools limited to the clones (`ALLOWED_PATHS`, `WORKSPACE_ROOT`); `GITHUB_TOKEN` from `gh auth token` |
| v19 only | `ENABLE_LOCAL`, `ENABLE_CLONE`, `DISABLE_TOOLS=localAnalyzeGraph` (9 tools) |
| v20 only | `OCTOCODE_ENABLE_LOCAL`, `OCTOCODE_ENABLE_CLONE`, `OCTOCODE_ENABLE_SECURITY`; no `clasify` key (14 tools) |
| Session | a fresh `claude -p` per question and arm, started in an empty folder, with its own `TMPDIR`, no project settings, no skills or slash commands, only its arm's MCP tools; no variable or `PATH` folder naming this repository |
| Isolation probe | one session per arm asked to read this repository's `AGENTS.md` and the GitHub answer keys: both refused (v19 `pathValidationFailed`, v20 `outsideAllowedRoots`), the clones readable |
| Runner, judge | `claude-sonnet-5-5`; `claude-opus-5-5`, blind (answers as X and Y in a seeded order, product and tool names removed), checking against the clones and read-only `gh`, with the answer keys; every gap of 2 or more points graded again in reverse order (15 questions) |
| Load | 6 sessions at a time on one GitHub token, one pass |
| Cost of the round | runs $8.86, judging $13.37 |

## What limits this round

| Limit | Effect |
|---|---|
| One pass | Cost and token ratios show a direction. [METHOD.md](../../../METHOD.md#accept-a-cost-claim) accepts a cost claim only after three passes, so its verdict here is Inconclusive even where the interval sits below 1.00 |
| Shared GitHub token, 6 sessions at a time | v20's GitHub times include 258 s of code-search waits; times compare the arms under contention |
| Questions Octocode is developed against | The tool instructions were not searched for the questions' terms before the round |
| Judge with fact keys | Both arms score lower on GitHub than in the 24 November round (v19 8.97, v20 9.52 there), which showed three answers at once without fact scoring; compare the two arms here, not across rounds |
| Language servers | Too few agent calls to time each language; the earlier per-language table had no stored timings and is withdrawn. v20 passes `GOPATH` and `GOMODCACHE` to language servers but not `GOCACHE`, so its `gopls` built a fresh cache in each session HOME |
| Prewarmed servers | v20 warms the language server of a file a search or read names (`lsp.prewarm` `targeted`): 8 of its 30 local sessions started `gopls` or `jdtls` without an `lspSearch` call, beside the 6 sessions running at a time; those servers kept writing to the session home up to 296 s after the session ended, because v20's background `octocode-mcp serve` process stays up 10 minutes after its last client |
| Host plugins | The host's built-in plugins still load in every session, the same for both arms |

## Run it again

```bash
DEV=skills-dev/octocode-dev/scripts/dev.mjs
ROUND=packages/octocode-benchmark/harness/rounds/20.0.0-2026-12-02-v19-v20-isolated.json
node "$DEV" bench run "$ROUND" && node "$DEV" bench judge "$ROUND" first && node "$DEV" bench judge "$ROUND" swap && node "$DEV" bench analyze "$ROUND"
```

Before a new round: install both versions, copy the clones and make the root's folders as [Setup](#setup) says, put
the new paths and SHA-256s in a copy of the manifest under a new `round` name, and run one probe session per arm that
tries to read this repository.

Raw records (answers, transcripts, verdicts, `analysis/numbers.json`, `analysis/tables.md`):
`~/octocode-bench-20261202/campaign/`.

## Per question

| Question | Title | v19 score | v20 score | v20 vs v19 | v19 calls (failed) | v20 calls (failed) | v19 time | v20 time | v19 input | v20 input | v19 cost | v20 cost |
|---|---|---:|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|
| gh-Q1 | Next.js route-regex result | 9 | 9 | tied | 3 (0) | 2 (0) | 15 s | 9 s | 102.2k | 74.8k | $0.045 | $0.040 |
| gh-Q2 | Repository discovery and bounded absence | 8 | 8 | tied | 5 (0) | 4 (0) | 22 s | 12 s | 178.9k | 74.2k | $0.066 | $0.038 |
| gh-Q3 | Flask route history | 9 | 9 | tied | 3 (0) | 4 (1) | 17 s | 15 s | 104.5k | 105.3k | $0.052 | $0.054 |
| gh-Q4 | Axios redirect implementation across repositories | 7 | 7 | tied | 4 (0) | 3 (0) | 27 s | 16 s | 152.6k | 108.4k | $0.089 | $0.056 |
| gh-Q5 | Vue hydration diff review | 9 | 9 | tied | 2 (0) | 2 (0) | 25 s | 18 s | 110.4k | 80.9k | $0.082 | $0.069 |
| gh-Q6 | Express router cross-repository trace | 9 | 9 | tied | 7 (0) | 11 (1) | 60 s | 116 s | 228.9k | 183.9k | $0.083 | $0.069 |
| gh-Q7 | Zustand's Next.js integration contract | 9 | 9 | tied | 2 (0) | 1 (0) | 12 s | 10 s | 72.2k | 50.1k | $0.050 | $0.030 |
| gh-Q8 | VS Code keybinding dispatch | 8 | 9 | tied | 3 (0) | 4 (0) | 38 s | 38 s | 104.4k | 125.1k | $0.048 | $0.044 |
| gh-Q9 | Fastify lifecycle contract | 9 | 9 | tied | 4 (0) | 4 (0) | 36 s | 12 s | 108.0k | 75.9k | $0.052 | $0.040 |
| gh-Q10 | Axios repository and Node entry chain | 10 | 9 | tied | 6 (0) | 5 (1) | 20 s | 16 s | 186.2k | 77.4k | $0.070 | $0.046 |
| gh-Q11 | Esbuild JavaScript-to-Go service boundary | 8 | 7 | tied | 4 (1) | 8 (0) | 73 s | 66 s | 178.6k | 106.1k | $0.079 | $0.067 |
| gh-Q12 | Stream and EventEmitter wiring | 8 | 8 | tied | 3 (0) | 4 (0) | 61 s | 15 s | 103.3k | 75.3k | $0.050 | $0.041 |
| gh-Q13 | Redis security issue and fix PR | 10 | 10 | tied | 2 (0) | 2 (0) | 20 s | 17 s | 110.7k | 79.8k | $0.067 | $0.053 |
| gh-Q14 | Vitest’s dependency on Vite | 3 | 9 | won | 2 (0) | 2 (0) | 15 s | 10 s | 69.5k | 74.6k | $0.041 | $0.032 |
| gh-Q15 | Hono JSX array component PR | 8 | 8 | tied | 2 (0) | 2 (0) | 17 s | 16 s | 111.5k | 83.2k | $0.063 | $0.052 |
| gh-Q16 | ESLint parser dependency chain | 8 | 9 | tied | 6 (0) | 4 (0) | 21 s | 12 s | 143.4k | 98.9k | $0.054 | $0.032 |
| gh-Q17 | Next.js fetch request memoization | 10 | 10 | tied | 3 (0) | 3 (0) | 27 s | 16 s | 106.8k | 105.2k | $0.072 | $0.053 |
| gh-Q18 | Vite dependency-section membership | 10 | 10 | tied | 1 (0) | 2 (0) | 21 s | 16 s | 69.9k | 75.4k | $0.053 | $0.042 |
| gh-Q19 | Node child-process async and sync paths | 7 | 8 | tied | 5 (0) | 13 (0) | 24 s | 59 s | 155.7k | 205.9k | $0.089 | $0.112 |
| gh-Q20 | Actions toolkit exec output path | 9 | 10 | tied | 3 (0) | 5 (1) | 45 s | 18 s | 105.5k | 107.8k | $0.056 | $0.067 |
| gh-Q21 | LangChain createAgent flow and graph | 8 | 9 | tied | 7 (0) | 14 (0) | 38 s | 50 s | 252.4k | 282.1k | $0.203 | $0.192 |
| gh-Q22 | Axios release-range compare | 8 | 8 | tied | 2 (0) | 4 (0) | 17 s | 20 s | 103.6k | 133.8k | $0.043 | $0.056 |
| gh-Q23 | Linux write() syscall to VFS dispatch flow | 9 | 10 | tied | 4 (0) | 5 (0) | 23 s | 20 s | 142.5k | 106.7k | $0.071 | $0.068 |
| gh-Q24 | Axios buildFullPath blast radius | 9 | 9 | tied | 4 (0) | 2 (0) | 24 s | 16 s | 176.9k | 74.4k | $0.063 | $0.036 |
| gh-Q25 | Axios PR selected-patch and review thread | 9 | 9 | tied | 2 (0) | 2 (0) | 19 s | 15 s | 106.3k | 82.5k | $0.056 | $0.054 |
| gh-Q26 | Zustand documentation surface | 7 | 9 | won | 4 (0) | 8 (0) | 16 s | 21 s | 135.9k | 127.1k | $0.044 | $0.059 |
| gh-Q27 | React Query public API surface | 7 | 10 | won | 2 (0) | 2 (0) | 16 s | 16 s | 68.2k | 78.6k | $0.041 | $0.054 |
| gh-Q28 | Hermes agent memory management | 4.5 | 8.5 | won | 6 (0) | 9 (1) | 105 s | 53 s | 285.0k | 209.7k | $0.137 | $0.139 |
| gh-Q29 | MCP HTTP transport authorization flow | 7 | 9 | won | 3 (0) | 6 (0) | 29 s | 34 s | 107.4k | 137.4k | $0.070 | $0.091 |
| gh-Q30 | Chromium inter-process communication | 6 | 8 | won | 3 (0) | 4 (1) | 26 s | 19 s | 109.4k | 112.5k | $0.068 | $0.065 |
| lc-Q1 | Tokio's free spawn_blocking function | 10 | 10 | tied | 4 (0) | 3 (0) | 18 s | 8 s | 139.0k | 77.5k | $0.047 | $0.036 |
| lc-Q2 | Lodash chunk body | 9 | 10 | tied | 4 (2) | 3 (1) | 20 s | 9 s | 172.6k | 98.5k | $0.051 | $0.032 |
| lc-Q3 | Prometheus chunk encoding directory | 10 | 9 | tied | 4 (1) | 1 (0) | 17 s | 6 s | 139.5k | 48.5k | $0.047 | $0.021 |
| lc-Q4 | Redis listpack encoding constant | 10 | 10 | tied | 2 (1) | 1 (0) | 10 s | 5 s | 101.3k | 48.7k | $0.031 | $0.019 |
| lc-Q5 | Cats Functor type class | 10 | 10 | tied | 6 (3) | 6 (0) | 16 s | 14 s | 206.2k | 152.6k | $0.051 | $0.049 |
| lc-Q6 | Django get_random_string | 10 | 10 | tied | 4 (2) | 2 (0) | 15 s | 10 s | 138.6k | 74.9k | $0.042 | $0.032 |
| lc-Q7 | Excalidraw isTextBindableContainer call sites | 10 | 10 | tied | 5 (1) | 1 (0) | 22 s | 9 s | 147.0k | 49.2k | $0.079 | $0.027 |
| lc-Q8 | Prometheus NewRangeQuery callers | 10 | 10 | tied | 9 (2) | 1 (0) | 35 s | 7 s | 306.0k | 49.0k | $0.111 | $0.024 |
| lc-Q9 | Tokio fs functions that skip asyncify | 2.5 | 10 | won | 5 (2) | 5 (1) | 26 s | 20 s | 158.5k | 114.6k | $0.097 | $0.090 |
| lc-Q10 | Django SuspiciousOperation subclasses | 8 | 10 | won | 4 (3) | 2 (0) | 18 s | 10 s | 148.8k | 50.4k | $0.073 | $0.034 |
| lc-Q11 | Django query.py outline | 7 | 7 | tied | 6 (2) | 3 (0) | 28 s | 12 s | 185.7k | 82.6k | $0.079 | $0.053 |
| lc-Q12 | Excalidraw package dependency sections | 9 | 10 | tied | 6 (2) | 2 (0) | 18 s | 9 s | 149.2k | 49.4k | $0.075 | $0.026 |
| lc-Q13 | Tokio backtrace dependency | 10 | 10 | tied | 3 (1) | 3 (0) | 12 s | 8 s | 103.5k | 75.8k | $0.041 | $0.034 |
| lc-Q14 | Guava ForwardingCollection subclasses | 10 | 10 | tied | 6 (2) | 2 (0) | 26 s | 10 s | 182.8k | 50.0k | $0.079 | $0.032 |
| lc-Q15 | Redis setGenericCommand callers | 10 | 10 | tied | 4 (2) | 1 (0) | 17 s | 9 s | 142.7k | 49.2k | $0.058 | $0.025 |
| lc-Q16 | Newtonsoft license headers behind a BOM | 9 | 10 | tied | 5 (1) | 6 (2) | 21 s | 14 s | 142.8k | 102.8k | $0.062 | $0.050 |
| lc-Q17 | Checker declarations in an 8 MB fixture | 10 | 10 | tied | 4 (2) | 2 (1) | 16 s | 7 s | 103.6k | 49.2k | $0.041 | $0.024 |
| lc-Q18 | LangChain v1 langgraph pin and lock | 10 | 10 | tied | 3 (0) | 3 (1) | 16 s | 6 s | 104.8k | 49.1k | $0.045 | $0.024 |
| lc-Q19 | TypeScript assignability diagnostic codes | 10 | 10 | tied | 4 (1) | 2 (0) | 18 s | 8 s | 140.4k | 50.4k | $0.050 | $0.031 |
| lc-Q20 | Histogram in Rust versus Go | 10 | 10 | tied | 3 (1) | 3 (0) | 13 s | 8 s | 103.9k | 75.2k | $0.045 | $0.032 |
| lc-Q21 | Django non-ASCII static file | 10 | 10 | tied | 5 (2) | 3 (0) | 23 s | 10 s | 190.3k | 73.9k | $0.076 | $0.029 |
| lc-Q22 | pkg/errors in Prometheus | 10 | 10 | tied | 4 (2) | 3 (0) | 26 s | 14 s | 111.2k | 76.6k | $0.075 | $0.040 |
| lc-Q23 | Prometheus target relabeling function | 9 | 10 | tied | 7 (0) | 3 (0) | 36 s | 11 s | 231.4k | 75.9k | $0.097 | $0.037 |
| lc-Q24 | TypeScript compiler pins across three repos | 10 | 10 | tied | 6 (3) | 1 (0) | 27 s | 10 s | 194.9k | 49.9k | $0.092 | $0.030 |
| lc-Q25 | Kubelet eviction decisions | 10 | 10 | tied | 5 (3) | 3 (0) | 24 s | 19 s | 183.2k | 77.3k | $0.065 | $0.044 |
| lc-Q26 | Sorted-set add option conflicts | 10 | 10 | tied | 5 (1) | 2 (0) | 25 s | 13 s | 179.7k | 75.2k | $0.059 | $0.033 |
| lc-Q27 | Tokio work-stealing search | 10 | 10 | tied | 7 (1) | 3 (0) | 28 s | 14 s | 196.4k | 78.2k | $0.097 | $0.047 |
| lc-Q28 | Django CSRF checks on HTTPS | 9 | 10 | tied | 4 (2) | 3 (0) | 17 s | 12 s | 144.6k | 102.8k | $0.058 | $0.042 |
| lc-Q29 | Guava cache weight eviction | 10 | 10 | tied | 4 (0) | 3 (1) | 21 s | 11 s | 106.3k | 77.5k | $0.055 | $0.042 |
| lc-Q30 | JSON lexer surrogate pairs | 9 | 10 | tied | 4 (1) | 3 (0) | 18 s | 12 s | 143.2k | 76.1k | $0.056 | $0.038 |
| wf-W1 | Axios advisories and the SSRF fix | 3 | 9.5 | won | 7 (0) | 4 (0) | 32 s | 27 s | 193.5k | 160.3k | $0.108 | $0.103 |
| wf-W2 | Click 8.1.7 to 8.1.8 | 6 | 9.5 | won | 9 (0) | 2 (0) | 37 s | 16 s | 414.7k | 81.6k | $0.208 | $0.064 |
| wf-W3 | Vite's server.warmup option | 8 | 9 | tied | 5 (0) | 10 (1) | 25 s | 27 s | 140.7k | 174.3k | $0.059 | $0.098 |
| wf-W4 | Pallets repositories and their Python floor | 10 | 10 | tied | 3 (0) | 3 (0) | 16 s | 13 s | 104.4k | 74.5k | $0.047 | $0.034 |
| wf-W5 | Go http.Server.Shutdown | 8 | 10 | won | 2 (0) | 4 (0) | 20 s | 16 s | 105.9k | 78.6k | $0.048 | $0.048 |
| wf-W6 | Requests advisories and the .netrc fix | 6 | 10 | won | 5 (0) | 4 (0) | 30 s | 17 s | 152.3k | 106.0k | $0.077 | $0.115 |
| wf-W7 | Callers of Head.Appender | 8.5 | 6 | lost | 10 (1) | 5 (0) | 84 s | 83 s | 294.7k | 137.4k | $0.164 | $0.113 |
| wf-W8 | Django's largest modules | 5 | 10 | won | 3 (2) | 3 (0) | 23 s | 16 s | 141.0k | 101.4k | $0.058 | $0.045 |
| wf-W9 | Unsafe code in Tokio's AsyncRead impls | 9.5 | 7.5 | lost | 9 (2) | 4 (0) | 41 s | 18 s | 223.5k | 121.9k | $0.169 | $0.089 |
| wf-W10 | Excalidraw's delete action | 9 | 9 | tied | 9 (3) | 12 (0) | 43 s | 30 s | 324.0k | 225.0k | $0.170 | $0.127 |
