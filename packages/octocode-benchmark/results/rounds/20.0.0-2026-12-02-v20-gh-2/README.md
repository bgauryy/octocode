# v20 vs the GitHub CLI, second run: 34 GitHub questions

The upgrade guide with these results is [Octocode 20](../../../../../docs/V20.md#against-the-github-cli). This run
repeats the [first v20 vs `gh` round](../20.0.0-2026-12-02-v20-gh/README.md) on a new v20 build, with v20 limited to
its default GitHub tools. The `gh` arm is unchanged.

**Third run:** [20.0.0-2026-12-03-v20-gh-3](../20.0.0-2026-12-03-v20-gh-3/README.md) repeats this round on a newer v20
build, with a cache warm-up and a third arm using v20 through its CLI; the upgrade guide reports that run.

## Result

v20 scored a little higher than the `gh` agent and still cost more. On 34 questions it scored 8.69 against 8.51 (4
wins, 2 losses, 25 ties, 3 unresolved) and cost $1.85 against $1.28 (per question 1.40×, 95% interval 1.25–1.58). In
the first round it scored 8.63 against 8.87 at 1.45×. The `gh` arm's own mean moved from 8.87 to 8.51 between the two
runs, so a gap this size is within what one pass varies.

| All 34 questions | v20 (20.0.0 build `cc7d8b4e`) | `gh` 2.96.0, read-only |
|---|---:|---:|
| Tools listed | 6 (GitHub) | 1 (Bash, `gh` and 11 text filters) |
| Answer quality, mean (0–10) | **8.69** | 8.51 |
| Answers scored 10 / 8 or more | **7 / 30** | 3 / 29 |
| Against the other: won / tied / lost / unresolved | **4** / 25 / 2 / 3 | 2 / 25 / 4 / 3 |
| Facts on the 30 GitHub questions: right / missing / wrong / unsupported | **237** / 42 / **0 / 3** | 236 / **34** / 2 / 10 |
| Failed tool calls | **2 of 140 (1%)** | 14 of 139 (10%) |
| Model calls | **122** | 135 |
| Time per question, median | **15.7 s** | 17.0 s |
| Tool time per question, median | **2.1 s** | 3.5 s |
| Input tokens per question, median | 45.7k | **27.3k** |
| ↳ new input, median | 7.1k | **4.2k** |
| ↳ cached re-reads, median | 37.6k | **23.2k** |
| Output tokens per question, median | **1.6k** | **1.6k** |
| Reply characters, all questions | 311k | **196k** |
| Model cost, 34 questions | $1.85 | **$1.28** |

| | v20 | `gh` |
|---|---:|---:|
| **30 GitHub questions** | | |
| Answer quality, mean | **8.58** | 8.45 |
| Won / tied / lost / unresolved | **3** / 22 / 2 / 3 | 2 / 22 / 3 / 3 |
| Time per question, median | **15.8 s** | 16.9 s |
| Cost, 30 questions | $1.68 | **$1.15** (v20 1.43×, 1.26–1.61) |
| **4 GitHub workflows (W2–W5)** | | |
| Answer quality, mean | **9.50** | 9.00 |
| Won / tied / lost | **1** / 3 / 0 | 0 / 3 / 1 |
| Time per question, median | **13.9 s** | 17.4 s |
| Cost | $0.17 | **$0.14** (v20 1.26×, 0.97–1.92) |

- **Wins.** Q10: the `gh` agent sent Node's `require()` through an `exports` condition that does not exist (9 against
  5). Q18: only v20 checked `peerDependenciesMeta.sass.optional` (10 against 7.5). Q28 and W5 also went to v20.
- **Losses.** Q11 (7 against 10) and Q12 (7 against 9): v20 stopped before the last steps of the trace, the Go-side
  dispatch in esbuild and `addListener` → `_addListener` in Node.
- **The first round's 6 losses and unresolved questions** (Q2, Q8, Q13, Q15, Q19, Q23) are all ties here.
- **Missing facts did not fall:** 42 here against 35 in the first round.

## What changed since the first round

