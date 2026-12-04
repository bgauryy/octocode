# v19 vs v20, GitHub and local tools, second run: 68 research questions

The upgrade guide with these results is [Octocode 20](../../../../../docs/V20.md#results). This run repeats the
[first shared-tools round](../20.0.0-2026-12-02-v19-v20-shared-tools/README.md) with the same tools, settings and
questions on a new v20 build. Two changes are in that build ([below](#what-changed-since-the-first-run)); v19 is the
same `19.1.0` install.

**Third run:** [20.0.0-2026-12-03-v19-v20-shared-tools-3](../20.0.0-2026-12-03-v19-v20-shared-tools-3/README.md) repeats
this round on a newer v20 build with a cache warm-up; the upgrade guide reports that run.

## Result

v20 again answered better and for less, and its cost lead grew. On 68 questions it scored 9.20 against v19's 8.93 (8
wins, 2 losses, 57 ties, 1 unresolved). It cost $3.35 against $5.54 (per question 0.60×, 95% interval 0.54–0.67;
first run 0.68×, 0.62–0.73). It read half the input tokens per question (median), took a third less time per question
(median) and failed 7% of its tool calls against 20%.

| All 68 questions | v19 (19.1.0) | v20 (20.0.0 build `cc7d8b4e`) |
|---|---:|---:|
| Tools listed | 8 | 12 |
| Answer quality, mean (0–10) | 8.93 | **9.20** |
| Answers scored 10 | 31 | **36** |
| Answers scored 8 or more | 58 | **64** |
| Against the other: won / tied / lost / unresolved | 2 / 57 / 8 / 1 | **8** / 57 / 2 / 1 |
| Facts on the 43 answers with a fact key: right / missing / wrong / unsupported | **277 / 42** / 2 / 4 | 274 / 47 / **1 / 3** |
| Failed tool calls | 61 of 311 (20%) | **18 of 247 (7%)** |
| Time per question, median | 20.9 s | **13.7 s** |
| Tool time per question, median | 3.1 s | **1.2 s** |
| Input tokens per question, median | 139.4k | **70.8k** |
| ↳ new input, median | 7.9k | **5.0k** |
| ↳ cached re-reads, median | 132.3k | **65.0k** |
| Output tokens per question, median | 1.9k | **1.3k** |
| Reply characters, all questions | 1.12M | **0.54M** |
| Model cost, 68 questions | $5.54 | **$3.35** |

## By question set

| | v19 | v20 |
|---|---:|---:|
| **30 GitHub questions** | | |
| Answer quality, mean | 8.35 | **8.52** |
| Answers scored 10 / 8 or more | **6** / 22 | 4 / **27** |
| Won / tied / lost / unresolved | 2 / 23 / 4 / 1 | **4** / 23 / 2 / 1 |
| Facts right / missing / wrong / unsupported (30 answers) | **237 / 40** / 1 / 4 | 232 / 46 / 1 / **3** |
| Failed tool calls | **2 of 112** | 3 of 132 |
| Time per question, median | 21.9 s | **18.1 s** (337 s of code-search waits in all) |
| Input tokens, median (new / cached) | 107.4k (8.2k / 99.4k) | **74.8k (6.8k / 66.7k)** |
| Cost, 30 questions | $2.56 | **$1.75** (0.69×, 0.59–0.81; lower on 24 of 30) |
| **30 questions on code on disk** | | |
| Answer quality, mean | 9.62 | **9.90** |
| Answers scored 10 / 8 or more | 22 / 29 | **27 / 30** |
| Won / tied / lost | 0 / 28 / 2 | **2** / 28 / 0 |
| Facts right / missing / wrong (13 answers with a fact key) | 40 / 2 / 1 | **42 / 1 / 0** |
| Failed tool calls | 49 of 146 | **10 of 76** |
| Time per question, median | 17.5 s | **9.1 s** |
| Input tokens, median (new / cached) | 139.8k (6.9k / 133.1k) | **67.2k (3.8k / 63.8k)** |
| Cost, 30 questions | $1.88 | **$1.00** (0.53×, 0.47–0.59; lower on 29 of 30) |
| **4 GitHub workflows (W2–W5)** | | |
| Answer quality, mean | 8.75 | **9.25** |
| Won / tied / lost | 0 / 3 / 1 | **1** / 3 / 0 |
| Cost | $0.49 | **$0.19** (0.54×, 0.26–0.86) |
| **4 workflows on disk (W7–W10)** | | |
| Answer quality, mean | 8.25 | **9.00** |
| Won / tied / lost | 0 / 3 / 1 | **1** / 3 / 0 |
| Failed tool calls | 10 of 30 | **4 of 23** |
| Cost | $0.60 | **$0.40** (0.64×, 0.50–0.82) |

- **Wins.** GitHub Q19, Q22, Q23 and Q27, disk Q16 and Q22, workflows W5 and W7, in both gradings. On disk Q22 v19
  dismissed the real `pkg/errors` mention at `documentation/examples/remote_storage/go.sum:292` (6.5 against 10).
- **Losses.** GitHub Q2 (6 against 8): v20 searched only `index.ts` itself and left the other two source files to
  code search. GitHub Q13 (7.5 against 10): only v19 described the fix's code and the error it returns. v20 lost the
  same two questions to the `gh` agent in the [first `gh` round](../20.0.0-2026-12-02-v20-gh/README.md#per-question).
- **Unresolved.** GitHub Q28: the two gradings picked different winners.
- **Failed calls.** v20's 18:
  - 7 calls to a tool name the server does not have: `structureSearch` 6 times, `localSearch` once, without the
    `mcp__octocode__` prefix. On lc-Q12 and lc-Q19 the agent answered right after it, without retrying.
  - 5 paths or repositories that do not exist: 4 local paths with the clone folder doubled (`rust/rust/…`, `tsx/tsx/…`),
    and the repository `expressjs/router`.
  - 2 GitHub rate-limit cooldowns, 2 structural patterns that do not parse, 1 unknown field (`queryx`), 1 timeout.

  v19's 61: 40 reads of `.git` metadata (`HEAD`, `packed-refs`) for the commit SHA, as in the first run, 5 inputs
  its schema rejected, and failed searches or reads.

## What changed since the first run

| Change | Where | Before → after |
|---|---|---|
| Bare fields (`{"path":…}` without `queries`) are read silently. The warning asked for `{"queries":[…]}`; after it, agents still sent bare fields in 166 of 176 calls over both earlier rounds | native `runtime-base/src/contracts/normalize.rs` | v20 replies carrying it: 127 of 232 → 0 of 247; reply characters 578k → 540k |
| Step 6 of the instructions: stop when *each part of the question* has its evidence, not when more evidence would not change the answer | core `toolContract/instructions.ts` | No measured effect: missing facts 47 → 47 |
| Harness: after each session, stop the processes still running under its private HOME or TMPDIR (v20's idle daemon and its language servers) before removing its folder | `harness/run.mjs`, `harness/lib.mjs` | This run's first attempt stopped at session 104: removing a session's HOME failed (`ENOTEMPTY`) while `gopls` was still writing its cache there. About 90 such processes from finished sessions were still running. Sessions 104–136 ran with the fix |

v19's cost moved too, from $5.16 to $5.54 with nothing changed on its side: run-to-run variation is of that size.
Without the three cold-start questions (GitHub Q1–Q3, cold for v19 only) the ratio is 0.63× ($3.23 against $5.03 on
65 questions).

## Speed

| Tool time | v19 | v20 |
|---|---:|---:|
| Per question, median (parallel calls counted once) | 3.1 s | **1.2 s** |
| GitHub file read, median (90th percentile) | 1.27 s (2.65 s) | **0.01 s (1.17 s)** |
| GitHub history item, median (90th percentile) | 0.90 s (1.89 s) | **0.57 s (1.14 s)** |
| GitHub search, median (90th percentile) | 1.18 s (38.1 s) (`ghSearch`, 24 calls) | 1.18 s (34.2 s) (`ghSearchCode`, 41 calls) |
| Local search, median (90th percentile) | 0.07 s (0.50 s) | 0.07 s (0.51 s) |
| Local file read, median (90th percentile) | 0.03 s (0.08 s) | **0.01 s (0.02 s)** |
| Language server, median (calls) | **6.94 s (4)** | 19.65 s (3) |

Language servers ran on W7 again. v20 still does not pass `GOCACHE` to them, so its `gopls` starts with an empty build
cache in the session's HOME.

## Caching

| | v19 | v20 |
|---|---:|---:|
| Fixed prompt read from cache on the first call (tool descriptions and instructions) | 30.5k tokens | **19.7k tokens** |
| Sessions whose first call wrote the fixed prompt (cold) | 3 of 68 | **0 of 68** |
| Share of input tokens read from cache | 92.7% | 92.2% |

## Setup

As in the [first run](../20.0.0-2026-12-02-v19-v20-shared-tools/README.md#setup), except:

| | |
|---|---|
| v20 | `npm pack` of the local release build, `octocode-mcp 20.0.0+3de4132e`, native SHA-256 `cc7d8b4e…e4d4` (tree at `17cc0ec48` with uncommitted changes, the two above included); same settings, 12 tools |
| Start folder | `neutral-shared-tools-2/`, new for this run, so no prompt is cached from the first run |
| Session | all 136 start events show 8 or 12 tools, connected, 0 skills and no path in this repository |
| Judge | every gap of 2 or more points graded again in reverse order (11 questions) |
| Cost of the round | runs $8.89, judging $12.30 |

## What limits this round

| Limit | Effect |
|---|---|
| One pass | [METHOD.md](../../../METHOD.md#accept-a-cost-claim) accepts a cost claim only after three passes, so its verdict is Inconclusive even where the interval sits below 1.00 |
| Two changes at once | The warning's removal is measured directly in the replies. Step 6's effect cannot be separated from run-to-run variation |
| Leftover processes | Sessions 1–103 ran beside the idle daemons and language servers of earlier sessions, as every earlier round did; sessions 104–136 did not |
| Shared GitHub token, 6 sessions at a time | v20's GitHub times include 337 s of code-search waits |
| Language servers | One question used them, so there are too few calls to time languages. v20's `gopls` had no shared build cache |
| Questions Octocode is developed against | The tool instructions were not searched for the questions' terms before the round |

## Run it again

```bash
DEV=skills-dev/octocode-dev/scripts/dev.mjs
ROUND=packages/octocode-benchmark/harness/rounds/20.0.0-2026-12-02-v19-v20-shared-tools-2.json
node "$DEV" bench run "$ROUND" && node "$DEV" bench judge "$ROUND" first && node "$DEV" bench judge "$ROUND" swap && node "$DEV" bench analyze "$ROUND"
```

Use a new `round`, `campaign` and `neutralCwd` for each run.

Raw records (answers, transcripts, verdicts, `analysis/numbers.json`, `analysis/tables.md`):
`~/octocode-bench-20261202/campaign-shared-tools-2/`.

## Per question

| Question | Title | v20 score | v19 score | v20 vs v19 | v20 calls (failed) | v19 calls (failed) | v20 time | v19 time | v20 input | v19 input | v20 cost | v19 cost |
|---|---|---:|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|
| gh-Q1 | Next.js route-regex result | 8 | 8 | tied | 2 (0) | 3 (0) | 9 s | 13 s | 67.2k | 99.6k | $0.036 | $0.157 |
| gh-Q2 | Repository discovery and bounded absence | 6 | 8 | lost | 5 (0) | 4 (1) | 14 s | 23 s | 67.6k | 181.6k | $0.041 | $0.190 |
| gh-Q3 | Flask route history | 8 | 9 | tied | 3 (0) | 3 (0) | 13 s | 15 s | 70.8k | 102.8k | $0.046 | $0.165 |
| gh-Q4 | Axios redirect implementation across repositories | 8 | 7 | tied | 8 (0) | 4 (0) | 25 s | 73 s | 127.4k | 181.1k | $0.074 | $0.089 |
| gh-Q5 | Vue hydration diff review | 9 | 9 | tied | 2 (0) | 1 (0) | 18 s | 22 s | 74.0k | 82.9k | $0.066 | $0.111 |
| gh-Q6 | Express router cross-repository trace | 9 | 10 | tied | 9 (1) | 7 (0) | 66 s | 59 s | 144.4k | 213.3k | $0.061 | $0.070 |
| gh-Q7 | Zustand's Next.js integration contract | 8 | 8 | tied | 2 (0) | 2 (0) | 10 s | 15 s | 45.3k | 71.1k | $0.030 | $0.054 |
| gh-Q8 | VS Code keybinding dispatch | 8 | 8 | tied | 4 (0) | 4 (0) | 39 s | 36 s | 67.5k | 139.2k | $0.034 | $0.057 |
| gh-Q9 | Fastify lifecycle contract | 9 | 9 | tied | 4 (0) | 2 (0) | 11 s | 13 s | 68.7k | 66.9k | $0.037 | $0.037 |
| gh-Q10 | Axios repository and Node entry chain | 9 | 9 | tied | 6 (0) | 5 (0) | 14 s | 23 s | 94.5k | 142.9k | $0.046 | $0.064 |
| gh-Q11 | Esbuild JavaScript-to-Go service boundary | 8 | 8 | tied | 10 (0) | 8 (1) | 60 s | 70 s | 124.8k | 185.1k | $0.072 | $0.099 |
| gh-Q12 | Stream and EventEmitter wiring | 8 | 8 | tied | 1 (0) | 2 (0) | 11 s | 16 s | 44.6k | 66.8k | $0.028 | $0.040 |
| gh-Q13 | Redis security issue and fix PR | 7.5 | 10 | lost | 4 (0) | 2 (0) | 15 s | 19 s | 75.5k | 105.6k | $0.058 | $0.063 |
| gh-Q14 | Vitest’s dependency on Vite | 9 | 9 | tied | 1 (0) | 3 (0) | 9 s | 17 s | 44.5k | 105.1k | $0.024 | $0.057 |
| gh-Q15 | Hono JSX array component PR | 8 | 8 | tied | 2 (0) | 2 (0) | 14 s | 18 s | 73.8k | 106.8k | $0.046 | $0.053 |
| gh-Q16 | ESLint parser dependency chain | 8 | 7 | tied | 2 (0) | 6 (0) | 12 s | 21 s | 66.6k | 141.7k | $0.025 | $0.057 |
| gh-Q17 | Next.js fetch request memoization | 10 | 10 | tied | 8 (0) | 6 (0) | 26 s | 36 s | 124.4k | 217.3k | $0.071 | $0.099 |
| gh-Q18 | Vite dependency-section membership | 10 | 10 | tied | 3 (0) | 2 (0) | 17 s | 21 s | 69.1k | 68.8k | $0.043 | $0.057 |
| gh-Q19 | Node child-process async and sync paths | 9 | 7 | won | 4 (0) | 4 (0) | 55 s | 28 s | 98.3k | 148.7k | $0.073 | $0.095 |
| gh-Q20 | Actions toolkit exec output path | 10 | 10 | tied | 6 (0) | 4 (0) | 21 s | 27 s | 96.7k | 139.5k | $0.067 | $0.072 |
| gh-Q21 | LangChain createAgent flow and graph | 9 | 9 | tied | 12 (0) | 6 (0) | 57 s | 40 s | 210.0k | 318.8k | $0.158 | $0.222 |
| gh-Q22 | Axios release-range compare | 9 | 7 | won | 3 (0) | 2 (0) | 18 s | 17 s | 110.4k | 103.9k | $0.066 | $0.054 |
| gh-Q23 | Linux write() syscall to VFS dispatch flow | 10 | 7.5 | won | 4 (0) | 3 (0) | 18 s | 27 s | 100.6k | 104.1k | $0.068 | $0.064 |
| gh-Q24 | Axios buildFullPath blast radius | 8 | 8 | tied | 3 (0) | 3 (0) | 19 s | 22 s | 71.6k | 103.9k | $0.046 | $0.063 |
| gh-Q25 | Axios PR selected-patch and review thread | 8 | 9 | tied | 3 (0) | 2 (0) | 18 s | 22 s | 104.3k | 104.4k | $0.062 | $0.060 |
| gh-Q26 | Zustand documentation surface | 9 | 10 | tied | 4 (0) | 5 (0) | 15 s | 20 s | 90.1k | 135.4k | $0.039 | $0.060 |
| gh-Q27 | React Query public API surface | 9 | 6.5 | won | 3 (0) | 2 (0) | 20 s | 17 s | 72.4k | 66.4k | $0.064 | $0.040 |
| gh-Q28 | Hermes agent memory management | 9 | 7.5 | unresolved | 6 (0) | 4 (0) | 47 s | 54 s | 120.8k | 211.5k | $0.140 | $0.137 |
| gh-Q29 | MCP HTTP transport authorization flow | 9 | 8 | tied | 4 (0) | 8 (0) | 43 s | 54 s | 102.3k | 263.8k | $0.082 | $0.116 |
| gh-Q30 | Chromium inter-process communication | 6 | 6 | tied | 4 (2) | 3 (0) | 77 s | 38 s | 70.3k | 108.0k | $0.047 | $0.062 |
| lc-Q1 | Tokio's free spawn_blocking function | 10 | 10 | tied | 3 (0) | 4 (0) | 9 s | 17 s | 70.9k | 135.3k | $0.037 | $0.046 |
| lc-Q2 | Lodash chunk body | 10 | 10 | tied | 2 (0) | 5 (3) | 8 s | 15 s | 66.3k | 166.5k | $0.026 | $0.048 |
| lc-Q3 | Prometheus chunk encoding directory | 10 | 9 | tied | 2 (0) | 7 (2) | 7 s | 25 s | 44.8k | 211.5k | $0.025 | $0.073 |
| lc-Q4 | Redis listpack encoding constant | 10 | 10 | tied | 2 (1) | 3 (1) | 8 s | 13 s | 66.3k | 134.7k | $0.024 | $0.045 |
| lc-Q5 | Cats Functor type class | 10 | 10 | tied | 2 (0) | 4 (1) | 8 s | 14 s | 68.0k | 131.3k | $0.028 | $0.038 |
| lc-Q6 | Django get_random_string | 10 | 10 | tied | 2 (0) | 4 (2) | 8 s | 16 s | 66.6k | 137.3k | $0.025 | $0.050 |
| lc-Q7 | Excalidraw isTextBindableContainer call sites | 9 | 9 | tied | 1 (0) | 3 (1) | 9 s | 16 s | 44.7k | 105.3k | $0.027 | $0.063 |
| lc-Q8 | Prometheus NewRangeQuery callers | 10 | 10 | tied | 1 (0) | 7 (1) | 7 s | 27 s | 44.4k | 271.4k | $0.023 | $0.109 |
| lc-Q9 | Tokio fs functions that skip asyncify | 10 | 10 | tied | 5 (1) | 6 (3) | 21 s | 25 s | 151.6k | 200.7k | $0.083 | $0.112 |
| lc-Q10 | Django SuspiciousOperation subclasses | 10 | 10 | tied | 2 (0) | 6 (2) | 9 s | 17 s | 46.3k | 143.8k | $0.034 | $0.069 |
| lc-Q11 | Django query.py outline | 10 | 10 | tied | 2 (0) | 8 (2) | 10 s | 23 s | 75.0k | 228.9k | $0.050 | $0.092 |
| lc-Q12 | Excalidraw package dependency sections | 10 | 10 | tied | 2 (1) | 5 (4) | 8 s | 19 s | 44.7k | 185.4k | $0.026 | $0.079 |
| lc-Q13 | Tokio backtrace dependency | 10 | 10 | tied | 4 (0) | 7 (2) | 9 s | 17 s | 91.7k | 144.9k | $0.034 | $0.063 |
| lc-Q14 | Guava ForwardingCollection subclasses | 10 | 9 | tied | 4 (0) | 5 (2) | 11 s | 18 s | 69.7k | 173.5k | $0.038 | $0.060 |
| lc-Q15 | Redis setGenericCommand callers | 10 | 9 | tied | 1 (0) | 2 (1) | 9 s | 12 s | 44.6k | 102.4k | $0.026 | $0.043 |
| lc-Q16 | Newtonsoft license headers behind a BOM | 10 | 8 | won | 5 (2) | 5 (0) | 11 s | 19 s | 92.8k | 139.0k | $0.040 | $0.058 |
| lc-Q17 | Checker declarations in an 8 MB fixture | 10 | 10 | tied | 3 (1) | 3 (2) | 8 s | 13 s | 45.1k | 100.4k | $0.027 | $0.040 |
| lc-Q18 | LangChain v1 langgraph pin and lock | 9 | 9 | tied | 2 (0) | 4 (2) | 7 s | 16 s | 45.0k | 136.8k | $0.025 | $0.048 |
| lc-Q19 | TypeScript assignability diagnostic codes | 10 | 10 | tied | 2 (1) | 7 (3) | 8 s | 24 s | 45.3k | 212.6k | $0.029 | $0.070 |
| lc-Q20 | Histogram in Rust versus Go | 10 | 10 | tied | 3 (1) | 5 (1) | 9 s | 17 s | 67.7k | 144.4k | $0.030 | $0.069 |
| lc-Q21 | Django non-ASCII static file | 9 | 10 | tied | 2 (0) | 3 (2) | 8 s | 15 s | 44.6k | 104.4k | $0.025 | $0.054 |
| lc-Q22 | pkg/errors in Prometheus | 10 | 6.5 | won | 2 (0) | 4 (1) | 11 s | 19 s | 45.2k | 106.1k | $0.032 | $0.057 |
| lc-Q23 | Prometheus target relabeling function | 10 | 10 | tied | 4 (0) | 8 (2) | 37 s | 38 s | 69.3k | 181.8k | $0.032 | $0.081 |
| lc-Q24 | TypeScript compiler pins across three repos | 10 | 10 | tied | 2 (0) | 4 (2) | 10 s | 21 s | 46.7k | 148.1k | $0.017 | $0.070 |
| lc-Q25 | Kubelet eviction decisions | 10 | 10 | tied | 3 (0) | 2 (1) | 15 s | 14 s | 70.7k | 103.1k | $0.043 | $0.043 |
| lc-Q26 | Sorted-set add option conflicts | 10 | 10 | tied | 2 (0) | 4 (2) | 22 s | 18 s | 68.1k | 136.8k | $0.032 | $0.046 |
| lc-Q27 | Tokio work-stealing search | 10 | 9 | tied | 4 (1) | 4 (0) | 19 s | 26 s | 94.0k | 106.7k | $0.051 | $0.067 |
| lc-Q28 | Django CSRF checks on HTTPS | 10 | 10 | tied | 2 (0) | 4 (2) | 10 s | 16 s | 68.7k | 139.9k | $0.035 | $0.057 |
| lc-Q29 | Guava cache weight eviction | 10 | 10 | tied | 2 (0) | 8 (0) | 13 s | 24 s | 70.5k | 144.6k | $0.042 | $0.078 |
| lc-Q30 | JSON lexer surrogate pairs | 10 | 10 | tied | 3 (1) | 5 (2) | 10 s | 19 s | 68.9k | 139.7k | $0.034 | $0.058 |
| wf-W2 | Click 8.1.7 to 8.1.8 | 9 | 9 | tied | 2 (0) | 12 (0) | 16 s | 65 s | 72.9k | 589.1k | $0.060 | $0.320 |
| wf-W3 | Vite's server.warmup option | 8 | 8 | tied | 7 (0) | 6 (0) | 20 s | 22 s | 117.8k | 142.7k | $0.052 | $0.077 |
| wf-W4 | Pallets repositories and their Python floor | 10 | 10 | tied | 3 (1) | 3 (0) | 59 s | 15 s | 89.7k | 101.8k | $0.034 | $0.047 |
| wf-W5 | Go http.Server.Shutdown | 10 | 8 | won | 4 (0) | 2 (0) | 13 s | 22 s | 71.5k | 102.7k | $0.045 | $0.049 |
| wf-W7 | Callers of Head.Appender | 6 | 4 | won | 7 (0) | 8 (3) | 72 s | 67 s | 157.3k | 306.1k | $0.120 | $0.147 |
| wf-W8 | Django's largest modules | 10 | 10 | tied | 3 (1) | 5 (1) | 20 s | 38 s | 89.6k | 178.4k | $0.039 | $0.076 |
| wf-W9 | Unsafe code in Tokio's AsyncRead impls | 10 | 9 | tied | 4 (0) | 8 (1) | 22 s | 48 s | 111.6k | 247.5k | $0.096 | $0.199 |
| wf-W10 | Excalidraw's delete action | 10 | 10 | tied | 9 (3) | 9 (5) | 31 s | 34 s | 327.4k | 373.0k | $0.150 | $0.181 |
