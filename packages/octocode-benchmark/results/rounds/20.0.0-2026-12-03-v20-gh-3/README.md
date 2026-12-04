# v20 through MCP, v20 through its CLI, and the GitHub CLI: 34 GitHub questions

The upgrade guide with these results is [Octocode 20](../../../../../docs/V20.md#against-the-github-cli). This is the
third v20 vs `gh` round. It follows the [second run](../20.0.0-2026-12-02-v20-gh-2/README.md) with a new v20 build and
adds a third arm: the same v20 build used through its own CLI in Bash, the way the `gh` agent uses `gh`.

## Result

v20 through MCP gave the best answers and still cost more than the `gh` agent. On 34 questions it scored 8.94 against
8.54 (3 wins, 2 losses, 26 ties, 3 unresolved), missed fewer key facts (35 against 49 on the 30 GitHub questions) and
had no failed calls. It cost $1.77 against $1.29: per question 1.36× (95% interval 1.23–1.51), against 1.40× in the
second run. The CLI arm cost the most and scored between the two.

| All 34 questions | v20, MCP (20.0.0 build `beb91289`) | v20, CLI (same build) | `gh` 2.96.0, read-only |
|---|---:|---:|---:|
| Tools listed | 6 (GitHub) | 1 (Bash: `octocode-mcp`, its 6 GitHub tools, 11 text filters) | 1 (Bash: `gh`, 11 text filters) |
| Answer quality, mean (0–10) | **8.94** | 8.65 | 8.54 |
| Answers scored 10 / 8 or more | **10 / 32** | 6 / 31 | 8 / 26 |
| Against `gh`: won / tied / lost / unresolved | **3** / 26 / 2 / 3 | 3 / 26 / 5 / 0 | |
| Facts on the 30 GitHub questions: right / missing / wrong / unsupported | **240 / 35** / 2 / 5 | 234 / 44 / **0 / 4** | 227 / 49 / 3 / 3 |
| Failed tool calls | **0 of 137 (0%)** | 33 of 237 (14%) | 16 of 140 (11%) |
| Model calls | **124** | 260 | 143 |
| Time per question, median | **16.4 s** | 23.4 s | 17.7 s |
| Input tokens per question, median | 48.6k | 68.4k | **25.6k** |
| ↳ new input, median | 6.4k | 7.7k | **4.0k** |
| ↳ cached re-reads, median | 39.6k | 62.3k | **21.7k** |
| Output tokens per question, median | **1.7k** | 2.0k | 1.8k |
| Reply characters, all questions | 339k | 550k | **202k** |
| Model cost, 34 questions | $1.77 | $2.16 | **$1.29** |

Per question, the CLI arm cost 1.69× the `gh` arm (1.53–1.86) and 1.24× the MCP arm (1.12–1.37).

## Why the CLI arm costs more

- **It learns the tool in the conversation.** All 34 sessions read `octocode-mcp --help`; 65 help and schema calls
  returned 248k characters, more text than the MCP arm's whole tool list costs over the same questions.
- **It guesses fields.** 33 calls failed on input the MCP schema would have shaped: `startLine` beside `path` (6),
  `matchStringContextLines` (5, a v19 field name), `start`/`end` in `ranges` (4), `match` (3), `contextLines` as a
  number instead of `{before, after}` (6). Each rejection named the right field, and the next call used it.
- **Twice the model calls** (260 against 124), each re-reading the conversation so far.

The CLI is the better fit where its output goes through a pipe in a script; for an agent, the MCP schema in the prompt
is cheaper than discovering it.

## What changed since the second run

| Change | Where | Before → after |
|---|---|---|
| `matchString` takes every name in one call (instruction step 4); `ghSearchCode` `path` names `ghGetFileContent` `matchString` for several names in one file | core `toolContract/instructions.ts`, `tools/ghSearchCode.ts` | Names per `matchString` read: 1.8 → 2.5; one-name reads: 75% → 54%; one-file greps through `ghSearchCode`: 24 → 20. Cost ratio 1.40× → 1.36×, within one pass's spread |
| Step 6 back to "stop when more evidence would not change it" | core `toolContract/instructions.ts` | The second run's wording had no measured effect |
| One untimed warm-up session per arm before the round | harness `run.mjs` (`warmup`) | Questions whose first call wrote the whole prompt: 3 → 0 |
| A CLI arm: a shell arm can run a pinned binary under its command name, limited to listed subcommands | harness `run.mjs`, `lib.mjs`, `analyze.mjs` | New |

## Where v20 still spends more

Per question, v20 read 1.62× the `gh` arm's new input and 2.00× its cached re-reads, at equal output (1.01×). Its
fixed prompt is larger (10.8k tokens read on the first call against 4.3k), and its agent reads more: 339k reply
characters against 202k. File reads are 52.5% of v20's reply characters and history items 31.4%.

## Setup

| | |
|---|---|
| Build | packed release build `20.0.0+3de4132e`, native SHA-256 `beb91289…c998`, installed outside the repository |
| `gh` | 2.96.0 through the harness's read-only wrapper |
| Runner / judge | `claude-sonnet-5-5` / `claude-opus-5-5`, blind, three answers per prompt, answer keys, reverse-order regrade when scores differ by 2 or more |
| Sessions | 102 runs plus 3 warm-ups, 6 at a time, each with its own home and `TMPDIR`, started in an empty folder outside the repository |
| Manifest | [`harness/rounds/20.0.0-2026-12-03-v20-gh-3.json`](../../../harness/rounds/20.0.0-2026-12-03-v20-gh-3.json) |

## Limits

- One pass. Between the first two runs the `gh` arm's own mean moved by 0.36, more than most gaps here.
- The judge read three answers per question; the earlier rounds gave it two.
- A CLI call counts as failed when it exits nonzero; a batch whose rows partly failed with exit 0 counts as succeeded.

## Run it again

```bash
dev() { node skills-dev/octocode-dev/scripts/dev.mjs "$@"; }
M=packages/octocode-benchmark/harness/rounds/20.0.0-2026-12-03-v20-gh-3.json
dev bench run $M && dev bench judge $M first && dev bench judge $M swap && dev bench analyze $M
```

## Per question

Quality is the mean of both gradings where a question was graded again in reverse order; a win counts only when both agree.

| Question | Quality v20 / CLI / `gh` | v20 vs `gh` | Cost v20 / CLI / `gh` | Tool calls (failed) v20 / CLI / `gh` |
|---|---:|---|---:|---:|
| gh-Q1 Next.js route-regex result | 10 / 9 / 8.5 | unresolved | $0.027 / $0.049 / $0.021 | 2 (0) / 6 (3) / 3 (0) |
| gh-Q2 Repository discovery and bounded absence | 8 / 7 / 9 | tied | $0.037 / $0.050 / $0.036 | 5 (0) / 9 (1) / 5 (1) |
| gh-Q3 Flask route history | 9 / 8 / 8 | tied | $0.036 / $0.066 / $0.025 | 3 (0) / 8 (0) / 3 (0) |
| gh-Q4 Axios redirect implementation across repositories | 6.5 / 8.5 / 6.5 | tied | $0.068 / $0.076 / $0.045 | 6 (0) / 8 (2) / 5 (1) |
| gh-Q5 Vue hydration diff review | 9 / 9 / 9 | tied | $0.070 / $0.091 / $0.068 | 2 (0) / 7 (0) / 4 (1) |
| gh-Q6 Express router cross-repository trace | 9 / 8 / 9 | tied | $0.054 / $0.045 / $0.033 | 8 (0) / 8 (2) / 5 (1) |
| gh-Q7 Zustand's Next.js integration contract | 8 / 9 / 9 | tied | $0.027 / $0.033 / $0.029 | 2 (0) / 3 (0) / 3 (0) |
| gh-Q8 VS Code keybinding dispatch | 9.5 / 8.5 / 7.5 | won | $0.034 / $0.048 / $0.017 | 2 (0) / 6 (0) / 2 (0) |
| gh-Q9 Fastify lifecycle contract | 8 / 8 / 7 | tied | $0.033 / $0.049 / $0.020 | 4 (0) / 6 (2) / 3 (0) |
| gh-Q10 Axios repository and Node entry chain | 10 / 9 / 7 | won | $0.043 / $0.067 / $0.041 | 6 (0) / 7 (2) / 8 (1) |
| gh-Q11 Esbuild JavaScript-to-Go service boundary | 7.5 / 8 / 10 | lost | $0.066 / $0.063 / $0.043 | 9 (0) / 7 (0) / 6 (0) |
| gh-Q12 Stream and EventEmitter wiring | 10 / 7.5 / 10 | tied | $0.036 / $0.037 / $0.028 | 2 (0) / 4 (0) / 3 (0) |
| gh-Q13 Redis security issue and fix PR | 10 / 9 / 9 | tied | $0.048 / $0.081 / $0.056 | 2 (0) / 9 (0) / 6 (0) |
| gh-Q14 Vitest’s dependency on Vite | 9 / 9 / 9 | tied | $0.024 / $0.042 / $0.021 | 1 (0) / 6 (3) / 3 (0) |
| gh-Q15 Hono JSX array component PR | 8 / 8 / 9 | tied | $0.047 / $0.039 / $0.048 | 2 (0) / 5 (0) / 6 (0) |
| gh-Q16 ESLint parser dependency chain | 8 / 8 / 7 | tied | $0.023 / $0.029 / $0.021 | 3 (0) / 4 (1) / 3 (0) |
| gh-Q17 Next.js fetch request memoization | 10 / 10 / 10 | tied | $0.057 / $0.060 / $0.047 | 5 (0) / 5 (0) / 5 (1) |
| gh-Q18 Vite dependency-section membership | 10 / 10 / 10 | tied | $0.030 / $0.046 / $0.025 | 2 (0) / 4 (0) / 3 (0) |
| gh-Q19 Node child-process async and sync paths | 9 / 9 / 8 | tied | $0.086 / $0.060 / $0.037 | 10 (0) / 6 (0) / 4 (0) |
| gh-Q20 Actions toolkit exec output path | 9 / 9 / 9 | tied | $0.064 / $0.080 / $0.040 | 6 (0) / 8 (3) / 3 (0) |
| gh-Q21 LangChain createAgent flow and graph | 9 / 9 / 9 | tied | $0.130 / $0.127 / $0.087 | 9 (0) / 10 (2) / 5 (0) |
| gh-Q22 Axios release-range compare | 9 / 8.5 / 7.5 | unresolved | $0.061 / $0.077 / $0.030 | 3 (0) / 7 (0) / 2 (0) |
| gh-Q23 Linux write() syscall to VFS dispatch flow | 8 / 8 / 10 | lost | $0.048 / $0.063 / $0.040 | 3 (0) / 7 (0) / 2 (1) |
| gh-Q24 Axios buildFullPath blast radius | 8 / 8 / 8 | tied | $0.040 / $0.047 / $0.042 | 3 (0) / 5 (1) / 7 (1) |
| gh-Q25 Axios PR selected-patch and review thread | 8 / 8 / 8 | tied | $0.052 / $0.104 / $0.039 | 2 (0) / 7 (0) / 5 (0) |
| gh-Q26 Zustand documentation surface | 9 / 9 / 9 | tied | $0.028 / $0.041 / $0.025 | 3 (0) / 8 (5) / 4 (1) |
| gh-Q27 React Query public API surface | 9.5 / 9 / 8 | unresolved | $0.047 / $0.045 / $0.034 | 2 (0) / 3 (0) / 3 (0) |
| gh-Q28 Hermes agent memory management | 8.5 / 8.5 / 4.5 | won | $0.095 / $0.082 / $0.060 | 4 (0) / 8 (0) / 7 (2) |
| gh-Q29 MCP HTTP transport authorization flow | 10 / 10 / 9 | tied | $0.067 / $0.122 / $0.070 | 4 (0) / 15 (0) / 8 (2) |
| gh-Q30 Chromium inter-process communication | 8 / 8 / 7 | tied | $0.069 / $0.071 / $0.031 | 4 (0) / 6 (1) / 2 (0) |
| wf-W2 Click 8.1.7 to 8.1.8 | 9.5 / 6.5 / 10 | tied | $0.056 / $0.116 / $0.051 | 2 (0) / 17 (3) / 3 (0) |
| wf-W3 Vite's server.warmup option | 10 / 10 / 10 | tied | $0.093 / $0.062 / $0.024 | 8 (0) / 8 (1) / 3 (1) |
| wf-W4 Pallets repositories and their Python floor | 10 / 10 / 10 | tied | $0.035 / $0.047 / $0.026 | 4 (0) / 6 (1) / 4 (2) |
| wf-W5 Go http.Server.Shutdown | 10 / 10 / 9 | tied | $0.042 / $0.048 / $0.032 | 4 (0) / 4 (0) / 2 (0) |
