# v19 vs v20, GitHub and local tools, third run: 68 research questions

The upgrade guide with these results is [Octocode 20](../../../../../docs/V20.md#results). This run repeats the
[second shared-tools run](../20.0.0-2026-12-02-v19-v20-shared-tools-2/README.md) with the same tools, settings and
questions on the v20 build of the [third `gh` round](../20.0.0-2026-12-03-v20-gh-3/README.md), and warms each arm's
prompt cache before the first question. v19 is the same `19.1.0` install.

## Result

v20 again answered better and for less. On 68 questions it scored 9.15 against v19's 8.71 (9 wins, 3 losses, 56 ties,
none unresolved) and cost $3.48 against $5.25 (per question 0.63×, 95% interval 0.57–0.70; second run 0.60×). It read
half the input tokens per question (median), took a third less time (median) and failed 7% of its tool calls against
21%.

| All 68 questions | v19 (19.1.0) | v20 (20.0.0 build `beb91289`) |
|---|---:|---:|
| Tools listed | 8 | 12 |
| Answer quality, mean (0–10) | 8.71 | **9.15** |
| Answers scored 10 / 8 or more | 31 / 52 | **34 / 62** |
| Against the other: won / tied / lost / unresolved | 3 / 56 / 9 / 0 | **9** / 56 / 3 / 0 |
| Facts on the 43 answers with a fact key: right / missing / wrong / unsupported | 269 / **44** / 7 / 5 | **275** / 45 / **1 / 4** |
| Answers with every fact right | 15 | **19** |
| Failed tool calls | 69 of 324 (21%) | **16 of 246 (7%)** |
| Model calls | 299 | **235** |
| Time per question, median | 20.6 s | **13.1 s** |
| Tool time per question, median | 3.3 s | **1.1 s** |
| Input tokens per question, median | 144.9k | **70.9k** |
| ↳ new input, median | 7.8k | **4.8k** |
| ↳ cached re-reads, median | 134.2k | **65.0k** |
| Output tokens per question, median | 1.8k | **1.3k** |
| Reply characters, all questions | 1.11M | **0.59M** |
| Model cost, 68 questions | $5.25 | **$3.48** |

## By question set

| | v19 | v20 |
|---|---:|---:|
| **30 GitHub questions** | | |
| Answer quality, mean | 7.83 | **8.50** |
| Answers scored 10 / 8 or more | 3 / 18 | **6 / 25** |
| Won / tied / lost | 2 / 23 / 5 | **5** / 23 / 2 |
| Facts right / missing / wrong / unsupported (30 answers) | 229 / **42** / 6 / 5 | **234** / 43 / **1 / 4** |
| Failed tool calls | **2 of 108** | 3 of 133 |
| Time per question, median | 25.2 s | **16.4 s** (360 s of code-search waits in all) |
| Input tokens, median (new / cached) | 124.1k (8.2k / 115.1k) | **76.0k (7.0k / 67.8k)** |
| Cost, 30 questions | $2.21 | **$1.84** (0.80×, 0.72–0.87; lower on 22 of 30) |
| **30 questions on code on disk** | | |
| Answer quality, mean | 9.58 | **9.75** |
| Answers scored 10 / 8 or more | 25 / 28 | 25 / **29** |
| Won / tied / lost | 1 / 27 / 2 | **2** / 27 / 1 |
| Facts right / missing / wrong (13 answers with a fact key) | 40 / 2 / 1 | **41 / 2 / 0** |
| Failed tool calls | 55 of 162 | **11 of 76** |
| Time per question, median | 18.6 s | **10.0 s** |
| Input tokens, median (new / cached) | 157.1k (7.2k / 143.4k) | **68.0k (4.0k / 64.0k)** |
| Cost, 30 questions | $2.11 | **$1.04** (0.50×, 0.44–0.57; lower on 30 of 30) |
| **4 GitHub workflows (W2–W5)** | | |
| Answer quality, mean | 8.88 | **9.50** |
| Won / tied / lost | 0 / 3 / 1 | **1** / 3 / 0 |
| Cost | $0.37 | **$0.21** (0.67×, 0.38–1.14) |
| **4 workflows on disk (W7–W10)** | | |
| Answer quality, mean | 8.50 | **9.13** |
| Won / tied / lost | 0 / 3 / 1 | **1** / 3 / 0 |
| Failed tool calls | 12 of 34 | **1 of 19** |
| Cost | $0.57 | **$0.39** (0.63×, 0.46–1.01) |

