# v20 vs the GitHub CLI, isolated: 34 GitHub questions

The upgrade guide with these results is [Octocode 20](../../../../../docs/V20.md#against-the-github-cli). Two agents
answered the same GitHub questions: one with v20's MCP tools, one with only read-only `gh` commands in Bash. v19 did
not run. It replaces every earlier v20 vs `gh` number.

**Second run:** [20.0.0-2026-12-02-v20-gh-2](../20.0.0-2026-12-02-v20-gh-2/README.md) repeats this round on a newer v20 build,
and the upgrade guide reports that run. This record stays as the first run.

## Result

Answer quality was level and `gh` was cheaper. On 34 questions v20 scored 8.63 against 8.87 (2 wins, 4 losses, 26
ties, 2 unresolved), with 239 facts right against 240. It cost $1.93 against $1.31 (per question 1.45×, 95% interval
1.31–1.60; `gh` cheaper on 29 of 34). v20 was a little faster, 15.9 s against 17.4 s per question (median), and
failed 2 of its calls against 17.

| 30 GitHub questions and 4 GitHub workflows | v20 (20.0.0 release build) | `gh` 2.96.0, read-only |
|---|---:|---:|
| Tools listed | 12 | 1 (Bash, `gh` and 11 text filters) |
| Answer quality, mean (0–10) | 8.63 | **8.87** |
| Answers scored 10 / 8 or more | 7 / 29 | **8 / 31** |
| Against the other: won / tied / lost / unresolved | 2 / 26 / 4 / 2 | **4** / 26 / 2 / 2 |
| Facts on the 30 GitHub questions: right / missing / wrong / unsupported | 239 / **35** / 2 / 6 | **240** / 37 / **1 / 4** |
| Failed tool calls | **2 of 146 (1%)** | 17 of 145 (12%) |
| Model calls | **120** | 141 |
| Time per question, median | **15.9 s** | 17.4 s |
| Tool time per question, median | **1.9 s** | 3.2 s |
| Input tokens per question, median | 74.2k | **28.4k** |
| ↳ new input, median | 6.9k | **4.0k** |
| ↳ cached re-reads, median | 65.2k | **23.7k** |
| Output tokens per question, median | 1.7k | 1.8k |
| Reply characters, all questions | 333k | **196k** |
| Model cost, 34 questions | $1.93 | **$1.31** |

| | v20 | `gh` |
|---|---:|---:|
| **30 GitHub questions** | | |
| Answer quality, mean | 8.48 | **8.75** |
| Won / tied / lost / unresolved | 2 / 22 / 4 / 2 | **4** / 22 / 2 / 2 |
| Time per question, median | **16.2 s** | 17.4 s |
| Cost, 30 questions | $1.72 | **$1.17** (v20 1.44×, 1.29–1.60) |
| **4 GitHub workflows (W2–W5)** | | |
| Answer quality, mean | 9.75 | 9.75 |
| Won / tied / lost | 0 / 4 / 0 | 0 / 4 / 0 |
| Time per question, median | **14.5 s** | 18.2 s |
| Cost | $0.21 | **$0.14** (v20 1.50×, 1.06–2.15) |

- **Where the cost goes.** Output is the same; the difference is input. v20's fixed prompt (tool descriptions and
  instructions) is 19.7k tokens against `gh`'s 4.3k, and the agent re-reads it on every model call: cached re-reads
  are 3.4× `gh`'s. Its replies are also longer, 1.7× `gh`'s characters, because a `gh` agent cuts each reply to the
  fields it asks for with `--jq`; new input is 1.6× `gh`'s. v20 needs fewer model calls (0.87×), which does not make
  up the difference.
- **Wins and losses.** v20 won Axios's repository and Node entry chain (8.5 against 6.5) and Hermes agent memory (8
  against 6). It lost repository discovery and bounded absence (6 against 8), VS Code keybinding dispatch (7 against
  9), the Redis security issue and its fix PR (7.5 against 10) and the Hono JSX array component PR (7.5 against 9.5):
  in each, the `gh` answer stated one or two more facts of the key, such as that #5178 was closed without merging and
  its base branch. Node `child_process` and the Linux `write()` path are unresolved: the two gradings disagree.
