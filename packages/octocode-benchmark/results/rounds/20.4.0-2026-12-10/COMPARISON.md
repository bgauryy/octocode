# Octocode v20 vs v19 vs the `gh` CLI

> **Dated 2026-12-10.** Two days later the same model spent about 95% less on thinking, and `gh` was cheaper than v20 on 10 of
> these tasks run side by side: [2026-12-12 round](../20.4.0-2026-12-12/COMPARISON.md). Do not compare costs across the two.

v20 answered as well as v19 (the last published version) and the `gh` CLI, and cost less than both. The same questions
ran on the same Claude Code host and model, and a blind judge graded every answer in both orders.
- **Quality: a tie.** One judge graded all three side by side on 34 GitHub questions and workflows: v20 9.71, `gh` 9.69, v19 9.60. No arm won a single question, and v20 stated 0 wrong facts.
- **vs v19:** 0.61× the cost on GitHub and 0.29× on local code, with 0 failed local calls against 53.
- **vs the `gh` CLI:** 0.96× the cost, 0.53× the tool calls, 0.83× the model calls, and 0 failed calls against 11. A second run gave 0.95×, 0.52× and 0.84×.
- **Tokens:** `gh` counts fewer total tokens (2.95M against 3.49M), because the host re-reads its one-tool definition on every model call. Those re-reads bill at $0.10 per million, so `gh` still costs more. [Why](#6-why-gh-counts-fewer-tokens-and-still-costs-more)

[Scorecard](SCORECARD.md) · [Execution: speed, memory, processes](EXECUTION.md) · [localSearch vs rg](LOCALSEARCH-VS-RG.md) · [GitHub per-question ledger](../../baselines/github30.md) · [Local per-question ledger](../../baselines/local-core30.md) · [GitHub questions](../../../questions/github/README.md) · [Local questions](../../../questions/local-core/README.md) · [Workflows](../../../questions/workflows/README.md) · [Tool and security checks](../../../CHECKS.md) · [v20 release notes](../../../../../docs/V20.md)

## At a glance

| 30 GitHub questions | **v20** (`github` preset, 6 tools) | v19 (8 tools) | `gh` CLI |
|---|---:|---:|---:|
| Answer quality (0–10) | **9.67** | 9.55 | 9.68 |
| Answers scored 10 | 20 | 18 | **21** |
| Wrong facts | **0** | 1 | **0** |
| Cost | **$3.53** | $6.11 | $3.73 |
| Tool calls (failed) | **167 (0)** | 239 (4) | 327 (11) |
| Model calls | **142** | 188 | 173 |
| Median tool time per call | **3.67 s** | 5.73 s | 7.73 s |
| Session time, total | **973 s** | 1,421 s | 1,267 s |
| New input + output tokens | **636,335** | 1,072,568 | 668,177 |
| Total tokens, with cache re-reads | 3,491,591 | 9,282,179 | **2,951,070** |

Quality comes from the round that judged all three together (v20 with 12 tools). The `github` preset scored the same
9.67 in its own round against `gh`.

| 30 local code questions | **v20** (12 tools) | v19 (8 tools) |
|---|---:|---:|
| Answer quality (0–10) / scored 10 | **10.00 / 30** | 9.87 / 26 |
| Cost | **$1.69** | $5.99 |
| Tool calls (failed) | **89 (0)** | 271 (53) |
| Median tool time per call | **0.19 s** | 4.76 s |
| Session time, total | **481 s** | 1,199 s |

```text
Cost, 30 GitHub questions (lower is better)
  v20 github preset ████████████░░░░░░░░░░  $3.53
  v19               ██████████████████████  $6.11
  gh CLI            █████████████░░░░░░░░░  $3.73

Tool calls, 30 GitHub questions (failed)
  v20 github preset ███████████░░░░░░░░░░░  167  (0)
  v19               ████████████████░░░░░░  239  (4)
  gh CLI            ██████████████████████  327  (11)

Model calls, 30 GitHub questions
  v20 github preset █████████████████░░░░░  142
  v19               ██████████████████████  188
  gh CLI            ████████████████████░░  173

Median tool time per call, 30 GitHub questions
  v20 github preset ██████████░░░░░░░░░░░░  3.67 s
  v19               ████████████████░░░░░░  5.73 s
  gh CLI            ██████████████████████  7.73 s

Total tokens, 30 GitHub questions (gh's one-tool prefix re-reads less)
  v20 github preset ████████░░░░░░░░░░░░░░  3.49M
  v19               ██████████████████████  9.28M
  gh CLI            ███████░░░░░░░░░░░░░░░  2.95M

Cost, 30 local questions
  v20 12 tools      ██████░░░░░░░░░░░░░░░░  $1.69
  v19               ██████████████████████  $5.99

MCP server startup to tool list, as installed (execution benchmark)
  v20               ████░░░░░░░░░░░░░░░░░░   106 ms, 27 MB at rest
  v19               ██████████████████████   599 ms, 80 MB at rest
```

## 1. Answer quality

Each cell gives the mean score (0–10), the answers scored 10, and the wrong facts.

| Round | v20 | v19 | `gh` CLI | Head-to-head |
|---|---|---|---|---|
| All three, one judge: 30 GitHub + 4 workflows | **9.71** · 24 of 34 · 0 | 9.60 · 22 of 34 · 1 | 9.69 · 24 of 34 · 0 | 32 tied, 2 split; no wins |
| v20 vs v19: 30 GitHub, 30 local, 8 workflows | **9.85** · 59 of 68 · 0 | 9.79 · 54 of 68 · 0 | — | 68 / 68 tied |
| v20 (`github` preset) vs `gh`: 30 GitHub + 4 workflows | 9.71 · 24 of 34 · 0 | — | 9.76 · 26 of 34 · 0 | 34 / 34 tied |
| Second v20 vs `gh` run, same 34 | 9.71 · 24 of 34 · 0 | — | 9.74 · 25 of 34 · 0 | 34 / 34 tied |

- **A win** counts only when both judging orders agree by at least 2 points. None did.
- **"2 split":** on questions 10 and 18, the two orders disagreed, so neither counts as a win.
- **Judge drift:** each round's judge drifts by about ±0.05, so `gh` scores 9.68–9.77 across rounds. Compare arms within one row.
- **Facts on the 30 GitHub questions** (right / missing / wrong / unsupported):
  - v20: 264 / 17 / 0 / 1.
  - v19: 263 / 14 / 1 / 4.
  - `gh`: 266 / 14 / 0 / 2.
- **Answers with every fact right:** v20 20, v19 17, `gh` 19.

## 2. GitHub research (30 questions)

| Metric | v20 (`github` preset) | v19 (8 tools) | `gh` CLI | v20 (12 tools) |
|---|---:|---:|---:|---:|
| Quality (0–10) / scored 10 | 9.67 / 20 | 9.55 / 18 | 9.68 / 21 | 9.67 / 20 |
| Tool calls (failed) | **167 (0)** | 239 (2 path, 1 host, 1 unnamed) | 327 (9 refusals, 2 errors) | 195 (3 timeouts) |
| Model calls | **142** | 188 | 173 | 161 |
| Tool time: median / total | **3.67 s / 167 s** | 5.73 s / 281 s | 7.73 s / 256 s | 3.91 s / 391 s |
| Session time: median / total | **29.6 s / 973 s** | 40.1 s / 1,421 s | 34.3 s / 1,267 s | 35.3 s / 1,451 s |
| Reply characters | **902,204** | 1,673,452 | 987,778 | 945,002 |
| New input (of it, tool replies) | **519,455 (430,232)** | 905,207 (808,291) | 530,574 (446,428) | 545,416 (445,721) |
| Output | **116,880** | 167,361 | 137,603 | 129,020 |
| Cache re-reads | 2,855,256 | 8,209,611 | **2,282,893** | 4,866,929 |
| Fixed prefix re-read per model call | 11,969 | 30,516 | **4,364** | 21,253 |
| Cost / per answer with every fact right | **$3.53 / $0.177** | $6.11 / $0.359 | $3.73 / $0.196 | $3.96 / $0.198 |

Paired per-question ratios, with 95% intervals:
- **v20 `github` preset / `gh`:**
  - cost 0.96 (0.87–1.07; lower on 17 of 30);
  - model calls 0.83 (0.73–0.93);
  - tool calls 0.53 (0.45–0.64; lower on 26 of 30);
  - output tokens 0.87 (0.79–0.94);
  - cache re-reads 1.44 (1.17–1.77).
- **Second run, same `gh` answers:** cost 0.95 (0.87–1.04), model calls 0.84 (0.76–0.93), tool calls 0.52 (0.46–0.60).
- **v20 12 tools / v19:**
  - cost 0.61 (0.57–0.67; lower on 29 of 30);
  - new input + output 0.59 (0.54–0.64);
  - reply characters 0.46 (0.40–0.53);
  - model calls 0.83 (0.75–0.92).

Notes on failed calls:
- **v20's 3 timeouts:** all were GitHub-side, and one was a `ghCloneRepo`.
- **`gh`'s 9 refusals:** these are shell commands the harness refuses, such as `$(…)` and `cd`.

## 3. Local code on disk (30 questions)

| Metric | v19 (8 tools) | v20 (12 tools) | Change |
|---|---:|---:|---|
| Quality (0–10) / scored 10 | 9.87 / 26 | **10.00 / 30** | 30 / 30 tied |
| Facts on 13 keyed questions: right / missing / wrong | 42 / 1 / 0 | 42 / 1 / 0 | same |
| Tool calls (failed) | 271 (53: 51 `pathValidationFailed`) | **89 (0)** | 0.32× calls, no failure |
| Model calls | 226 | **98** | 0.44× |
| Tool time: median / total | 4.76 s / 145 s | **0.19 s / 45 s** | 25× faster median |
| Session time: median / total | 35.2 s / 1,199 s | **13.5 s / 481 s** | 2.5× faster |
| Reply characters | 1,582,221 | **302,711** | 0.19× |
| New input + output | 1,029,840 | **279,546** | 0.28× (0.21–0.35) |
| Total tokens | 11,397,684 | **2,640,805** | 0.23× |
| Cost | $5.99 | **$1.69** | 0.29× (0.23–0.36), lower on 30 / 30 |

v20 was lower on all 30 questions for cost, new input + output, model calls, tool calls and reply characters.

## 4. Multi-tool workflows (8)

| Workflow set | v20 (`github` preset) | v20 (12 tools) | v19 (8 tools) | `gh` CLI |
|---|---:|---:|---:|---:|
| GitHub W2–W5: quality / failed calls / wall / cost | **10.00 / 0 of 19 / 92 s / $0.33** | 10.00 / 0 of 22 / 126 s / $0.35 | 10.00 / 1 of 30 / 149 s / $0.73 | 9.75 / 2 of 34 / 123 s / $0.33 |
| Local W7–W10: quality / failed calls / wall / cost | — | **10.00 / 0 of 33 / 204 s / $0.62** | 10.00 / 10 of 92 / 455 s / $2.39 | — |

All 8 workflows scored 10 on v20, with 0 failed calls.

## 5. All 68 questions (v20 12 tools vs v19)

| Metric | v19 (8 tools) | v20 (12 tools) | Ratio v20 / v19 (95% interval) |
|---|---:|---:|---|
| Quality (0–10) / scored 10 | 9.79 / 54 | **9.85 / 59** | 68 / 68 tied |
| Facts on 43 keyed questions: right / missing / wrong / unsupported | 308 / 15 / 0 / 2 | 307 / 17 / 0 / 1 | — |
| Tool calls (failed) | 632 (68) | **339 (3)** | 0.49 (0.41–0.57) |
| Model calls | 511 | **301** | 0.59 (0.52–0.66) |
| Session time: median / total | 39.8 s / 3,224 s | **23.2 s / 2,262 s** | — |
| Reply characters | 4,040,816 | **1,460,447** | 0.27 (0.22–0.33) |
| New input + output | 2,613,665 | **1,119,232** | 0.39 (0.34–0.45) |
| Cache re-reads | 25,025,988 | **8,443,903** | 0.35 (0.30–0.41) |
| Cost | $15.23 | **$6.62** | 0.41 (0.36–0.47), lower on 67 / 68 |

## 6. Why `gh` counts fewer tokens and still costs more

A token count adds three kinds of tokens that bill very differently. Fitted on 68 sessions (worst error 5.3%):
- **New input:** written to the cache. Tool replies land here. $4.00 per million.
- **Output:** $10.00 per million.
- **Cache re-reads:** $0.10 per million.

The fixed prefix is the host's system prompt plus every tool definition. The host re-reads it on each model call:

| 30 GitHub questions | Prefix | × model calls | = prefix re-reads | Reply characters | New input + output | Cost |
|---|---:|---:|---:|---:|---:|---:|
| v20 `github` preset | 11,969 | 142 | 1.70M | 902k | 636k | $3.53 |
| `gh` CLI | 4,364 | 173 | 0.75M | 988k | 668k | $3.73 |

- **Where v20 wins:** fewer model calls, fewer reply characters and fewer billed tokens.
- **Where `gh` wins:** its prefix is the Bash tool alone, so it makes 0.95M fewer cheap re-reads.
- **Can trimming close the gap?** Beating `gh` on total tokens would need v20's prefix at or below 8,162 tokens, or 24 fewer model calls. Trimming the tool text alone stops at about 9,700. [What was tried](#8-token-reduction-candidate)

## 7. Clasify on the same GitHub questions

These rounds were asked for separately: the same 30 GitHub questions plus W2–W5, run on v20 with 12 tools plus
`clasify`, using a real classification key.
- **Offered:** `clasify` is listed.
- **Instructed:** the prompt also says "Use `clasify` whenever it can replace reading".

The offered arm is judged against the stored v20 (12 tools) and `gh` answers, the instructed arm against v20.

| 30 GitHub questions | v20 12 tools | v20 + `clasify`, offered | v20 + `clasify`, instructed | `gh` CLI |
|---|---:|---:|---:|---:|
| `clasify` calls | — | **0** of 181 | **1** of 217 | — |
| Quality (0–10) | 9.67 | 9.63 | 9.60 | 9.73 |
| Head-to-head | — | 30 / 30 tied with v20 and `gh` | 30 / 30 tied with v20 | — |
| Fixed prefix per model call | 21,253 | 25,210 | 25,212 | 4,364 |
| Model calls / tool calls (failed) | 161 / 195 (3) | 149 / 181 (0) | 170 / 217 (0) | 173 / 327 (11) |
| New input + output | 674,436 | 632,135 | 675,141 | 668,177 |
| Total tokens | 5,541,365 | 5,428,786 | 6,622,554 | 2,951,070 |
| Cost | $3.96 | $3.72 | $4.08 | $3.73 |

- **Agents barely used `clasify`:**
  - Offered: 0 calls.
  - Instructed: 1 call in 34 questions. On Q30 it ranked a 576-line Chromium design doc against two claims. The score was 10 with and without it, in 7 model calls either way.
- **Listing it costs on every model call:** it adds about 3,960 prefix tokens. The instructed arm re-read 1.22× (1.10–1.36) the cached tokens of v20 and cost 1.02× (0.95–1.10).
- **The offered arm's lower cost is not a `clasify` effect:**
  - Its ratio to v20 is 0.95 (0.90–1.01), an interval that includes 1.
  - It ran in a later window than the v20 arm, whose 3 GitHub-side timeouts fell in its own window.

## 8. Token-reduction candidate

Three changes to core and the native server, measured in a round on the `github` preset whose arms alternate question by question:
- **Listing gate:** a listing without `ghCloneRepo` no longer offers `ghSearchHistory` `diff`, which the server refuses there.
- **One-page reads:** a one-page `matchString` read stops repeating hit lines that its body already shows.
- **Instructions:** they say to ask for context in the first read, and not to look up a ref before reading.

The v20 build and the candidate ran fresh, with the text-reply arm alongside them; the `gh` answers are the stored ones from section 2.

| 30 GitHub questions | v20 (benchmark build) | Candidate | Candidate, `text` replies | `gh` CLI |
|---|---:|---:|---:|---:|
| Quality (0–10) | 9.67 | 9.67 | 9.37 | 9.73 |
| Head-to-head | — | 30 / 30 tied with v20 and `gh` | 29 tied, lost Q11 (no answer) | 30 / 30 tied with v20 |
| Wrong facts | 0 | 0 | 0 | 0 |
| Tool calls (failed) | 165 (0) | 176 (0) | 183 (1) | 327 (11) |
| Model calls | 144 | 150 | 158 | 173 |
| Fixed prefix per model call | 11,970 | **11,829** | 11,829 | 4,364 |
| Reply characters | 829,352 | 904,990 | 973,621 | 987,778 |
| New input + output tokens | 604,352 | 638,288 | 644,422 | 668,177 |
| Total tokens | 3,356,375 | 3,623,126 | 3,936,524 | 2,951,070 |
| Session time, total | 948 s | 945 s | 999 s | 1,267 s |
| Cost | $3.37 | $3.54 | $3.61 | $3.73 |

Paired per-question ratios to v20, with 95% intervals:
- **Candidate:** cost 1.03 (0.99–1.08), model calls 1.03 (0.95–1.12), new input + output 1.04 (0.99–1.09), reply characters 1.09 (1.01–1.17).
- **`text` replies:** cost 1.04 (0.96–1.12), model calls 1.09 (1.00–1.18), cache re-reads 1.15 (1.00–1.32).

What it shows:
- **The listing gate works, but its saving is too small to show in one pass.** It cuts the prefix by 141 tokens on every model call, about 21,000 tokens over this round (0.6%).
- **The instruction edits changed the behavior they targeted, and model calls did not fall:**
  - Ref lookups before the first read fell from 16 to 2.
  - `matchString` reads that asked for context rose from 39 to 53.
  - Most ref lookups shared a model call with a read (9 of 14), so dropping them rarely removed a model call.
  - The edits were reverted, as the plan required when model calls rise. The listing gate and one-page reads stay.
- **`text` replies stay off:**
  - They saved nothing and used more model calls.
  - One session (Q11) ended on "Writing up the answer now", and its retry did too, so it has no answer.
  - JSON stays the default.
- **v20 against `gh` again:** on fresh runs, v20 cost 0.95× (0.87–1.04) with 0.84× the model calls and 0.52× the tool calls. All 30 answers tied with the same `gh` answers. Section 2 measured 0.96×, 0.83× and 0.53×.

## 9. Server cost per tool call (v20 vs v19)

This measures the server's own CPU work for one call, on its first call and on a repeat. It covers every tool kind
both versions have. Each value is the lowest of 3 runs, alternating v19 and v20 on one machine.
- **Per-flow tables** for wall time, peak memory and reply size: [V20.md, cost per tool call](../../../../../docs/V20.md#cost-per-tool-call).
- **Re-checked on build `20.4.0+49f2e3c1`:** all 11 local and language-server flows point the same way as the table, and 18 of 22 cells are within 15%.

| Tool family (19 flows) | First call, v19 → v20 | Repeat call, v19 → v20 |
|---|---|---|
| MCP startup, engine alone ([execution benchmark](EXECUTION.md): 599 → 106 ms as installed) | **483 → 32 ms**, 86 → 10 MB | — |
| GitHub (`ghSearchCode`, `ghGetFileContent`, `ghStructure`, `ghSearchRepo`, `ghSearchHistory`, `ghGetHistoryItem`) | **29–60×** less | 6.8–29× less |
| Packages (`artifactSearch` resolve, search) | **17–38×** less | 9–19× less |
| Listing and reads (`structureSearch`, `localFetch`) | 2.3–47× less | **8–134×** less |
| Text search (`localSearch`) | 19× less; whole source tree **+7%** | 16–98× less |
| Structural search (`astSearch`) | 6.6× less | 56× less |
| Language server (`lspSearch` references, callers) | 5.5–5.9× less | 11–20× less |
| `lspSearch` documentSymbols | **+17%** | 2.4× less |

Where v20 does not win:
- **documentSymbols, first call:** v20 starts a language server where v19 parsed the file itself. The server's own work is 8× less.
- **Search over a whole source tree, first call:** +7% CPU, and a 143 MB peak against 97 MB.
- **First GitHub code and repository searches:** 0.5–1.0 s slower in wall time, with 29–32× less CPU. The time is network.

## 10. End-to-end checks

The same build passed every case on both the CLI and MCP, against live sources and pinned fixtures. All 27 skills pass
their checks with 0 errors and 0 warnings. Per-tool receipt: [SCORECARD.md](SCORECARD.md).

## How it was measured

- **Same host for every arm:**
  - Claude Code `2.1.341`, runner `claude-sonnet-5-5` and one pass. Every transcript's init line states the host.
  - Each question runs in a fresh, isolated session, one at a time, with cached tool schemas and only the arm's tools allowed.
  - Nothing else used GitHub during a measured run.
  - Runs that overlapped a laptop sleep were set aside and re-run.
- **Judging:**
  - A blind judge (`claude-opus-5-5`) graded each answer against the live commit or a pinned clone and the question's fact list, then again in reverse order.
  - A win counts only when both orders agree by at least 2 points.
  - Every verdict was audited to cover every arm that has an answer.
- **Cost:** provider usage counts at fitted per-million prices: cache write $4.00, cache read $0.10, output $10.00.
- **Ratios:** geometric means of per-question ratios, with bootstrap 95% intervals (10,000 resamples).
- **Time windows:**
  - Arms of one table ran on the same evening but not always interleaved. Wall-time differences between arms that ran in different windows include GitHub latency.
  - The candidate round in section 8 interleaves its arms question by question.
- **Server cost:** retired instructions and peak memory of the server process, with v19 and v20 alternating flow by flow.

Full method: [METHOD.md](../../../METHOD.md) · [TESTING_ENV.md](../../../TESTING_ENV.md).