- **Wins**, in both gradings:
  - GitHub Q14 (9 against 2): v19 placed `vite` in Vitest's `dependencies`, where it is a devDependency.
  - Disk Q18 (10 against 4.5): v19 guessed the lock-file lines from an offset, one too high.
  - Disk Q10 (10 against 6): v19 gave all seven `core/exceptions.py` lines one too low.
  - GitHub Q23 (10 against 6.5): v19 described `rw_verify_area` from memory, wrongly.
  - The others: GitHub Q6, Q16 and Q27, and workflows W5 and W7.
- **Losses:**
  - GitHub Q2 (7 against 9): as in the second run, v20 searched only `index.ts` itself.
  - GitHub Q26 (3 against 6.5): v20 reported no documentation sections and no `create` page.
  - Disk Q11 (6.5 against 10): v20 headed its answer with counts it corrected further down.
- **Failed calls.** 9 of v20's 16 named a local tool without the server's prefix (`structureSearch` 5, `astSearch` 3,
  `localSearch` 1); the second run had 7 of these. Its others: 3 inputs its schema rejected (`after:` with a colon,
  `queryes`, `fields` outside the query), 2 code-search rate limits, 1 pattern that does not parse, 1 path refused.
  v19's 69: 38 reads of `.git` metadata (`HEAD`, `packed-refs`) for the commit SHA, as in the earlier runs, and
  failed searches, reads and inputs.

## What changed since the second run

| Change | Where | Effect here |
|---|---|---|
| `matchString` takes every name in one call (instruction step 4); `ghSearchCode` `path` names `ghGetFileContent` `matchString` for several names in one file | core `toolContract/instructions.ts`, `tools/ghSearchCode.ts` | GitHub quality 8.52 → 8.50, GitHub cost 0.69× → 0.80× v19; within one pass's spread |
| Step 6 back to "stop when more evidence would not change it" | core `toolContract/instructions.ts` | The second run's wording had no measured effect |
| One untimed warm-up session per arm before the round | round manifest (`warmup`) | In the second run v19 wrote its whole prompt to the cache on the round's first three questions, and the ratio without them was 0.63×; here no question started cold, and the ratio is 0.63× |

v19's own mean moved from 8.93 to 8.71 between the two runs on the same install, and its GitHub mean from 8.35 to
7.83: gaps of that size are within what one pass varies.

## Setup