| Change | Where | Before → after |
|---|---|---|
| Bare fields (`{"owner":…}` without `queries`) are read silently. The warning asked for `{"queries":[…]}`; after it, agents still sent bare fields in 166 of 176 calls | native `runtime-base/src/contracts/normalize.rs` | Replies carrying it: 117 of 146 → 0 of 140 |
| Step 6 of the instructions: stop when *each part of the question* has its evidence, not when more evidence would not change the answer | core `toolContract/instructions.ts` | No measured effect: missing facts 35 → 42 |
| v20 lists its default GitHub tools only. The first round also gave it the local tools and the benchmark's clones, which the `gh` agent could not read | round manifest | Fixed prompt read on the first call: 19.7k → 10.8k tokens; cached re-reads per question, median: 65.2k → 37.6k |

Without the three cold-start questions (GitHub Q1–Q3, where v20's new 6-tool prompt was written to the cache for the
first time) the cost ratio is 1.33× ($1.62 against $1.19 on 31 questions). The first round had no cold start.

## Where v20 still spends more

v20's agent reads more text than the `gh` agent: 311k reply characters against 196k. 55% of v20's characters are file
reads (`ghGetFileContent`, 71 calls). The `gh` agent maps a file with `grep -n` on a few names and then prints exact
line spans with `sed -n`. v20's agent more often reads whole ranges or a full outline. Example: on Q28, a `view:symbols`
outline of a 2,000-line file came to 19.4k characters, where the `gh` agent grepped five names (2.9k).

## Speed

| | v20 | `gh` |
|---|---:|---:|
| File read, median (90th percentile) | **0.01 s (1.09 s)** (`ghGetFileContent`) | 0.68 s (1.51 s) (`gh api …/contents`) |
| Code search, median (90th percentile) | 1.12 s (13.6 s) (`ghSearchCode`, 41 calls) | 1.44 s (`gh search code`, 1 call) |
| Commit and history reads, median | **0.67 s** (`ghGetHistoryItem`) | 1.30 s (`gh api …/commits`) |

v20's code-search 90th percentile is waits for GitHub's limit of 10 code searches a minute, shared by six parallel
sessions on one token: 113 s in all.

## Setup