- **Failed calls.** v20's 2: one GitHub path that does not exist, one unknown field. `gh`'s 17: 13 commands the host
  refused before running (a `for` loop or shell variable it cannot check, `cd`, `awk`), 3 HTTP errors (two 404s, one
  403) and 1 call the read-only wrapper refused.

## Speed and caching

| | v20 | `gh` |
|---|---:|---:|
| File read, median (90th percentile) | **0.01 s (1.05 s)** (`ghGetFileContent`) | 0.61 s (1.23 s) (`gh api …/contents`) |
| Code search, median (90th percentile) | 1.06 s (15.6 s) (`ghSearchCode`, 37 calls) | 1.5 s and 2.1 s (`gh search code`, `gh api search/code`, 2 calls) |
| Commit and history reads, median | **0.55 s** (`ghGetHistoryItem`) | 1.24 s (`gh api …/commits`) |
| Repeat reads of a file inside a session | 31, 29 answered in under 50 ms | 41 of 136 fetches, each sent to GitHub again |
| First reads answered in under 50 ms (fetched by an earlier call) | 22 of 48 | 0 |
| Fixed prompt read from cache on the first call | 19.7k tokens | **4.3k tokens** |
| Share of input tokens read from cache | **91.3%** | 84.3% |

- v20 waited 65 s in all for GitHub's limit of 10 code searches a minute, which six parallel sessions shared; the
  `gh` agent searched code in 2 calls and read files by path instead.
- Every session after the first of each arm found the host's system prompt and its arm's tools in the provider's
  cache and wrote only its own question (v20 about 2.0k tokens, `gh` about 1.1k).

## A first run that was discarded

The first run of this round started sessions in the same empty folder as the v19 vs v20 round 40 minutes before it,
so every v20 prompt was identical to one already in the provider's cache, question included: v20's first calls wrote
0 tokens to the cache while `gh`'s wrote about 1.1k. That run showed v20 at 1.13× `gh`'s cost. This round ran again
in a new folder, so both arms wrote their questions; its records are kept as
`~/octocode-bench-20261202/campaign-v20-gh-warm-question-cache/` and are not used. The harness README now asks for a
start folder per round.

## Setup

| | |
|---|---|
| Root | `~/octocode-bench-20261202/`, outside the repository, with no `AGENTS.md` or `CLAUDE.md` above it; sessions start in `neutral-v20-gh/`, new for this round |
| v20 | `npm pack` of the local release build, `octocode-mcp 20.0.0+3de4132e`, native SHA-256 `fc270795…01ff` (tree at `17cc0ec48` with uncommitted changes); `OCTOCODE_ENABLE_LOCAL`, `OCTOCODE_ENABLE_CLONE`, `DISABLE_TOOLS=artifactSearch`, no security opt-in, no `clasify` key: 12 tools, the same as in the [v19 vs v20 round](../20.0.0-2026-12-02-v19-v20-shared-tools/README.md) |
| `gh` | `gh` 2.96.0 through the harness's read-only wrapper, copied into the session's scratch: `search`, `repo view`, `pr view`, `pr diff`, `pr list`, `pr checks`, `issue view`, `issue list`, `release view`, `release list`, `run list`, `run view`, `workflow list`, `label list` and GET or GraphQL-query `api` calls; no clone. The host allows `gh` and pipes into `jq`, `base64`, `head`, `tail`, `sed`, `grep`, `wc`, `sort`, `uniq`, `cut` and `tr` |
| Both | `GITHUB_TOKEN` from `gh auth token`; v20's server with a HOME of its own per session |
| Session | a fresh `claude -p` per question and arm, with its own `TMPDIR`, no project settings, no skills or slash commands, only its arm's tools; all 68 start events show 12 tools (v20) or Bash alone (`gh`), 0 skills and the new start folder; no transcript names this repository |
| Questions | GitHub Q1–Q30 and workflows W2–W5. W1 and W6 ask for package advisories, which only `securityCheck` answers |
| Runner, judge | `claude-sonnet-5-5`; `claude-opus-5-5`, blind, checking against read-only `gh` with the answer keys; every gap of 2 or more points graded again in reverse order (8 questions) |
| Load | 6 sessions at a time on one GitHub token, one pass |
| Cost of the round | runs $3.24, judging $7.49 |

## What limits this round