As in the [second run](../20.0.0-2026-12-02-v19-v20-shared-tools-2/README.md#setup), except:

| | |
|---|---|
| v20 | packed release build `20.0.0+3de4132e`, native SHA-256 `beb91289…c998`; same settings, 12 tools |
| Start folder | `neutral-shared-tools-3/`, new for this run |
| Warm-up | one session per arm before the first question, stored apart and left out of every table |
| Judge | every gap of 2 or more points graded again in reverse order (12 questions) |

## What limits this round

| Limit | Effect |
|---|---|
| One pass | [METHOD.md](../../../METHOD.md#accept-a-cost-claim) accepts a cost claim only after three passes |
| Shared GitHub token, 6 sessions at a time | v20's GitHub times include 360 s of code-search waits |
| Questions Octocode is developed against | The tool instructions were not searched for the questions' terms before the round |

## Run it again

```bash
DEV=skills-dev/octocode-dev/scripts/dev.mjs
ROUND=packages/octocode-benchmark/harness/rounds/20.0.0-2026-12-03-v19-v20-shared-tools-3.json
node "$DEV" bench run "$ROUND" && node "$DEV" bench judge "$ROUND" first && node "$DEV" bench judge "$ROUND" swap && node "$DEV" bench analyze "$ROUND"
```

Use a new `round`, `campaign` and `neutralCwd` for each run.

Raw records (answers, transcripts, verdicts, `analysis/numbers.json`, `analysis/tables.md`):
`~/octocode-bench-20261202/campaign-shared-tools-3/`.

## Per question

Scores are the mean of both gradings where a question was graded again in reverse order; a win counts only when both agree.

| Question | Title | v20 score | v19 score | v20 vs v19 | v20 calls (failed) | v19 calls (failed) | v20 time | v19 time | v20 input | v19 input | v20 cost | v19 cost |
|---|---|---:|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|
| gh-Q1 | Next.js route-regex result | 7 | 7 | tied | 2 (0) | 3 (0) | 10 s | 12 s | 67.2k | 99.4k | $0.029 | $0.037 |
| gh-Q2 | Repository discovery and bounded absence | 7 | 9 | lost | 4 (0) | 4 (0) | 14 s | 21 s | 89.8k | 145.6k | $0.035 | $0.069 |
| gh-Q3 | Flask route history | 9 | 10 | tied | 3 (0) | 3 (0) | 12 s | 13 s | 70.9k | 101.8k | $0.039 | $0.041 |
| gh-Q4 | Axios redirect implementation across repositories | 7 | 7 | tied | 14 (0) | 4 (0) | 32 s | 72 s | 183.1k | 179.6k | $0.093 | $0.080 |
| gh-Q5 | Vue hydration diff review | 9 | 8 | tied | 2 (0) | 1 (0) | 18 s | 24 s | 75.5k | 82.9k | $0.070 | $0.113 |
| gh-Q6 | Express router cross-repository trace | 9.5 | 7.5 | won | 7 (0) | 7 (0) | 65 s | 62 s | 141.7k | 220.9k | $0.054 | $0.081 |
| gh-Q7 | Zustand's Next.js integration contract | 8 | 7 | tied | 1 (0) | 2 (0) | 10 s | 16 s | 45.3k | 71.1k | $0.029 | $0.053 |
| gh-Q8 | VS Code keybinding dispatch | 8 | 8 | tied | 5 (0) | 3 (0) | 35 s | 28 s | 91.5k | 100.7k | $0.042 | $0.041 |
| gh-Q9 | Fastify lifecycle contract | 8 | 9 | tied | 2 (0) | 2 (0) | 9 s | 13 s | 45.2k | 66.7k | $0.027 | $0.036 |
| gh-Q10 | Axios repository and Node entry chain | 10 | 9 | tied | 4 (0) | 4 (1) | 14 s | 16 s | 69.6k | 112.9k | $0.040 | $0.073 |
| gh-Q11 | Esbuild JavaScript-to-Go service boundary | 8 | 7 | tied | 8 (0) | 4 (0) | 72 s | 26 s | 173.6k | 146.2k | $0.087 | $0.086 |
| gh-Q12 | Stream and EventEmitter wiring | 7 | 7 | tied | 1 (0) | 3 (0) | 11 s | 60 s | 44.6k | 100.9k | $0.028 | $0.054 |
| gh-Q13 | Redis security issue and fix PR | 10 | 9 | tied | 4 (0) | 3 (0) | 16 s | 21 s | 73.7k | 151.6k | $0.058 | $0.079 |
| gh-Q14 | Vitest’s dependency on Vite | 9 | 2 | won | 1 (0) | 2 (0) | 9 s | 9 s | 45.1k | 67.7k | $0.026 | $0.035 |
| gh-Q15 | Hono JSX array component PR | 8 | 8 | tied | 2 (0) | 2 (0) | 17 s | 17 s | 76.4k | 109.3k | $0.052 | $0.065 |
| gh-Q16 | ESLint parser dependency chain | 8 | 6 | won | 3 (0) | 5 (0) | 11 s | 19 s | 67.0k | 138.7k | $0.028 | $0.052 |
| gh-Q17 | Next.js fetch request memoization | 10 | 10 | tied | 6 (0) | 4 (0) | 23 s | 95 s | 95.2k | 138.7k | $0.063 | $0.085 |
| gh-Q18 | Vite dependency-section membership | 10 | 10 | tied | 2 (0) | 1 (0) | 14 s | 20 s | 68.0k | 68.1k | $0.035 | $0.051 |
| gh-Q19 | Node child-process async and sync paths | 9 | 8 | tied | 16 (2) | 7 (1) | 122 s | 88 s | 205.7k | 235.7k | $0.131 | $0.124 |
| gh-Q20 | Actions toolkit exec output path | 10 | 9 | tied | 4 (0) | 5 (0) | 15 s | 62 s | 72.7k | 172.6k | $0.056 | $0.078 |
| gh-Q21 | LangChain createAgent flow and graph | 9 | 9 | tied | 10 (1) | 9 (0) | 112 s | 68 s | 360.9k | 403.8k | $0.218 | $0.228 |
| gh-Q22 | Axios release-range compare | 9 | 8 | tied | 2 (0) | 2 (0) | 14 s | 16 s | 80.4k | 103.9k | $0.058 | $0.053 |
| gh-Q23 | Linux write() syscall to VFS dispatch flow | 10 | 6.5 | won | 5 (0) | 3 (0) | 21 s | 50 s | 125.5k | 102.0k | $0.073 | $0.063 |
| gh-Q24 | Axios buildFullPath blast radius | 9 | 9 | tied | 2 (0) | 3 (0) | 34 s | 34 s | 67.5k | 135.3k | $0.036 | $0.048 |
| gh-Q25 | Axios PR selected-patch and review thread | 9 | 9 | tied | 2 (0) | 2 (0) | 16 s | 20 s | 75.6k | 104.4k | $0.053 | $0.061 |
| gh-Q26 | Zustand documentation surface | 3 | 6.5 | lost | 5 (0) | 6 (0) | 17 s | 54 s | 113.4k | 203.5k | $0.041 | $0.060 |
| gh-Q27 | React Query public API surface | 9.5 | 6.5 | won | 2 (0) | 2 (0) | 16 s | 16 s | 71.8k | 66.8k | $0.052 | $0.039 |
| gh-Q28 | Hermes agent memory management | 8 | 8 | tied | 5 (0) | 4 (0) | 21 s | 57 s | 129.7k | 180.0k | $0.127 | $0.152 |
| gh-Q29 | MCP HTTP transport authorization flow | 9 | 8 | tied | 6 (0) | 4 (0) | 51 s | 47 s | 128.8k | 145.5k | $0.095 | $0.082 |
| gh-Q30 | Chromium inter-process communication | 8 | 7 | tied | 3 (0) | 4 (0) | 17 s | 47 s | 77.0k | 144.3k | $0.063 | $0.085 |
| lc-Q1 | Tokio's free spawn_blocking function | 10 | 10 | tied | 3 (0) | 5 (1) | 9 s | 17 s | 70.7k | 139.3k | $0.035 | $0.056 |
| lc-Q2 | Lodash chunk body | 10 | 10 | tied | 2 (0) | 5 (3) | 9 s | 16 s | 66.4k | 166.1k | $0.026 | $0.046 |
| lc-Q3 | Prometheus chunk encoding directory | 10 | 10 | tied | 2 (0) | 5 (0) | 8 s | 18 s | 44.9k | 137.7k | $0.027 | $0.057 |
| lc-Q4 | Redis listpack encoding constant | 10 | 10 | tied | 2 (1) | 4 (2) | 7 s | 15 s | 66.2k | 134.7k | $0.023 | $0.045 |
| lc-Q5 | Cats Functor type class | 10 | 10 | tied | 3 (0) | 6 (2) | 8 s | 18 s | 66.9k | 203.2k | $0.027 | $0.058 |
| lc-Q6 | Django get_random_string | 10 | 10 | tied | 2 (0) | 4 (2) | 8 s | 14 s | 68.5k | 135.3k | $0.031 | $0.043 |
| lc-Q7 | Excalidraw isTextBindableContainer call sites | 10 | 10 | tied | 1 (0) | 12 (4) | 9 s | 30 s | 44.7k | 277.7k | $0.027 | $0.154 |
| lc-Q8 | Prometheus NewRangeQuery callers | 10 | 10 | tied | 1 (0) | 8 (1) | 8 s | 33 s | 44.5k | 282.2k | $0.024 | $0.138 |
| lc-Q9 | Tokio fs functions that skip asyncify | 10 | 9 | tied | 4 (1) | 6 (2) | 19 s | 28 s | 125.1k | 157.2k | $0.069 | $0.112 |
| lc-Q10 | Django SuspiciousOperation subclasses | 10 | 6 | won | 5 (2) | 4 (2) | 14 s | 18 s | 94.4k | 157.0k | $0.052 | $0.079 |
| lc-Q11 | Django query.py outline | 6.5 | 10 | lost | 2 (0) | 5 (2) | 11 s | 19 s | 74.8k | 146.1k | $0.048 | $0.070 |
| lc-Q12 | Excalidraw package dependency sections | 10 | 10 | tied | 2 (0) | 6 (2) | 8 s | 23 s | 44.9k | 183.8k | $0.027 | $0.075 |
| lc-Q13 | Tokio backtrace dependency | 9 | 10 | tied | 3 (0) | 6 (2) | 9 s | 20 s | 46.9k | 174.7k | $0.035 | $0.060 |
| lc-Q14 | Guava ForwardingCollection subclasses | 10 | 10 | tied | 1 (0) | 6 (3) | 11 s | 20 s | 44.7k | 174.6k | $0.029 | $0.069 |
| lc-Q15 | Redis setGenericCommand callers | 10 | 10 | tied | 1 (0) | 3 (1) | 9 s | 17 s | 44.9k | 137.9k | $0.027 | $0.056 |
| lc-Q16 | Newtonsoft license headers behind a BOM | 10 | 10 | tied | 5 (1) | 5 (1) | 11 s | 20 s | 70.6k | 138.7k | $0.042 | $0.057 |
| lc-Q17 | Checker declarations in an 8 MB fixture | 10 | 10 | tied | 2 (0) | 5 (3) | 7 s | 18 s | 44.8k | 136.8k | $0.025 | $0.051 |
| lc-Q18 | LangChain v1 langgraph pin and lock | 10 | 4.5 | won | 3 (1) | 2 (0) | 7 s | 12 s | 44.6k | 66.6k | $0.024 | $0.033 |
| lc-Q19 | TypeScript assignability diagnostic codes | 10 | 10 | tied | 3 (0) | 9 (3) | 9 s | 36 s | 69.0k | 255.8k | $0.033 | $0.091 |
| lc-Q20 | Histogram in Rust versus Go | 10 | 10 | tied | 5 (3) | 4 (1) | 13 s | 15 s | 92.3k | 138.0k | $0.043 | $0.056 |
| lc-Q21 | Django non-ASCII static file | 9 | 10 | tied | 3 (0) | 5 (2) | 10 s | 22 s | 68.2k | 173.8k | $0.031 | $0.064 |
| lc-Q22 | pkg/errors in Prometheus | 9 | 9 | tied | 2 (0) | 4 (1) | 11 s | 17 s | 45.3k | 108.2k | $0.033 | $0.066 |
| lc-Q23 | Prometheus target relabeling function | 9 | 10 | tied | 3 (1) | 5 (3) | 13 s | 23 s | 91.0k | 172.0k | $0.039 | $0.064 |
| lc-Q24 | TypeScript compiler pins across three repos | 10 | 10 | tied | 2 (1) | 7 (4) | 10 s | 25 s | 45.6k | 197.6k | $0.031 | $0.102 |
| lc-Q25 | Kubelet eviction decisions | 10 | 10 | tied | 2 (0) | 4 (1) | 13 s | 18 s | 70.1k | 139.7k | $0.041 | $0.056 |
| lc-Q26 | Sorted-set add option conflicts | 10 | 10 | tied | 2 (0) | 4 (2) | 11 s | 16 s | 67.8k | 136.3k | $0.031 | $0.048 |
| lc-Q27 | Tokio work-stealing search | 10 | 10 | tied | 3 (0) | 5 (2) | 13 s | 22 s | 70.8k | 190.5k | $0.045 | $0.083 |
| lc-Q28 | Django CSRF checks on HTTPS | 10 | 9 | tied | 2 (0) | 5 (0) | 11 s | 17 s | 69.2k | 145.9k | $0.038 | $0.074 |
| lc-Q29 | Guava cache weight eviction | 10 | 10 | tied | 2 (0) | 7 (0) | 12 s | 22 s | 69.6k | 180.1k | $0.039 | $0.075 |
| lc-Q30 | JSON lexer surrogate pairs | 10 | 10 | tied | 3 (0) | 6 (3) | 12 s | 20 s | 69.1k | 214.6k | $0.036 | $0.071 |
| wf-W2 | Click 8.1.7 to 8.1.8 | 9 | 9 | tied | 2 (0) | 9 (0) | 15 s | 42 s | 73.0k | 395.5k | $0.060 | $0.204 |
| wf-W3 | Vite's server.warmup option | 9 | 9 | tied | 8 (0) | 5 (0) | 25 s | 20 s | 124.7k | 136.3k | $0.074 | $0.053 |
| wf-W4 | Pallets repositories and their Python floor | 10 | 10 | tied | 3 (1) | 3 (0) | 13 s | 15 s | 89.7k | 101.8k | $0.033 | $0.054 |
| wf-W5 | Go http.Server.Shutdown | 10 | 7.5 | won | 5 (0) | 3 (0) | 15 s | 33 s | 72.3k | 104.8k | $0.048 | $0.060 |
| wf-W7 | Callers of Head.Appender | 8.5 | 6 | won | 8 (0) | 9 (2) | 93 s | 91 s | 217.8k | 307.0k | $0.168 | $0.133 |
| wf-W8 | Django's largest modules | 10 | 10 | tied | 3 (1) | 7 (2) | 17 s | 70 s | 90.5k | 224.9k | $0.042 | $0.099 |
| wf-W9 | Unsafe code in Tokio's AsyncRead impls | 9 | 8 | tied | 4 (0) | 10 (5) | 55 s | 74 s | 109.7k | 370.1k | $0.086 | $0.149 |
| wf-W10 | Excalidraw's delete action | 9 | 10 | tied | 4 (0) | 8 (3) | 46 s | 36 s | 138.7k | 337.1k | $0.099 | $0.187 |