| | |
|---|---|
| Root | `~/octocode-bench-20261202/`, outside the repository, with no `AGENTS.md` or `CLAUDE.md` above it; sessions start in `neutral-v20-gh-2/`, new for this round |
| v20 | `npm pack` of the local release build, `octocode-mcp 20.0.0+3de4132e`, native SHA-256 `cc7d8b4e…e4d4` (tree at `17cc0ec48` with uncommitted changes, the changes above included); `DISABLE_TOOLS=artifactSearch` and nothing else: the 6 GitHub tools |
| `gh` | as in the [first round](../20.0.0-2026-12-02-v20-gh/README.md#setup) |
| Both | `GITHUB_TOKEN` from `gh auth token`; v20's server with a HOME of its own per session |
| Session | a fresh `claude -p` per question and arm, with its own `TMPDIR`, no project settings, no skills or slash commands, only its arm's tools; all 68 start events show 6 tools (v20) or Bash alone (`gh`), 0 skills and the new start folder; no transcript names a path in this repository |
| Questions | GitHub Q1–Q30 and workflows W2–W5 |
| Runner, judge | `claude-sonnet-5-5`; `claude-opus-5-5`, blind, checking against read-only `gh` with the answer keys; every gap of 2 or more points graded again in reverse order (9 questions) |
| Load | 6 sessions at a time on one GitHub token, one pass |
| Cost of the round | runs $3.13, judging $7.39 |

## What limits this round

| Limit | Effect |
|---|---|
| One pass | [METHOD.md](../../../METHOD.md#accept-a-cost-claim) accepts a cost claim only after three passes, so its verdict is Inconclusive even with the interval at 1.25–1.58. The quality gap (0.18) is smaller than the `gh` arm's own move between the two runs (0.36) |
| Two changes and one setting at once | The cached re-read drop follows from the smaller tool list. The warning's removal is measured directly. Step 6's effect cannot be separated from run-to-run variation |
| Cold start | v20's 6-tool prompt was new to the cache, so its first three sessions wrote it in full |
| Questions Octocode is developed against | The tool instructions were not searched for the questions' terms before the round |

## Run it again

```bash
DEV=skills-dev/octocode-dev/scripts/dev.mjs
ROUND=packages/octocode-benchmark/harness/rounds/20.0.0-2026-12-02-v20-gh-2.json
node "$DEV" bench run "$ROUND" && node "$DEV" bench judge "$ROUND" first && node "$DEV" bench judge "$ROUND" swap && node "$DEV" bench analyze "$ROUND"
```

Use a new `round`, `campaign` and `neutralCwd` for each run.

Raw records (answers, transcripts, `gh-log.jsonl`, verdicts, `analysis/numbers.json`, `analysis/tables.md`):
`~/octocode-bench-20261202/campaign-v20-gh-2/`.

## Per question

| Question | Title | v20 score | `gh` score | v20 vs `gh` | v20 calls (failed) | `gh` calls (failed) | v20 time | `gh` time | v20 input | `gh` input | v20 cost | `gh` cost |
|---|---|---:|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|
| gh-Q1 | Next.js route-regex result | 9 | 9 | tied | 2 (0) | 2 (0) | 9 s | 11 s | 40.2k | 17.6k | $0.069 | $0.026 |
| gh-Q2 | Repository discovery and bounded absence | 8 | 9 | tied | 6 (0) | 5 (1) | 16 s | 18 s | 58.7k | 30.0k | $0.083 | $0.036 |
| gh-Q3 | Flask route history | 9 | 8 | tied | 3 (0) | 3 (0) | 13 s | 12 s | 43.3k | 20.9k | $0.078 | $0.034 |
| gh-Q4 | Axios redirect implementation across repositories | 7 | 8.5 | unresolved | 8 (0) | 4 (0) | 22 s | 15 s | 106.2k | 13.0k | $0.072 | $0.033 |
| gh-Q5 | Vue hydration diff review | 9 | 9 | tied | 2 (0) | 5 (1) | 23 s | 24 s | 47.9k | 39.6k | $0.071 | $0.065 |
| gh-Q6 | Express router cross-repository trace | 8 | 9 | tied | 9 (1) | 5 (1) | 61 s | 23 s | 101.9k | 30.7k | $0.053 | $0.032 |
| gh-Q7 | Zustand's Next.js integration contract | 8 | 7 | tied | 2 (0) | 5 (1) | 12 s | 15 s | 28.4k | 20.6k | $0.035 | $0.033 |
| gh-Q8 | VS Code keybinding dispatch | 8 | 8 | tied | 4 (0) | 2 (0) | 37 s | 10 s | 40.3k | 11.3k | $0.034 | $0.017 |
| gh-Q9 | Fastify lifecycle contract | 9 | 8 | tied | 2 (0) | 3 (0) | 9 s | 8 s | 27.0k | 12.4k | $0.027 | $0.020 |
| gh-Q10 | Axios repository and Node entry chain | 9 | 5 | won | 6 (0) | 4 (1) | 15 s | 16 s | 58.2k | 27.2k | $0.042 | $0.030 |
| gh-Q11 | Esbuild JavaScript-to-Go service boundary | 7 | 10 | lost | 10 (0) | 3 (1) | 38 s | 17 s | 91.9k | 27.7k | $0.070 | $0.034 |
| gh-Q12 | Stream and EventEmitter wiring | 7 | 9 | lost | 1 (0) | 3 (0) | 10 s | 15 s | 26.3k | 18.6k | $0.026 | $0.027 |
| gh-Q13 | Redis security issue and fix PR | 10 | 9 | tied | 2 (0) | 5 (0) | 15 s | 27 s | 46.0k | 43.3k | $0.052 | $0.045 |
| gh-Q14 | Vitest’s dependency on Vite | 8 | 9 | tied | 1 (0) | 2 (0) | 8 s | 10 s | 25.9k | 16.8k | $0.020 | $0.017 |
| gh-Q15 | Hono JSX array component PR | 8 | 9 | tied | 2 (0) | 4 (0) | 16 s | 19 s | 48.8k | 43.6k | $0.048 | $0.045 |
| gh-Q16 | ESLint parser dependency chain | 9 | 9 | tied | 3 (0) | 4 (0) | 12 s | 16 s | 39.8k | 23.3k | $0.026 | $0.024 |
| gh-Q17 | Next.js fetch request memoization | 10 | 10 | tied | 5 (0) | 4 (0) | 18 s | 20 s | 43.3k | 42.2k | $0.051 | $0.051 |
| gh-Q18 | Vite dependency-section membership | 10 | 7.5 | won | 3 (0) | 2 (0) | 16 s | 13 s | 41.4k | 11.3k | $0.038 | $0.021 |
| gh-Q19 | Node child-process async and sync paths | 8 | 9 | tied | 8 (1) | 6 (1) | 27 s | 28 s | 90.3k | 33.2k | $0.089 | $0.055 |
| gh-Q20 | Actions toolkit exec output path | 10 | 9 | tied | 5 (0) | 2 (0) | 21 s | 14 s | 58.6k | 19.9k | $0.058 | $0.030 |
| gh-Q21 | LangChain createAgent flow and graph | 9 | 9 | tied | 11 (0) | 7 (1) | 39 s | 36 s | 156.4k | 75.4k | $0.127 | $0.088 |
| gh-Q22 | Axios release-range compare | 9 | 7.5 | unresolved | 2 (0) | 3 (0) | 15 s | 16 s | 52.9k | 25.4k | $0.055 | $0.042 |
| gh-Q23 | Linux write() syscall to VFS dispatch flow | 9 | 8 | tied | 4 (0) | 4 (0) | 16 s | 22 s | 44.4k | 33.6k | $0.049 | $0.044 |
| gh-Q24 | Axios buildFullPath blast radius | 8 | 8 | tied | 2 (0) | 12 (1) | 16 s | 27 s | 39.8k | 33.3k | $0.031 | $0.051 |
| gh-Q25 | Axios PR selected-patch and review thread | 9 | 8 | tied | 2 (0) | 3 (0) | 16 s | 17 s | 48.4k | 22.1k | $0.053 | $0.040 |
| gh-Q26 | Zustand documentation surface | 10 | 9 | tied | 5 (0) | 4 (1) | 17 s | 14 s | 54.1k | 29.3k | $0.039 | $0.024 |
| gh-Q27 | React Query public API surface | 7.5 | 9 | unresolved | 2 (0) | 3 (0) | 14 s | 18 s | 42.1k | 27.3k | $0.037 | $0.041 |
| gh-Q28 | Hermes agent memory management | 8 | 6 | won | 8 (0) | 5 (1) | 34 s | 19 s | 89.9k | 30.1k | $0.124 | $0.047 |
| gh-Q29 | MCP HTTP transport authorization flow | 9 | 9 | tied | 5 (0) | 5 (1) | 24 s | 23 s | 81.7k | 41.9k | $0.079 | $0.057 |
| gh-Q30 | Chromium inter-process communication | 8 | 9 | tied | 2 (0) | 4 (0) | 15 s | 20 s | 42.3k | 27.3k | $0.044 | $0.041 |
| wf-W2 | Click 8.1.7 to 8.1.8 | 9 | 9 | tied | 2 (0) | 4 (0) | 16 s | 19 s | 45.4k | 34.6k | $0.056 | $0.052 |
| wf-W3 | Vite's server.warmup option | 9 | 9 | tied | 8 (0) | 3 (0) | 20 s | 18 s | 78.6k | 24.4k | $0.058 | $0.025 |
| wf-W4 | Pallets repositories and their Python floor | 10 | 10 | tied | 2 (0) | 7 (2) | 11 s | 17 s | 40.2k | 29.2k | $0.026 | $0.028 |
| wf-W5 | Go http.Server.Shutdown | 10 | 8 | won | 1 (0) | 2 (0) | 12 s | 14 s | 27.9k | 19.3k | $0.033 | $0.031 |