| Limit | Effect |
|---|---|
| One pass | [METHOD.md](../../../METHOD.md#accept-a-cost-claim) accepts a cost claim only after three passes, so its verdict is Inconclusive even with the interval at 1.31–1.60 |
| Shared GitHub token, 6 sessions at a time | v20's times include 65 s of code-search waits |
| v20 could read the benchmark's local clones | v20's workspace was the folder of the 15 pinned clones used by the on-disk questions, which the `gh` agent cannot read. v20 used it once: on Q17 a `localSearch` of `.` found 6 hits in the Next.js clone (a 19.9k-character reply); both answers scored 10. v20 cloned nothing; the read-only wrapper allows no `gh repo clone`. A next round should give v20 an empty workspace |
| Questions Octocode is developed against | The tool instructions were not searched for the questions' terms before the round |

## Run it again

```bash
DEV=skills-dev/octocode-dev/scripts/dev.mjs
ROUND=packages/octocode-benchmark/harness/rounds/20.0.0-2026-12-02-v20-gh.json
node "$DEV" bench run "$ROUND" && node "$DEV" bench judge "$ROUND" first && node "$DEV" bench judge "$ROUND" swap && node "$DEV" bench analyze "$ROUND"
```

Use a new `round`, `campaign` and `neutralCwd` for each run.

Raw records (answers, transcripts, `gh-log.jsonl`, verdicts, `analysis/numbers.json`, `analysis/tables.md`):
`~/octocode-bench-20261202/campaign-v20-gh/`.

## Per question

| Question | Title | v20 score | `gh` score | v20 vs `gh` | v20 calls (failed) | `gh` calls (failed) | v20 time | `gh` time | v20 input | `gh` input | v20 cost | `gh` cost |
|---|---|---:|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|
| gh-Q1 | Next.js route-regex result | 9 | 9 | tied | 2 (0) | 2 (0) | 9 s | 11 s | 67.8k | 17.4k | $0.038 | $0.026 |
| gh-Q2 | Repository discovery and bounded absence | 6 | 8 | lost | 6 (0) | 7 (1) | 14 s | 20 s | 68.4k | 31.1k | $0.045 | $0.039 |
| gh-Q3 | Flask route history | 8 | 8 | tied | 3 (0) | 3 (0) | 13 s | 13 s | 71.0k | 20.3k | $0.048 | $0.035 |
| gh-Q4 | Axios redirect implementation across repositories | 8 | 9 | tied | 9 (0) | 6 (0) | 28 s | 17 s | 137.5k | 30.0k | $0.089 | $0.040 |
| gh-Q5 | Vue hydration diff review | 8 | 9 | tied | 2 (0) | 3 (1) | 18 s | 26 s | 74.0k | 31.2k | $0.066 | $0.065 |
| gh-Q6 | Express router cross-repository trace | 10 | 9 | tied | 6 (1) | 6 (0) | 18 s | 21 s | 115.8k | 37.4k | $0.045 | $0.032 |
| gh-Q7 | Zustand's Next.js integration contract | 8 | 9 | tied | 2 (0) | 2 (0) | 10 s | 12 s | 45.4k | 12.1k | $0.030 | $0.022 |
| gh-Q8 | VS Code keybinding dispatch | 7 | 9 | lost | 4 (0) | 2 (1) | 36 s | 13 s | 67.5k | 19.1k | $0.034 | $0.026 |
| gh-Q9 | Fastify lifecycle contract | 9 | 8 | tied | 4 (0) | 2 (0) | 12 s | 8 s | 68.8k | 12.1k | $0.037 | $0.019 |
| gh-Q10 | Axios repository and Node entry chain | 8.5 | 6.5 | won | 6 (0) | 4 (1) | 30 s | 16 s | 95.5k | 27.1k | $0.050 | $0.031 |
| gh-Q11 | Esbuild JavaScript-to-Go service boundary | 9 | 9 | tied | 9 (0) | 3 (0) | 37 s | 14 s | 98.8k | 18.4k | $0.069 | $0.030 |
| gh-Q12 | Stream and EventEmitter wiring | 9 | 9 | tied | 5 (0) | 5 (0) | 15 s | 12 s | 69.5k | 18.7k | $0.044 | $0.027 |
| gh-Q13 | Redis security issue and fix PR | 7.5 | 10 | lost | 4 (0) | 8 (1) | 15 s | 28 s | 73.9k | 57.8k | $0.057 | $0.066 |
| gh-Q14 | Vitest’s dependency on Vite | 8 | 9 | tied | 1 (0) | 2 (0) | 8 s | 10 s | 44.5k | 16.9k | $0.023 | $0.017 |
| gh-Q15 | Hono JSX array component PR | 7.5 | 9.5 | lost | 2 (0) | 6 (0) | 13 s | 23 s | 77.0k | 59.1k | $0.053 | $0.060 |
| gh-Q16 | ESLint parser dependency chain | 8 | 8 | tied | 3 (0) | 4 (0) | 13 s | 10 s | 88.6k | 17.0k | $0.029 | $0.018 |
| gh-Q17 | Next.js fetch request memoization | 10 | 10 | tied | 6 (0) | 3 (0) | 30 s | 22 s | 106.6k | 28.9k | $0.095 | $0.044 |
| gh-Q18 | Vite dependency-section membership | 10 | 10 | tied | 2 (0) | 3 (0) | 15 s | 12 s | 67.9k | 18.0k | $0.037 | $0.024 |
| gh-Q19 | Node child-process async and sync paths | 7.5 | 9.5 | unresolved | 10 (0) | 7 (1) | 28 s | 27 s | 154.4k | 33.2k | $0.092 | $0.054 |
| gh-Q20 | Actions toolkit exec output path | 9 | 10 | tied | 5 (0) | 3 (0) | 36 s | 18 s | 96.1k | 28.0k | $0.063 | $0.037 |
| gh-Q21 | LangChain createAgent flow and graph | 9 | 9 | tied | 11 (0) | 4 (0) | 41 s | 25 s | 186.5k | 44.5k | $0.143 | $0.062 |
| gh-Q22 | Axios release-range compare | 9 | 9 | tied | 3 (0) | 2 (0) | 17 s | 14 s | 110.3k | 21.3k | $0.066 | $0.030 |
| gh-Q23 | Linux write() syscall to VFS dispatch flow | 8.5 | 10 | unresolved | 4 (0) | 2 (0) | 16 s | 17 s | 69.3k | 22.2k | $0.049 | $0.048 |
| gh-Q24 | Axios buildFullPath blast radius | 8 | 8 | tied | 2 (0) | 8 (2) | 16 s | 24 s | 68.1k | 32.0k | $0.036 | $0.045 |
| gh-Q25 | Axios PR selected-patch and review thread | 9 | 9 | tied | 2 (0) | 4 (0) | 16 s | 24 s | 75.4k | 40.2k | $0.054 | $0.048 |
| gh-Q26 | Zustand documentation surface | 10 | 9 | tied | 3 (0) | 7 (2) | 12 s | 27 s | 66.7k | 42.6k | $0.031 | $0.034 |
| gh-Q27 | React Query public API surface | 9 | 8 | tied | 2 (0) | 3 (0) | 16 s | 15 s | 71.9k | 20.9k | $0.053 | $0.035 |
| gh-Q28 | Hermes agent memory management | 8 | 6 | won | 2 (0) | 6 (2) | 22 s | 24 s | 76.9k | 37.8k | $0.076 | $0.050 |
| gh-Q29 | MCP HTTP transport authorization flow | 9 | 9 | tied | 7 (0) | 7 (2) | 30 s | 30 s | 132.2k | 63.2k | $0.099 | $0.077 |
| gh-Q30 | Chromium inter-process communication | 8 | 7 | tied | 4 (0) | 3 (0) | 17 s | 18 s | 74.5k | 26.1k | $0.063 | $0.035 |
| wf-W2 | Click 8.1.7 to 8.1.8 | 10 | 10 | tied | 2 (0) | 4 (0) | 16 s | 19 s | 74.7k | 31.0k | $0.064 | $0.046 |
| wf-W3 | Vite's server.warmup option | 9 | 9 | tied | 7 (1) | 4 (1) | 24 s | 26 s | 128.5k | 32.5k | $0.074 | $0.030 |
| wf-W4 | Pallets repositories and their Python floor | 10 | 10 | tied | 2 (0) | 8 (2) | 11 s | 17 s | 67.0k | 29.5k | $0.028 | $0.030 |
| wf-W5 | Go http.Server.Shutdown | 10 | 10 | tied | 4 (0) | 2 (0) | 13 s | 13 s | 71.7k | 19.4k | $0.046 | $0.030 |
