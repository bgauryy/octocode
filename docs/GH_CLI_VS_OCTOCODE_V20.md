# Octocode v20 vs v19 and GitHub CLI

**Octocode v20 matched GitHub CLI's mean answer quality at 9.917/10 while using 30.4% fewer uncached input tokens.** Against v19, v20 used 45.1% fewer uncached input tokens. GitHub CLI finished the research session fastest, 3 minutes 42 seconds ahead of v20.

[Quality](#answer-quality) · [Tokens](#model-tokens) · [Time](#session-time) · [Local tools](#local-tools-by-task) · [Workflows](#tool-workflows) · [GitHub reads](#github-read-times) · [Evidence](#evidence-and-methods)

![v20 used the fewest uncached tokens. GitHub CLI finished the research session fastest, and cached GitHub CLI completed two reads fastest.](benchmark-comparison.svg)

## Research sessions

**27 December 2026 · Packaged v20.4.0 `906bf451b25a`.** Gemini 4 Carbon ran at low reasoning effort. It answered the same 30 GitHub questions in order, once per setup. Each session kept its own conversation history. The baselines were Octocode 19.1.0 and GitHub CLI 2.96.0.

### Answer quality

Carbon and Neon reviewed anonymous answers in opposite orders. Across [120 paired reviews](#blind-judgments-for-the-new-sessions), v20 scored higher for depth than v19 and slightly lower than GitHub CLI.

| Baseline → v20 | Quality /10 | Depth /5 | Fully supported /30 |
|---|---:|---:|---:|
| v19 → v20 | 9.900 → 9.917 | 4.767 → 4.917 | 25 → 26 |
| GitHub CLI → v20 | 9.917 → 9.917 | 4.900 → 4.858 | 25 → 25 |

Both judges had to agree that the answer supported every required claim. Each panel scored the same v20 answers against a different baseline.

### Model tokens

**Uncached input** is total input minus cache hits. The totals cover all 30 questions.

<details>
<summary>Uncached input by setup</summary>

<!-- chart:uncached -->

```text
Octocode v20      603,446  ███████████
Octocode v19    1,098,809  ████████████████████
GitHub CLI        866,920  ███████████████▊
```

</details>

v20 used fewer uncached tokens with equal or higher quality on **19 of 30 questions against GitHub CLI** and **17 of 30 against v19**.

**One question drove most of the saving against GitHub CLI.** On Q22, the judges scored GitHub CLI higher (9.5 vs 8.5). It used 212,942 uncached input tokens to v20's 8,363. Subtracting Q22 from both totals leaves a 9.0% saving for v20. Later turns still include the earlier conversation. [Compare all questions](#new-results-by-question)

<details>
<summary>Input, cache hits and output tokens</summary>

| Tokens | v19 | v20 | GitHub CLI |
|---|---:|---:|---:|
| Total input | 17,037,852 | 17,253,198 | 25,250,223 |
| Cached input | 15,939,043 | 16,649,752 | 24,383,303 |
| Output | 68,129 | 64,200 | 69,207 |

Median uncached input per question was 14,361 tokens for v20, 17,575.5 for v19 and 16,548 for GitHub CLI. Including cached tokens, v20 processed 1.3% more total input than v19. Provider charges were unavailable. [Session totals](#latest-paid-comparison)

</details>

### Session time

Elapsed minutes and seconds include model and network waits on a shared host.

<details>
<summary>Session time by setup</summary>

<!-- chart:session -->

```text
Octocode v20      46m 11s  ██████████████████
Octocode v19      51m 20s  ████████████████████
GitHub CLI        42m 29s  ████████████████▌
```

</details>

All 90 answers completed. Errors occurred on 1 of 153 tool calls for v20, 3 of 145 for v19 and 8 of 151 for GitHub CLI.

## Tool performance

**28 December 2026 · Local debug build v20.4.0 `43a275a0a8c0`.** All [14 MCP tools and two graph commands](#local-build-tool-ratings) passed their behavior checks on macOS arm64. The answer scores above apply only to the packaged build.

### Local tools by task

**v20 used 44–80% less memory at the first tool reply.** Reads, text searches and directory listings finished sooner on the first call. TypeScript references took 74% longer on the first call and 38% less time on the repeat. Repeating the directory listing took 0.32 ms longer (4.18 → 4.50 ms).

![v20 used less memory on all four tasks. The first TypeScript reference call was slower and the repeat was faster.](benchmark-local.svg)

<details>
<summary>Local timings and memory in text</summary>

**Elapsed time in milliseconds · v19 → v20**

Medians cover 12 rounds per task, alternating which version ran first. Timings exclude MCP startup.

<!-- local:timing -->

| v20 tool and task | First call | Repeat |
|---|---:|---:|
| `localFetch` · 120 lines | 99.13 → 38.45 | 20.20 → 3.56 |
| `localSearch` · 100 files | 257.66 → 125.39 | 17.68 → 9.72 |
| `structureSearch` · directory tree | 241.47 → 67.24 | 4.18 → 4.50 |
| `lspSearch` · TypeScript references | 346.50 → 602.35 | 21.80 → 13.49 |

<!-- /local:timing -->

**Memory at the first reply** includes the server and its live child processes. All eight measurements use the same scale.

<!-- chart:footprint -->

```text
Read v19         87.76 MB  ████████████
Read v20         36.64 MB  █████
Search v19      101.80 MB  █████████████▉
Search v20       32.07 MB  ████▍
Tree v19        100.81 MB  █████████████▊
Tree v20         19.92 MB  ██▊
Refs v19        146.34 MB  ████████████████████
Refs v20         82.53 MB  ███████████▎
```

</details>

<details>
<summary>CPU time and repeat memory by tool, plus local workflow tokens</summary>

**v19 → v20.** The first text search finished 51% sooner but consumed 2.49 times as much CPU. CPU time adds work across cores. Repeat calls used less CPU on all four tasks.

<!-- local:resources -->

| Tool | First CPU ms | Repeat CPU ms | Repeat MB |
|---|---:|---:|---:|
| `localFetch` | 100.39 → 62.53 | 26.57 → 3.26 | 88.71 → 36.78 |
| `localSearch` | 289.84 → 721.86 | 49.41 → 21.43 | 102.78 → 33.63 |
| `structureSearch` | 242.66 → 108.06 | 4.80 → 3.30 | 101.28 → 19.93 |
| `lspSearch` | 415.30 → 352.86 | 27.28 → 10.28 | 149.75 → 83.99 |

<!-- /local:resources -->

Across the four local workflows in the 11-workflow replay below, each version made 16 calls. v20 returned **35.8% fewer reply tokens** (15,555 → 9,994). The syntax workflow returned more evidence on v20. [Per-tool token counts](#workflow-results)

</details>

Both versions returned the same 120 lines, five text hits, 11 files and two directories, and 21 TypeScript reference locations including the declaration. [Fixtures and raw measurements](#local-tools)

### Tool workflows

v20 returned **58.2% fewer reply tokens** across [11 workflows](#workflow-results). These counts measure tool text alone, using `o200k_base`.

<!-- chart:workflow -->

```text
Octocode v20       19,103  ████████▍
Octocode v19       45,677  ████████████████████
```

Ten workflows returned fewer tokens. Rust syntax search returned more because v20 found 206 matches where v19 found none.

**Batch related reads.** Grouping five ranges into one request cut argument tokens from 327 to 119 and returned all nine missing lines, completing the 11-line request. [Read measurements](#tool-payload-tokens)

### GitHub read times

**Reading the same file twice took 477.94 ms on v20**, 60.8% less time than v19 and 20.7% less than default GitHub CLI. Default GitHub CLI used less CPU. Medians cover 12 rounds on Apple Silicon and include one startup per Octocode pair.

The separate `gh api --cache 1h` run was fastest at 390.96 ms. It also changed the home directory, authentication and schedule, so the test cannot isolate the effect of caching. [Full timing results](#local-build-check)

<details>
<summary>Elapsed time by setup</summary>

<!-- chart:reads -->

```text
Octocode v20    477.94 ms  ███████▉
Octocode v19  1,218.26 ms  ████████████████████
GitHub CLI      602.91 ms  █████████▉
gh (cached)     390.96 ms  ██████▍
```

</details>

[Reproduce the research study](../packages/octocode-benchmark/HARNESS.md#run-the-paid-comparison) · [Run local checks](../packages/octocode-benchmark/HARNESS.md#measure-a-local-development-build) · [Release readiness](../packages/octocode-benchmark/results/release-20.4.0/README.md)

## Evidence and methods

Open a section for individual measurements, checks and links to the data. The two v20 builds have different source revisions and compiler profiles. Comparing their timings cannot isolate the effect of a code change.

<details>
<summary>27 December · Research sessions, all 30 questions and judge scores</summary>

<!-- paid-study -->
## Latest paid comparison

**90 answers and 120 blind reviews.** Gemini 4 Carbon at low reasoning effort ran one continuous 30-question session per setup. For uncached input, v20 used 45.1% less than v19 and 30.4% less than GitHub CLI. GitHub CLI finished fastest at 42m 28.98s. Each setup ran once. The sessions started at different times and overlapped with builds and reviews on the shared machine. Network and model wait time count toward elapsed time.

| Session metric | Octocode 19.1.0 | Octocode 20.4.0 | GitHub CLI 2.96.0 |
|---|---:|---:|---:|
| Total input including cache | 17,037,852 | 17,253,198 | 25,250,223 |
| Uncached input | 1,098,809 | 603,446 | 866,920 |
| Uncached on the first request of each turn | 281,313 | 125,891 | 139,641 |
| Uncached on later requests | 817,496 | 477,555 | 727,279 |
| Cached input | 15,939,043 | 16,649,752 | 24,383,303 |
| Output tokens | 68,129 | 64,200 | 69,207 |
| Model requests | 139 | 162 | 181 |
| Tool calls | 145 | 153 | 151 |
| Tool text delivered, bytes | 1,275,380 | 802,952 | 1,030,960 |
| Calls with errors | 3 | 1 | 8 |
| Trimmed calls | 35 | 0 | 1 |
| Conversation compactions | 2 | 1 | 1 |
| Session time | 51m 19.96s | 46m 10.76s | 42m 28.98s |
| Median turn, s | 79.07 | 79.29 | 61.46 |
| 95th percentile turn, s | 197.04 | 227.08 | 347.92 |
| Median uncached input per question | 17,575.5 | 14,361 | 16,548 |

The two uncached subtotals split each turn at its first model request. The first request can include earlier conversation history. A call with an error can be followed by a successful retry. All 90 turns completed.

The v20 goals were at most 500,000 uncached input tokens, 28 minutes and 120 tool calls, with mean quality of at least 9.90 against GitHub CLI. v20 met 1 of these four goals.

### Quality and token savings by question

Each comparison covers all 30 questions. “Both” counts questions where v20 used strictly fewer uncached input tokens and earned an equal or higher mean quality score from the two judges. Scores measure correctness and completeness. Judges also recorded a separate preference.

| Baseline | Uncached tokens saved | Fewer tokens | Both | Largest saving (tokens) | Saving without that question |
|---|---:|---:|---:|---:|---:|
| v19 | 495,363 | 18 | 17 | Q16 (184,742) | 34.4% |
| GitHub CLI | 263,474 | 20 | 19 | Q22 (204,579) | 9.0% |

The final column removes the same question from both totals and recalculates the percentage. It shows how much the largest saving affected this run. Later turns still include earlier conversation history. The percentages describe token use, and provider charges are unavailable.

### Uncached input and conversation growth

The [request ledger](../packages/octocode-benchmark/results/tool-efficiency/paid/octo-carbon-request-usage.csv) compares each request with the previous request in the same session, including across questions. Growth starts from zero for the first request. A smaller input counts as zero growth.

| Session | Within growth | Beyond growth | Total uncached tokens |
|---|---:|---:|---:|
| v19 | 432,853 | 665,956 | 1,098,809 |
| v20 | 368,540 | 234,906 | 603,446 |
| GitHub CLI | 438,791 | 428,129 | 866,920 |

For example, if input grows by 200 tokens and 500 tokens are uncached, 200 count within growth and 300 beyond it. This splits the same uncached total shown above. A conversation can change or be compacted without growing. The counts alone cannot explain why tokens were uncached.

### Blind judgments for the new sessions

Gemini 4 Carbon and Gemini 4 Neon independently compared the same v20 answers against each baseline in reversed order. Scores are means out of ten. Wins and ties require agreement. A split means the judges differed. Carbon also wrote the answers.

| Baseline | Baseline score | v20 score | Baseline wins | v20 wins | Ties | Splits |
|---|---:|---:|---:|---:|---:|---:|
| v19 | 9.900 | 9.917 | 2 | 6 | 13 | 9 |
| GitHub CLI | 9.917 | 9.917 | 5 | 3 | 13 | 9 |

The [judging rubric](../packages/octocode-benchmark/instructions/judge.md) scores depth out of five for reasoning and evidence. “Supported” requires both judges to confirm that every required material claim was present and supported. Each panel reviewed the same v20 answers against a different baseline.

| Baseline | Baseline depth | v20 depth | Baseline supported | v20 supported |
|---|---:|---:|---:|---:|
| v19 | 4.767 | 4.917 | 25/30 | 26/30 |
| GitHub CLI | 4.900 | 4.858 | 25/30 | 25/30 |

The [review log](../packages/octocode-benchmark/results/tool-efficiency/paid/octo-carbon-panel-costs.csv) counts 120 attempts, including 0 unaccepted attempts. Recorded judge usage was 687,111 uncached input tokens and 238,483 output tokens. Judge usage is separate from the research totals.

### New results by question

All three sessions used the same ordered prompts from [the GitHub bank](https://github.com/bgauryy/octocode/tree/684c17db9cf8479e36c4b26095fb8b74ac34ac1e/packages/octocode-benchmark/questions/github), with [Q13 restricted to patch metadata](../packages/octocode-benchmark/results/tool-efficiency/paid/Q13.md). Compare the three arms within this run. The [issue](https://github.com/redis/redis/issues/15389) and [merged pull request](https://github.com/redis/redis/pull/15433) are the references for Q13. The changed prompt and different builds make the historical comparison approximate. Each row shows uncached input with the lowest value in bold. Each arrow compares the baseline’s mean quality score with v20’s score on that panel. The last two columns give the judges’ preference.

| ID | v19 | v20 | gh | Quality v19 → v20 | Quality gh → v20 | Pick vs v19 | Pick vs gh |
|---|---:|---:|---:|---:|---:|---|---|
| Q1 | 22,886 | **12,548** | 13,456 | 10 → 10 | 10 → 10 | v20 | tie |
| Q2 | 22,856 | **13,993** | 16,946 | 10 → 10 | 10 → 10 | v20 | split |
| Q3 | **7,300** | 8,500 | 9,478 | 10 → 10 | 10 → 10 | tie | tie |
| Q4 | 27,426 | 25,198 | **22,225** | 10 → 10 | 10 → 10 | v20 | split |
| Q5 | 30,724 | 25,123 | **23,373** | 10 → 10 | 10 → 10 | split | split |
| Q6 | **19,220** | 24,261 | 26,268 | 9.5 → 10 | 10 → 10 | v20 | split |
| Q7 | 10,224 | **9,865** | 10,108 | 10 → 10 | 10 → 10 | split | tie |
| Q8 | 13,852 | 19,342 | **10,235** | 10 → 10 | 10 → 10 | tie | gh |
| Q9 | 10,154 | 9,748 | **9,332** | 10 → 10 | 10 → 10 | split | tie |
| Q10 | 11,759 | **8,267** | 9,511 | 10 → 10 | 10 → 10 | tie | v20 |
| Q11 | 24,963 | **18,399** | 25,838 | 9 → 10 | 10 → 10 | v20 | gh |
| Q12 | 10,532 | **8,875** | 11,503 | 10 → 10 | 10 → 10 | tie | tie |
| Q13 | 12,266 | 8,748 | **7,173** | 10 → 10 | 10 → 10 | tie | split |
| Q14 | **5,789** | 6,133 | 6,199 | 10 → 10 | 10 → 10 | split | tie |
| Q15 | **10,614** | 11,576 | 17,144 | 10 → 10 | 10 → 10 | tie | tie |
| Q16 | 197,000 | 12,258 | **8,051** | 10 → 10 | 10 → 10 | v20 | tie |
| Q17 | 12,153 | 13,599 | **12,132** | 10 → 10 | 10 → 10 | tie | tie |
| Q18 | **5,424** | 6,793 | 6,827 | 10 → 10 | 10 → 10 | split | tie |
| Q19 | 25,177 | **19,988** | 25,131 | 10 → 10 | 10 → 10 | split | split |
| Q20 | 97,989 | **14,729** | 16,150 | 10 → 10 | 10 → 10 | tie | tie |
| Q21 | 67,189 | 115,397 | **35,157** | 10 → 10 | 10 → 10 | split | split |
| Q22 | 18,850 | **8,363** | 212,942 | 8.5 → 8 | 9.5 → 8.5 | v19 | gh |
| Q23 | **12,590** | 15,064 | 20,522 | 10 → 10 | 10 → 10 | tie | tie |
| Q24 | **10,744** | 11,955 | 21,296 | 10 → 9.5 | 10 → 10 | split | split |
| Q25 | 16,301 | 46,023 | **15,803** | 10 → 10 | 10 → 10 | v19 | split |
| Q26 | 154,447 | **22,690** | 40,664 | 10 → 10 | 10 → 10 | tie | tie |
| Q27 | 14,192 | 16,655 | **14,052** | 10 → 10 | 10 → 9 | tie | gh |
| Q28 | 55,106 | **50,352** | 168,202 | 10 → 10 | 9 → 10 | split | v20 |
| Q29 | 114,808 | **19,104** | 27,590 | 10 → 10 | 9 → 10 | tie | v20 |
| Q30 | 56,274 | **19,900** | 23,612 | 10 → 10 | 10 → 10 | tie | gh |

[Session totals](../packages/octocode-benchmark/results/tool-efficiency/paid/octo-carbon-3way-summary.csv) · [Tokens, seconds and scores](../packages/octocode-benchmark/results/tool-efficiency/paid/octo-carbon-3way-questions.csv) · [v19 reviews](../packages/octocode-benchmark/results/tool-efficiency/paid/octo-carbon-v19-reviews.csv) · [gh reviews](../packages/octocode-benchmark/results/tool-efficiency/paid/octo-carbon-reviews.csv) · [Build and question fingerprints](../packages/octocode-benchmark/results/tool-efficiency/paid/study.json) · [Procedure](../packages/octocode-benchmark/HARNESS.md#run-the-paid-comparison)
<!-- /paid-study -->

</details>

<details>
<summary>28 December · GitHub and local timings, grouped reads and all 16 tool ratings</summary>

<!-- local-benchmark -->
## Local build check

**2026-12-28 · 16/16 tools passed the local development suite (20.4.0+7b217d33, SHA-256 43a275a0a8c0)** on macOS 26.5.2 (arm64). For two GitHub reads, v20 used 78.4% less CPU time than v19 and 15.1% more than GitHub CLI. These measurements cover tool execution. See [the model study](#latest-paid-comparison) for research costs and [production readiness](../packages/octocode-benchmark/results/release-20.4.0/README.md) for platform coverage.

| Setup | Startup ms | One read ms | Repeat ms | Two reads ms | CPU ms | Peak MB |
|---|---:|---:|---:|---:|---:|---:|
| v19.1.0 | 331.35 | 1213.86 | 4.00 | 1218.26 | 646.58 | 103.66 |
| v20.4.0 | 73.48 | 474.97 | 7.59 | 477.94 | 139.41 | 34.78 |
| GitHub CLI 2.96.0 | Included | 302.43 | 301.58 | 602.91 | 121.17 | 20.67 |

Medians cover 12 rounds per setup, with each launch order used twice. All 72 reads matched the [pinned license](https://github.com/BurntSushi/ripgrep/blob/e50df40a1967708b9781486b1c017e48040bceb0/LICENSE-MIT). Startup is counted once. The peak is the largest sum of process lifetime peaks observed at a response. Short-lived helpers can disappear between samples.

Against the v20 performance goals, startup met the 80 ms target, CPU exceeded the 90 ms target and peak exceeded the 25 MB target. These are engineering targets for this fixture.

The separate GitHub CLI cache control used a fresh cache and environment authentication for each pair. All 24 reads matched. Its two-read medians were 390.96 ms elapsed, 85.06 ms CPU and 21.55 MB peak memory.

| Local fixture | Call | Elapsed ms, v19 → v20 | CPU ms, v19 → v20 | Footprint MB, v19 → v20 |
|---|---|---:|---:|---:|
| Read 120 lines | first | 99.13 → 38.45 | 100.39 → 62.53 | 87.76 → 36.64 |
| Read 120 lines | repeat | 20.20 → 3.56 | 26.57 → 3.26 | 88.71 → 36.78 |
| Search 100 files | first | 257.66 → 125.39 | 289.84 → 721.86 | 101.80 → 32.07 |
| Search 100 files | repeat | 17.68 → 9.72 | 49.41 → 21.43 | 102.78 → 33.63 |

All 96 local calls matched the [100,000-line fixture](#local-speed-and-efficiency). Each workload alternated version order over 12 rounds. The table excludes startup and shows memory at the reply. Timings include contention on a shared host.

| Separate spans → grouped read | Calls | Input bytes | Reply bytes | Elapsed ms |
|---|---:|---:|---:|---:|
| CLI | 5 → 1 | 889 → 341 | 941 → 744 | 1,963.22 → 381.06 |
| MCP | 5 → 1 | 889 → 341 | 1,323 → 875 | 20.72 → 7.51 |

Both methods returned all nine missing lines. Two lines verified before timing completed the 11-line request. These are single observations, with separate reads first. CLI times include process launches. MCP uses one open session. [Fixture and byte counts](#optimization-checks)

The offline run passed 1,375 checks in 652 calls using 373 recorded responses. The live subset repeated 434 checks in 207 calls. All 48 extra malformed requests were rejected.

### Local build tool ratings

A pass requires every check in the tool’s group and rejection of all malformed requests. Both graph tools share one check group. The overall total also includes cross-tool checks. Calls count valid and invalid scenarios from the behavior suite. The last column counts separate probes.

| Tool | Rating | Calls | Group checks passed | Invalid requests rejected |
|---|---|---:|---:|---:|
| localSearch | Pass | 56 | 41/41 | 3/3 |
| localFetch | Pass | 124 | 172/172 | 3/3 |
| structureSearch | Pass | 109 | 72/72 | 3/3 |
| lspSearch | Pass | 72 | 97/97 | 3/3 |
| clasify | Pass | 29 | 29/29 | 3/3 |
| graphBuild | Pass | 8 | 85/85 | 3/3 |
| graphQuery | Pass | 38 | 85/85 | 3/3 |
| ghSearchRepo | Pass | 12 | 33/33 | 3/3 |
| artifactSearch | Pass | 26 | 36/36 | 3/3 |
| ghSearchCode | Pass | 19 | 36/36 | 3/3 |
| ghStructure | Pass | 15 | 21/21 | 3/3 |
| ghGetHistoryItem | Pass | 39 | 70/70 | 3/3 |
| ghGetFileContent | Pass | 55 | 88/88 | 3/3 |
| ghSearchHistory | Pass | 25 | 50/50 | 3/3 |
| securityCheck | Pass | 21 | 44/44 | 3/3 |
| ghCloneRepo | Pass | 4 | 15/15 | 3/3 |

[Raw times](../packages/octocode-benchmark/results/tool-efficiency/local-build/performance.csv) · [Build hashes](../packages/octocode-benchmark/results/tool-efficiency/local-build/performance.json) · [Tool ratings](../packages/octocode-benchmark/results/tool-efficiency/local-build/tools.csv) · [Read grouping](../packages/octocode-benchmark/results/tool-efficiency/local-build/reads.json) · [Verification](../packages/octocode-benchmark/results/tool-efficiency/local-build/run.json) · [Rerun](../packages/octocode-benchmark/HARNESS.md#measure-a-local-development-build)
<!-- /local-benchmark -->

</details>

<details>
<summary>28 December · Test inputs, 11 workflows, token counts and the rejected run</summary>

## Local build provenance

The host build came from the shared workspace at `79f2146db` with local changes. The frozen executable, the native package installed alongside the local launcher and the host output matched [SHA-256 43a275a0a8c0](../packages/octocode-benchmark/results/tool-efficiency/local-build/run.json). The version string was `20.4.0+7b217d33`. All timing runs used macOS arm64, Node 26.4.0, v19.1.0 and GitHub CLI 2.96.0 where applicable. The [preproduction checks](../packages/octocode-benchmark/results/release-20.4.0/README.md) cover this same binary.

[Three-way measurements](#local-build-check) · [Raw observations](../packages/octocode-benchmark/results/tool-efficiency/local-build/performance.csv) · [Manifest](../packages/octocode-benchmark/results/tool-efficiency/local-build/performance.json) · [Reproduce](../packages/octocode-benchmark/HARNESS.md#measure-a-local-development-build)

- Across 12 balanced rounds, v20 took 60.8% less time, 78.4% less CPU and 66.4% less peak memory than v19 for two GitHub reads. v19 repeated the read faster at 4.00 vs 7.59 ms.
- Compared with default GitHub CLI, v20 took 20.7% less time but used 15.1% more CPU and 68.3% more peak memory. Cached GitHub CLI finished in 390.96 ms vs 477.94 ms on v20.
- On the first local search v20 took 125.39 vs 257.66 ms, with 721.86 vs 289.84 ms of CPU. Multiple threads can spend more CPU time than the elapsed interval. Local reads, repeat search and all four reply footprints improved over v19.
- The [first attempt](../packages/octocode-benchmark/results/tool-efficiency/local-build/rejected/performance.csv) failed validation. In GitHub round 5 the v19 peak counter fell 16,384 bytes below its sampled footprint. The [original manifest](../packages/octocode-benchmark/results/tool-efficiency/local-build/rejected/performance.json) identifies the rejected run. The report uses a complete second schedule. No individual rounds were substituted.

## Local tools

[Chart and timings](#local-tools-by-task) · [File reads and text searches](../packages/octocode-benchmark/results/tool-efficiency/local-build/performance.csv) · [Trees and references](../packages/octocode-benchmark/results/tool-efficiency/local-build/local-tools.csv) · [Additional run manifest](../packages/octocode-benchmark/results/tool-efficiency/local-build/local-tools.json) · [Reproduction steps](../packages/octocode-benchmark/HARNESS.md#measure-a-local-development-build)

Each task used 12 rounds, alternating which version ran first. Every version started a fresh session, listed its tools, then made the same call twice. The first and repeat timings exclude discovery. CPU time covers work across cores. Memory is the physical footprint of the server and live descendants when the reply arrived, in decimal MB. A helper can start and stop between samples.

| v19 call | v20 call | Evidence checked on both calls |
|---|---|---|
| `localGetFileContent` | `localFetch` | Lines 1–120 of a 1,000-line file |
| `localSearch` text | `localSearch` | Five matches at line 500 across 100 files |
| `localSearch` tree | `structureSearch` | All 11 files and two directories, depth two |
| `lspGetSemantics` references | `lspSearch` | One declaration, ten imports and ten calls in a TypeScript project |

The [original run](../packages/octocode-benchmark/results/tool-efficiency/local-build/performance.json) covers the first two tasks. A separate run on the same host and binaries covers the last two. Its [fixture](../packages/octocode-benchmark/scripts/local_tools.py) compares every returned path or path and line pair, including duplicates. These are small, controlled tasks. The [large repository LSP tests](../packages/octocode-benchmark/results/lsp-latency/fleet.md) measure concurrent hovers separately.

## Workflow results

Both versions ran the workflows on 28 December. Each arrow runs from v19 to local v20. Counts include follow-ups. Ten workflows used fewer reply tokens on v20. The [81 MCP calls](../packages/octocode-benchmark/results/tool-efficiency/local-build/workflows.csv) exclude CLI diagnostics, discovery and deliberate pacing. The first three rows measure one pass each. LSP and GitHub use the repeat pass of the same session. Per-call times are single observations on a shared machine.

| Workflow | Calls | Argument tokens | Reply tokens | Text bytes | Wire bytes |
|---|---:|---:|---:|---:|---:|
| localSearch | 7 → 7 | 322 → 192 | 9,983 → 3,999 | 38,457 → 14,742 | 75,510 → 17,429 |
| localFetch | 2 → 2 | 75 → 62 | 1,445 → 1,420 | 5,533 → 4,758 | 11,741 → 5,152 |
| structureSearch | 3 → 3 | 129 → 104 | 1,891 → 3,811 | 5,993 → 12,615 | 11,868 → 13,481 |
| lspSearch | 4 → 4 | 164 → 174 | 2,236 → 764 | 8,360 → 2,329 | 16,000 → 2,858 |
| ghSearchRepo | 4 → 3 | 118 → 130 | 2,704 → 640 | 10,155 → 2,209 | 19,442 → 2,566 |
| ghSearchCode | 3 → 3 | 123 → 149 | 1,257 → 417 | 4,831 → 1,108 | 9,283 → 1,462 |
| ghStructure | 4 → 5 | 161 → 225 | 11,170 → 971 | 47,773 → 2,755 | 90,328 → 3,417 |
| ghGetFileContent | 4 → 3 | 221 → 168 | 4,674 → 3,516 | 16,506 → 10,465 | 31,771 → 11,391 |
| ghSearchHistory | 3 → 3 | 117 → 142 | 2,711 → 710 | 10,024 → 1,748 | 18,814 → 2,123 |
| ghGetHistoryItem | 3 → 3 | 131 → 127 | 3,024 → 885 | 12,516 → 2,788 | 23,005 → 3,248 |
| ghCloneRepo | 5 → 3 | 324 → 340 | 4,582 → 1,970 | 16,906 → 5,631 | 32,472 → 6,178 |
| Total | 42 → 39 | 1,885 → 1,813 | 45,677 → 19,103 | 177,054 → 61,148 | 340,234 → 69,305 |

After the code-search measurements, the auxiliary resource probe hit a cleanup race. Repeating the CLI and resource checks after allowing graceful shutdown completed successfully. The CLI retrieved 47 unique paths across two pages. The advertised tool and output resources both resolved.

The [independent v20 replay](../packages/octocode-benchmark/results/tool-efficiency/local-build/checks.json) passed 41 evidence checks and a repeated-secret regression test. It covered source ranges, syntax, references, repository metadata, GitHub search, history, file content and sparse cloning. See the [scenario descriptions](#6-eleven-workflows-on-real-repositories). The scripts used the interfaces available to each version. The rows measure the cost of completing those paths, with some differences in returned evidence.

- `structureSearch` returned more text. The v19 pattern reported zero matches in the classifier sources. The v20 count was 206. A plain line count found 205 because it omitted the async function at [units.rs, line 280](../packages/octocode-native/crates/tool-clasify/src/selection/judge/units.rs#L280). Counting both forms confirmed 206. The extra count and alternate pattern probes are outside the three timed steps.
- The local fetch used outline and ranges. The GitHub repository workflow combined two metadata lookups in v20. Repository structure used materialization and search in v20 and two file fetches in v19. GitHub results and checkout contents can change.
- GitHub CLI has no corresponding local workflow arm. The other five tools participated in the [behavior suite](../packages/octocode-benchmark/results/tool-efficiency/local-build/tools.csv). Their checks cover response contracts, including controlled classifier responses. They do not estimate model answer quality.

## Tool payload tokens

[Payload samples](../packages/octocode-benchmark/results/tool-efficiency/local-build/payloads.csv) use `gpt-tokenizer@4.1.2` with `o200k_base`. Each MCP call counts compact argument JSON and content text independently. The GitHub CLI sample counts the command and raw response. Discovery counts instructions and listed tools once. These counts exclude model prompts, caching, history and billing.

| Fixture | v19 | Local v20 | GitHub CLI |
|---|---:|---:|---:|
| GitHub discovery tokens | 18,425 | 4,221 | — |
| Local discovery tokens | 18,425 | 6,866 | — |
| Two GitHub replies | 702 | 598 | 448 |
| Two local file replies | 3,490 | 3,158 | — |
| Two local search replies | 1,790 | 276 | — |

Grouping five reads saved 63.6% of argument tokens (327 → 119), retained all nine missing lines and reduced MCP reply bytes from 1,323 to 875. The locally installed planner reproduced the [archived argument counts](../packages/octocode-benchmark/results/tool-efficiency/paired/read-inputs.csv) exactly. [Grouped read observations](../packages/octocode-benchmark/results/tool-efficiency/local-build/reads.json)

</details>

<details>
<summary>Local debug vs packaged v20 · Two paired runs</summary>

## Paired v20 timing

The local development binary and the earlier optimized package differ in compiler profile and source. Both schedules showed higher median runtime and CPU on the local build for all three workloads. The largest gap was search, which also had lower peak memory. These figures cannot isolate a change in source performance. Recheck on an optimized build from the same sources before release.

Each table uses 12 alternating pairs per workload. Total includes startup, first call and repeat. The last column counts paired rounds where local v20 was lower. Memory is decimal MB. The startup footprint pools 36 launches.

[Initial pairs](../packages/octocode-benchmark/results/tool-efficiency/local-build/paired.csv) · [Manifest](../packages/octocode-benchmark/results/tool-efficiency/local-build/paired.json)

| Workload | Metric | Packaged | Local | Change | Lower locally |
| --- | ---: | ---: | ---: | ---: | ---: |
| github | Startup ms | 61.84 | 88.29 | +42.8% | 0/12 |
| github | Total ms | 412.90 | 442.95 | +7.3% | 5/12 |
| github | CPU ms | 104.20 | 149.56 | +43.5% | 0/12 |
| github | Peak MB | 31.24 | 30.33 | -2.9% | 5/12 |
| read | Startup ms | 106.81 | 116.20 | +8.8% | 3/12 |
| read | Total ms | 126.02 | 165.75 | +31.5% | 0/12 |
| read | CPU ms | 119.82 | 187.57 | +56.5% | 0/12 |
| read | Peak MB | 24.09 | 37.87 | +57.2% | 0/12 |
| search | Startup ms | 87.31 | 123.93 | +41.9% | 2/12 |
| search | Total ms | 160.74 | 305.60 | +90.1% | 0/12 |
| search | CPU ms | 210.69 | 881.36 | +318.3% | 0/12 |
| search | Peak MB | 49.52 | 34.06 | -31.2% | 10/12 |

| Run | Startup footprint MB, packaged | Local | Lower locally |
| --- | ---: | ---: | ---: |
| local-build | 7.095 | 8.791 | 1/36 |

### Confirmation

[Second schedule](../packages/octocode-benchmark/results/tool-efficiency/local-build/confirmation/paired.csv) · [Manifest](../packages/octocode-benchmark/results/tool-efficiency/local-build/confirmation/paired.json)

| Workload | Metric | Packaged | Local | Change | Lower locally |
| --- | ---: | ---: | ---: | ---: | ---: |
| github | Startup ms | 59.07 | 69.85 | +18.2% | 0/12 |
| github | Total ms | 428.56 | 440.86 | +2.9% | 3/12 |
| github | CPU ms | 90.32 | 145.10 | +60.6% | 0/12 |
| github | Peak MB | 29.34 | 34.88 | +18.9% | 1/12 |
| read | Startup ms | 79.30 | 94.15 | +18.7% | 0/12 |
| read | Total ms | 91.29 | 124.44 | +36.3% | 0/12 |
| read | CPU ms | 94.72 | 155.55 | +64.2% | 0/12 |
| read | Peak MB | 24.78 | 39.45 | +59.2% | 0/12 |
| search | Startup ms | 82.40 | 103.09 | +25.1% | 2/12 |
| search | Total ms | 119.99 | 252.15 | +110.1% | 0/12 |
| search | CPU ms | 184.55 | 827.87 | +348.6% | 0/12 |
| search | Peak MB | 49.44 | 34.38 | -30.5% | 12/12 |

| Run | Startup footprint MB, packaged | Local | Lower locally |
| --- | ---: | ---: | ---: |
| confirmation | 7.070 | 8.963 | 0/36 |

</details>

<details>
<summary>27 December · Packaged performance, earlier v20 comparisons and release checks</summary>

<!-- release-benchmark -->
## Latest release check

**2026-12-27 · 16/16 tools passed the packaged suite** on macOS 26.5.2 (arm64). For two GitHub reads, v20 used 85.5% less CPU time than v19 and 25.3% less than GitHub CLI. These measurements cover tool execution. See [the model study](#latest-paid-comparison) for research costs and [production readiness](#production-readiness) for platform coverage.

| Setup | Startup ms | One read ms | Repeat ms | Two reads ms | CPU ms | Peak MB |
|---|---:|---:|---:|---:|---:|---:|
| v19.1.0 | 915.60 | 2009.21 | 10.96 | 2058.25 | 865.88 | 107.12 |
| v20.4.0 | 86.71 | 447.62 | 1.81 | 459.52 | 125.43 | 31.28 |
| GitHub CLI 2.96.0 | Included | 358.69 | 353.77 | 721.65 | 167.99 | 20.38 |

Medians cover 12 rounds per setup, with each launch order used twice. All 72 reads matched the [pinned license](https://github.com/BurntSushi/ripgrep/blob/e50df40a1967708b9781486b1c017e48040bceb0/LICENSE-MIT). Startup is counted once. The peak is the largest sum of process lifetime peaks observed at a response. Short-lived helpers can disappear between samples.

Against the v20 performance goals, startup exceeded the 80 ms target, CPU exceeded the 90 ms target and peak exceeded the 25 MB target. These are engineering targets for this fixture.

The separate GitHub CLI cache control used a fresh cache and environment authentication for each pair. All 24 reads matched. Its two-read medians were 372.40 ms elapsed, 114.45 ms CPU and 21.28 MB peak memory.

| Local fixture | Call | Elapsed ms, v19 → v20 | CPU ms, v19 → v20 | Footprint MB, v19 → v20 |
|---|---|---:|---:|---:|
| Read 120 lines | first | 156.83 → 17.78 | 129.47 → 26.56 | 93.05 → 20.95 |
| Read 120 lines | repeat | 54.22 → 1.17 | 34.26 → 2.78 | 93.20 → 22.00 |
| Search 100 files | first | 280.97 → 34.28 | 312.13 → 94.84 | 108.33 → 41.62 |
| Search 100 files | repeat | 20.97 → 4.50 | 53.99 → 15.89 | 109.09 → 45.58 |

All 96 local calls matched the [100,000-line fixture](#local-speed-and-efficiency). Each workload alternated version order over 12 rounds. The table excludes startup and shows memory at the reply. Timings include contention on a shared host.

| Separate spans → grouped read | Calls | Input bytes | Reply bytes | Elapsed ms |
|---|---:|---:|---:|---:|
| CLI | 5 → 1 | 889 → 341 | 941 → 744 | 2,012.51 → 379.4 |
| MCP | 5 → 1 | 889 → 341 | 1,323 → 875 | 7.92 → 3.14 |

Both methods returned all nine missing lines. Two lines verified before timing completed the 11-line request. These are single observations, with separate reads first. CLI times include process launches. MCP uses one open session. [Fixture and byte counts](#optimization-checks)

The offline run passed 1,339 checks in 652 calls using 328 recorded responses. The live subset repeated 426 checks in 201 calls. All 48 extra malformed requests were rejected.

### Latest tool ratings

A pass requires every check in the tool’s group and rejection of all malformed requests. Both graph tools share one check group. The overall total also includes cross-tool checks. Calls count valid and invalid scenarios from the behavior suite. The last column counts separate probes.

| Tool | Rating | Calls | Group checks passed | Invalid requests rejected |
|---|---|---:|---:|---:|
| localSearch | Pass | 56 | 41/41 | 3/3 |
| localFetch | Pass | 124 | 172/172 | 3/3 |
| structureSearch | Pass | 109 | 72/72 | 3/3 |
| lspSearch | Pass | 72 | 95/95 | 3/3 |
| clasify | Pass | 29 | 29/29 | 3/3 |
| graphBuild | Pass | 8 | 85/85 | 3/3 |
| graphQuery | Pass | 38 | 85/85 | 3/3 |
| ghSearchRepo | Pass | 12 | 33/33 | 3/3 |
| artifactSearch | Pass | 26 | 36/36 | 3/3 |
| ghSearchCode | Pass | 19 | 36/36 | 3/3 |
| ghStructure | Pass | 15 | 21/21 | 3/3 |
| ghGetHistoryItem | Pass | 39 | 70/70 | 3/3 |
| ghGetFileContent | Pass | 55 | 88/88 | 3/3 |
| ghSearchHistory | Pass | 25 | 50/50 | 3/3 |
| securityCheck | Pass | 21 | 44/44 | 3/3 |
| ghCloneRepo | Pass | 4 | 15/15 | 3/3 |

[Raw times](../packages/octocode-benchmark/results/tool-efficiency/latest/performance.csv) · [Build hashes](../packages/octocode-benchmark/results/tool-efficiency/latest/performance.json) · [Tool ratings](../packages/octocode-benchmark/results/tool-efficiency/latest/tools.csv) · [Read grouping](../packages/octocode-benchmark/results/tool-efficiency/latest/reads.json) · [Verification](../packages/octocode-benchmark/results/tool-efficiency/latest/run.json) · [Rerun](../packages/octocode-benchmark/HARNESS.md#refresh-the-release-benchmark)
<!-- /release-benchmark -->

## What changed in this build

The [runtime](../packages/octocode-native/crates/runtime/src/runtime/engine.rs) now loads grammar and source decoding details when the full catalog needs them. MCP discovery and workers skip that conversion. [Authentication](../packages/octocode-native/crates/runtime/src/runtime/auth.rs) shares the resolved configuration. [MCP guidance](../packages/octocode-native/crates/cli/src/cli/mcp_server/resources.rs) now shows only routes that the connection can use.

### Paid results compared with the last v20 build

The [previous run](../packages/octocode-benchmark/results/tool-efficiency/swarm-54e41f1b498e/paid/study.json) and [current run](../packages/octocode-benchmark/results/tool-efficiency/paid/study.json) used the same question digest, model, agent and GitHub CLI version. Uncached input fell for v20 while elapsed time increased. v20 went from using more uncached tokens than GitHub CLI to using fewer. GitHub CLI overtook v20 on elapsed time. With one session per setup per run, these differences cannot be attributed to the code changes alone.

| Session | Previous uncached input | Current uncached input | Previous time | Current time |
|---|---:|---:|---:|---:|
| v19 | 1,249,104 | 1,098,809 | 46m 37s | 51m 20s |
| v20 | 764,073 | 603,446 | 36m 53s | 46m 11s |
| GitHub CLI | 607,949 | 866,920 | 37m 58s | 42m 29s |

[Previous totals](../packages/octocode-benchmark/results/tool-efficiency/swarm-54e41f1b498e/paid/octo-carbon-3way-summary.csv) · [Current totals](../packages/octocode-benchmark/results/tool-efficiency/paid/octo-carbon-3way-summary.csv)

### Read requests

The [planner](../skills/octocode-research/scripts/plan-reads.mjs) now sends the owner, repository and commit once when every query in a call shares them. This reduced the grouped request by **20.3% in bytes and 23.7% in tokens**. Expanding both plans gives exactly the original five spans, in order. Both CLI and MCP returned all nine missing lines from the pinned files.

| Plan | Calls | Input bytes | Input tokens |
|---|---:|---:|---:|
| separate | 5 | 889 | 327 |
| previous | 1 | 428 | 156 |
| current | 1 | 341 | 119 |

The [token check](../packages/octocode-benchmark/HARNESS.md#count-tokens-in-the-planned-reads) uses `gpt-tokenizer` 4.1.2 with `o200k_base` on each compact JSON input. [Counts and hashes](../packages/octocode-benchmark/results/tool-efficiency/paired/read-inputs.csv) cover the arguments only. The paid sessions used native MCP without this skill. Their Gemini counters measure a different workload.

### Paired measurements on this revision

**Startup memory fell slightly in both runs.** The table pools the 36 startup observations per build in each run, across GitHub reads, local reads and local searches. It measures process footprint after MCP startup and tool discovery. Peak memory after tool calls is shown separately.

| Run | Previous MB | Current MB | Lower in |
|---|---:|---:|---:|
| paired | 7.168 | 7.111 | 23/36 |
| confirmation | 7.193 | 7.103 | 29/36 |

Both builds report `20.4.0+9b50d904`. Their native SHA-256 prefixes are `54e41f1b498e` and `906bf451b25a` respectively. Each test alternated launch order for 12 rounds, opened a fresh session and made two calls. Totals include startup. The final column counts rounds in which the current build used less time or memory. Percentages use unrounded medians.

| Workload | Metric | Previous | Current | Change | Lower in |
|---|---|---:|---:|---:|---:|
| github | Startup ms | 66.64 | 63.99 | -4.0% | 8/12 |
| github | Total ms | 413.64 | 398.25 | -3.7% | 5/12 |
| github | CPU ms | 106.99 | 101.58 | -5.1% | 7/12 |
| github | Peak MB | 31.22 | 31.24 | +0.1% | 7/12 |
| read | Startup ms | 126.27 | 118.31 | -6.3% | 8/12 |
| read | Total ms | 149.07 | 137.21 | -8.0% | 8/12 |
| read | CPU ms | 115.43 | 123.53 | +7.0% | 7/12 |
| read | Peak MB | 25.14 | 24.36 | -3.1% | 6/12 |
| search | Startup ms | 147.23 | 147.21 | -0.0% | 5/12 |
| search | Total ms | 265.37 | 232.65 | -12.3% | 8/12 |
| search | CPU ms | 234.66 | 228.04 | -2.8% | 8/12 |
| search | Peak MB | 50.10 | 49.63 | -0.9% | 7/12 |

The [samples](../packages/octocode-benchmark/results/tool-efficiency/paired/performance.csv) and [manifest](../packages/octocode-benchmark/results/tool-efficiency/paired/performance.json) cover 48 GitHub reads and 96 local calls. The [previous measurements](../packages/octocode-benchmark/results/tool-efficiency/swarm-54e41f1b498e/latest/run.json) and [previous paid sessions](../packages/octocode-benchmark/results/tool-efficiency/swarm-54e41f1b498e/paid/octo-carbon-3way-summary.csv) remain available.

### Confirmation run

**v20 finished two GitHub reads 33.9% faster than default GitHub CLI and used 19.2% less CPU in the repeat.** GitHub CLI finished the first read sooner. It also used less peak memory. With caching enabled, GitHub CLI led on all three two-read metrics at 360.50 ms elapsed, 100.48 ms CPU and 21.68 MB peak.

| Setup | Startup ms | One read ms | Repeat ms | Two reads ms | CPU ms | Peak MB |
|---|---:|---:|---:|---:|---:|---:|
| v19 | 677.63 | 1692.83 | 6.98 | 1699.40 | 879.48 | 108.50 |
| v20 | 85.32 | 466.53 | 3.54 | 472.98 | 130.00 | 31.30 |
| gh | Included | 350.30 | 361.63 | 715.08 | 160.98 | 20.65 |

The [three-way repeat](../packages/octocode-benchmark/results/tool-efficiency/confirmation/performance.csv) verified 72 GitHub reads, 24 cached reads and 96 local calls. The [manifest](../packages/octocode-benchmark/results/tool-efficiency/confirmation/performance.json) identifies the same executables as the first run. One-minute [host load averages](../packages/octocode-benchmark/results/tool-efficiency/confirmation/load.csv) were 39.36 before this test, 54.79 before the paired test and 43.00 afterward. Other work was running on this 12-core Mac.

| Workload | Metric | Previous | Current | Change | Lower in |
|---|---|---:|---:|---:|---:|
| github | Startup ms | 91.97 | 99.83 | +8.5% | 5/12 |
| github | Total ms | 453.80 | 465.19 | +2.5% | 6/12 |
| github | CPU ms | 127.21 | 128.36 | +0.9% | 4/12 |
| github | Peak MB | 31.57 | 31.36 | -0.7% | 4/12 |
| read | Startup ms | 120.87 | 118.93 | -1.6% | 7/12 |
| read | Total ms | 149.49 | 144.11 | -3.6% | 5/12 |
| read | CPU ms | 125.69 | 127.88 | +1.7% | 6/12 |
| read | Peak MB | 23.64 | 23.41 | -0.9% | 7/12 |
| search | Startup ms | 126.66 | 126.78 | +0.1% | 6/12 |
| search | Total ms | 199.67 | 220.18 | +10.3% | 4/12 |
| search | CPU ms | 210.97 | 208.67 | -1.1% | 6/12 |
| search | Peak MB | 46.96 | 48.09 | +2.4% | 5/12 |

In the [paired repeat](../packages/octocode-benchmark/results/tool-efficiency/confirmation/paired.csv), GitHub elapsed time and CPU changed direction. There is no consistent GitHub speedup over the previous v20 build. Local reads took less time and used slightly less peak memory in both runs, but their median CPU time increased. Search CPU fell in both. The [repeat manifest](../packages/octocode-benchmark/results/tool-efficiency/confirmation/paired.json) covers 48 more GitHub reads and 96 local calls.

### What to improve next

Only the quality goal passed in the paid run. To reach the other three goals, v20 needs to save 103,446 uncached input tokens, 18 minutes 11 seconds and 33 tool calls. The [request ledger](../packages/octocode-benchmark/results/tool-efficiency/paid/octo-carbon-request-usage.csv) shows 234,906 uncached tokens beyond net conversation growth. Test history reuse with the same recorded tool responses before changing how evidence is returned. For the Mac runtime, profile the first GitHub read and the worker’s peak memory separately. The repeat read already takes under 4 ms at the median.

## Production readiness

**The Apple Silicon Mac package passed the release benchmark. Production sign-off remains open.** This run covered macOS arm64 only. The installed 94.29 MB executable matched the paid and timed binary byte for byte. The launcher passed version, schema, local search, configuration and contract fingerprint checks against published Core 22.0.0. Preflight ran in an isolated copy with local Yarn overrides removed. Rust lint, the skills check and documentation verification passed. Nothing was published.

| Mac check | Passed | Failed | Skipped or ignored |
|---|---:|---:|---:|
| CLI unit and integration tests, final run | 716 | 0 | 0 |
| Runtime unit and integration tests | 1,141 | 0 | 4 |
| Upgrade from 19.1.0 and rollback | 26 | 0 | 8 |
| Upgrade from 20.3.2 and rollback | 32 | 0 | 2 |

The [upgrade checks](../packages/octocode-benchmark/results/tool-efficiency/paired/upgrades.csv) covered local and global installs before bundling the updated report. Both paths skipped Homebrew. Some v19 checks require native CLI or graph functionality that v19 lacks. Remove the old global v19 package before installing the renamed package to avoid an executable conflict. See the [upgrade procedure](../packages/octocode-native/docs/PUBLISHING.md#check-upgrades-and-rollback).

**Issues observed during [verification](../packages/octocode-benchmark/results/tool-efficiency/paired/verification.csv)**

- The first build mentioned unavailable graph tools in a restricted MCP session. The rebuilt package filters those routes. The [resource tests](../packages/octocode-native/crates/cli/tests/mcp_server.rs) check that the remaining guide matches the research skill.
- One [cache-clear test](../packages/octocode-native/crates/cli/tests/warm_server.rs) returned macOS error 22 once while stopping two warm servers. The full CLI suite passed on retry without a code change. The cause remains open.
- A preliminary Rust hover check returned a diagnostic availability flag on only one interface. The complete offline suite passed with a private Cargo home for the fixture. A second run passed all 95 language-server checks. The failed run recorded one extra check because the harness adds a check when it detects a difference. The cause remains open.

These checks cover the frozen Mac package. Other sessions changed the CLI and language server after the build. The [earlier platform checks](../packages/octocode-benchmark/results/tool-efficiency/platforms/checks.csv), [development gates](../packages/octocode-benchmark/results/tool-efficiency/platforms/gates.csv) and [workspace results](../packages/octocode-benchmark/results/tool-efficiency/platforms/workspaces.csv) apply to the earlier build. They cannot establish readiness for this binary or for later checkout changes.

</details>

<details>
<summary>Historical results · Earlier builds, models and test conditions</summary>

## At a glance

**Historical baseline.** The remaining tables describe earlier builds unless explicitly marked current. See [the latest check](#latest-release-check) for the current packaged build. The first six rows cover [30 GitHub research questions](#paired-results). The last four cover [one file read twice](#speed-cpu-and-memory) on Apple Silicon, including startup. Bold marks the lowest value in each row. The CPU and memory figures apply only to the file test.

| Benchmark metric | Octocode 19.1.0 | Octocode 20.4.0 | GitHub CLI (`gh`) |
| --- | ---: | ---: | ---: |
| Uncached input tokens | 989,016 | **634,665** | 972,143 |
| Output tokens | 84,532 | **62,469** | 68,713 |
| Text received, bytes | 1,475,077 | **750,195** | 1,003,379 |
| Tool calls | 177 | 162 | **125** |
| Calls trimmed by the host | 31 | **0** | 60 |
| Session time | 44m 53s | 33m 35s | **32m 35s** |
| One read, ms | 1,263.11 | 518.09 | **298.32** |
| Two reads, ms | 1,267.31 | **523.59** | 594.38 |
| CPU for two reads, ms | 666.84 | **117.23** | 125.11 |
| Peak memory for two reads, MB | 104.68 | 33.75 | **20.65** |

- **v20 vs v19** · The agent used 35.8% fewer uncached tokens and finished 11 min 19 s sooner. In the two-read test v20 used 82.4% less CPU time and 67.8% less peak memory.
- **v20 vs GitHub CLI** · The agent used 34.7% fewer uncached tokens and finished 60 s later. Default `gh` was quickest for one file read. For two identical reads, v20 finished ahead of default `gh`. The separate `gh api --cache 1h` test had a median of 419.12 ms for both reads.
- **Release checks** · All 16 tools passed their tested cases. Across 11 workflows, v20 returned 73.7% fewer text bytes and 84.1% fewer bytes in complete replies than v19.

> [!IMPORTANT]
> **Two questions explain the net token savings over `gh`.** On Q15 and Q21, v20 saved 359,789 uncached tokens. Across the other 28 questions it used 22,311 more. Both judges called each comparison a tie. [Question data][questions] · [Judge scores][ghjudges]

| What do you want to compare? | Results |
|---|---|
| Agent sessions | [Tokens and time](#paired-results) · [Blind reviews](#blind-reviews) · [All 30 questions](#all-30-questions) |
| Release checks | [11 workflows](#6-eleven-workflows-on-real-repositories) · [16 tool ratings](#7-what-changed-in-each-tool) · [Startup](#8-mcp-startup) |
| Release performance | [Speed, CPU and memory](#speed-cpu-and-memory) · [GitHub reads](#github-file-reads) · [Local tools](#local-speed-and-efficiency) |
| After the benchmark | [Read grouping and native checks](#optimization-checks) · [Paired release measurements](#paired-release-measurements) |
| Earlier builds | [Cost and speed](#earlier-runs) · [CPU and memory](#cpu-instructions) · [Earlier tool measurements](#earlier-tool-measurements) |
| Evidence | [Validation](#validation) · [Reproduction steps](#reproduce-the-release-checks) · [Source tables](#source-tables) |

## Paired results

The Carbon agent answered the same questions in order in three separate sessions. Each session retained its own conversation and cache. Octocode used MCP and GitHub CLI used the shell. These are observations from one session per setup. The [benchmark protocol][protocol] explains how the sessions work. The saved session data omit the exact `gh` version. The separate file test used `gh` 2.96.0 and Octocode `20.4.0+9b50d904`.

### 1. Input and output

The last two columns show the change from each baseline to v20. A minus sign means v20 used less. Percentages use the totals for all 30 questions.

| Metric | v19 | v20 | `gh` | vs v19 | vs `gh` |
| --- | ---: | ---: | ---: | ---: | ---: |
| All input tokens | 21,119,856 | 18,631,570 | 20,847,291 | −11.8% | −10.6% |
| Cached input tokens | 20,130,840 | 17,996,905 | 19,875,148 | −10.6% | −9.5% |
| **Uncached input tokens** | 989,016 | 634,665 | 972,143 | −35.8% | −34.7% |
| Output tokens | 84,532 | 62,469 | 68,713 | −26.1% | −9.1% |
| Delivered text, bytes | 1,475,077 | 750,195 | 1,003,379 | −49.1% | −25.2% |

Uncached input equals all input minus cache reads. The provider reused 95.32% of input for v19, 96.59% for v20 and 95.34% for `gh`. Delivered text counts bytes after the host trimmed replies. The shell and MCP had different output limits. Token savings alone cannot establish a dollar cost.

[Session counters][sessions] · [Per-question input and text][questions] · [Paired differences][pairs]

### 2. Time and reliability

| Metric | v19 | v20 | `gh` | vs v19 | vs `gh` |
| --- | ---: | ---: | ---: | ---: | ---: |
| Session, seconds | 2,693.21 | 2,014.56 | 1,954.89 | −25.2% | +3.1% |
| Median question, seconds | 68.11 | 57.42 | 51.63 | −15.7% | +11.2% |
| 95th percentile, seconds | 147.27 | 167.34 | 186.13 | +13.6% | −10.1% |
| Slowest question, seconds | 368.94 | 173.28 | 257.03 | −53.0% | −32.6% |
| Model requests | 174 | 173 | 155 | −0.6% | +11.6% |
| Tool calls | 177 | 162 | 125 | −8.5% | +29.6% |

v20 finished sooner than v19 on **25 of 30** questions, though its 95th percentile was 20.07 seconds slower. Against `gh` it finished sooner on **12 of 30**. A tool call can batch several queries or shell commands.

| Reliability measure | v19 | v20 | `gh` |
|---|---:|---:|---:|
| Calls trimmed by the host | 31/177 | **0/162** | 60/125 |
| Recorded errors per call | 3/177 (1.69%) | 1/162 (0.62%) | 1/125 (0.80%) |
| Conversation compactions | 2 | 1 | 1 |
| Failed questions | 0 | 0 | 0 |

The [action log][actions] records zero retries for both v20 and `gh`. It flags two shell replies containing error text, separate from the recorded error count. There is no equivalent v19 action log in this set. [Timing and error counters][sessions] include startup once in session time.

## Blind reviews

### 3. Quality and depth

Carbon and Neon each reviewed 30 anonymous answer pairs per comparison. The [rubric][judge] scores correctness and completeness out of 10 and reasoning and evidence out of 5. Each score below averages 60 judgments. The two panels scored v20 separately.

| Pair, v20 first | Quality out of 10 | Depth out of 5 | Fully supported out of 30 | v20 wins | Other wins | Ties | Split |
|---|---:|---:|---:|---:|---:|---:|---:|
| [v20 vs v19][v19judges] | 9.85 vs 9.87 | 4.82 vs 4.77 | 27 vs 27 | 5 | 4 | 12 | 9 |
| [v20 vs `gh`][ghjudges] | 9.87 vs 9.90 | 4.92 vs 4.88 | 28 vs 28 | 2 | 4 | 14 | 10 |

Both judges had to agree on a win, a tie or full support for an answer. A split means the judges gave different preferences. **v20 scored slightly higher on depth and slightly lower on quality in both panels.** Neither comparison produced a majority of wins for either side.

## All 30 questions

**How often did v20 use less?** Each count compares the same question across sessions. A question can use less text and still consume more uncached input because the model also reads conversation history.

| Baseline | Fewer uncached tokens | Fewer text bytes | Less time |
| --- | ---: | ---: | ---: |
| v19 | 25/30 | 30/30 | 25/30 |
| `gh` | 20/30 | 21/30 | 12/30 |

### Where the totals changed most

| Question | v20 minus v19, tokens | v20 minus `gh`, tokens | What the records show |
|---|---:|---:|---|
| Q15 · Hono | −3,929 | −149,395 | Both v20 and `gh` made three calls. v20 used `ghGetHistoryItem` for all three. |
| Q21 · LangChain | −92,729 | −210,394 | v20 made ten calls against eight for `gh`. Their replies differed by only 5,041 bytes. |
| Q23 · Linux | +86,272 | +87,836 | v20 delivered less text than both alternatives and still used the most uncached input on this question. |
| Q28 · Hermes | −116,268 | −38,462 | This was the largest input saving against v19. Both judges preferred the v19 answer. |

[Action details][actions] · [Question measurements][questions] · [v20 minus GitHub CLI][pairs]

#### Which requests cost more?

The opening requests used **40,940 more** uncached tokens in v20 than in `gh`. Follow-ups used **378,418 fewer**, a net saving of **337,478**. The opening request for a new question can include previous turns. These measurements cannot establish why a model reused context.

The table shows v20 minus `gh` for the two largest input increases and three largest time increases. Calls count MCP calls or shell actions. Requests count model requests. Positive values mean v20 used more. Time excludes startup.

| Question | Opening tokens | Later tokens | Total tokens | Calls | Requests | Seconds | Blind verdict |
|---|---:|---:|---:|---:|---:|---:|---|
| Q23 · Linux | −58 | +87,894 | +87,836 | 0 | 0 | +6.03 | Tie |
| Q27 · React Query | +36,745 | +2,860 | +39,605 | +2 | +2 | +31.77 | `gh` |
| Q26 · Zustand | +92 | −69,274 | −69,182 | +1 | −1 | +52.05 | Split |
| Q6 · Express | +439 | +13,212 | +13,651 | +7 | +7 | +42.65 | Split |
| Q5 · Vue | −205 | +6,035 | +5,830 | +4 | +4 | +37.80 | Split |

Q23 and Q27 account for 127,441 of 164,409 extra tokens across all turns where v20 used more input. Inspect follow-up requests on Q23 and the context entering Q27. Check the read sequence on Q6 and Q5. Q26 illustrates why time needs its own measurement.

All 30 [paired rows][pairs] reconcile to the [session totals][sessions] for opening, later and total uncached input, output, calls, model requests and reply bytes. Verdicts agree with the [60 blind reviews][ghjudges]. The [session comparison command](../packages/octocode-benchmark/HARNESS.md#compare-completed-sessions) checks individual request counters for future runs.

### 4. Input and verdicts by question

Numbers are uncached input tokens. **Bold** marks the lowest count in each row. The last two columns name the preferred answer in each comparison or report a tie or split. Topic labels follow the [GitHub question index](#github-question-ledger). Expand the tables below for the time, reply size and scores for each question. [Source data][questions]

| ID | Topic | v19 | v20 | `gh` | vs v19 | vs `gh` |
| --- | --- | ---: | ---: | ---: | --- | --- |
| Q1 | Next.js route regex | 29,200 | **12,748** | 13,775 | tie | tie |
| Q2 | Repository discovery | 30,857 | 19,271 | **15,274** | v19 | split |
| Q3 | Flask route history | 12,133 | **11,863** | 13,907 | tie | tie |
| Q4 | Axios redirects | 30,230 | **20,364** | 23,063 | tie | tie |
| Q5 | Vue hydration diff | 32,633 | 29,666 | **23,836** | split | split |
| Q6 | Express router | 28,193 | 34,531 | **20,880** | v20 | split |
| Q7 | Zustand and Next.js | 11,005 | **9,855** | 10,225 | tie | tie |
| Q8 | VS Code keybindings | 16,635 | **13,221** | 16,869 | v20 | tie |
| Q9 | Fastify lifecycle | 9,440 | **8,948** | 9,829 | split | gh |
| Q10 | Axios Node entry | 12,825 | 10,476 | **9,014** | split | gh |
| Q11 | esbuild service | 28,497 | **17,972** | 22,452 | v19 | tie |
| Q12 | Node streams | 11,704 | 10,780 | **7,711** | tie | tie |
| Q13 | Redis fix PR | 13,496 | 14,430 | **12,788** | tie | tie |
| Q14 | Vitest dependencies | 9,653 | **5,884** | 6,259 | tie | tie |
| Q15 | Hono JSX pull request | 16,876 | **12,947** | 162,342 | tie | tie |
| Q16 | ESLint parser | 96,005 | 15,360 | **11,503** | v20 | v20 |
| Q17 | Next.js fetch memoization | 46,305 | **10,853** | 13,535 | tie | tie |
| Q18 | Vite dependencies | 9,847 | **6,407** | 7,181 | tie | v20 |
| Q19 | Node child processes | **19,956** | 22,399 | 25,807 | split | split |
| Q20 | Actions exec output | 16,122 | **13,341** | 18,180 | split | tie |
| Q21 | LangChain createAgent | 126,033 | **33,304** | 243,698 | split | tie |
| Q22 | Axios release diff | 22,878 | **11,367** | 11,742 | split | split |
| Q23 | Linux write syscall | 14,458 | 100,730 | **12,894** | tie | tie |
| Q24 | Axios buildFullPath | 18,004 | 14,485 | **11,025** | split | split |
| Q25 | Axios review thread | 15,701 | **11,421** | 13,577 | split | split |
| Q26 | Zustand docs | 34,108 | **25,867** | 95,049 | tie | split |
| Q27 | React Query API | 19,852 | 51,724 | **12,119** | v20 | gh |
| Q28 | Hermes memory | 163,573 | **47,305** | 85,767 | v19 | split |
| Q29 | MCP HTTP authorization | 65,665 | **18,736** | 20,240 | v20 | split |
| Q30 | Chromium IPC | 27,132 | **18,410** | 21,602 | v19 | gh |

<details>
<summary>Elapsed seconds and text bytes for each question</summary>

Question times exclude session startup. Text counts bytes delivered after any trimming.

| ID | v19 s | v20 s | `gh` s | v19 bytes | v20 bytes | `gh` bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Q1 | 47.48 | 24.04 | 26.34 | 32,455 | 9,169 | 17,386 |
| Q2 | 102.20 | 61.55 | 58.88 | 57,602 | 23,435 | 16,536 |
| Q3 | 46.06 | 37.93 | 53.94 | 16,466 | 13,792 | 13,032 |
| Q4 | 85.82 | 62.22 | 76.11 | 91,924 | 30,783 | 43,446 |
| Q5 | 141.60 | 119.97 | 82.17 | 87,670 | 55,972 | 55,503 |
| Q6 | 82.19 | 98.48 | 55.83 | 63,953 | 33,366 | 35,051 |
| Q7 | 39.71 | 28.80 | 35.56 | 14,971 | 9,334 | 10,486 |
| Q8 | 51.06 | 44.90 | 41.92 | 30,262 | 22,466 | 28,119 |
| Q9 | 38.36 | 26.62 | 44.23 | 25,388 | 9,903 | 14,238 |
| Q10 | 38.96 | 40.57 | 38.04 | 29,967 | 12,621 | 10,000 |
| Q11 | 114.86 | 70.67 | 67.39 | 50,098 | 25,987 | 43,748 |
| Q12 | 57.15 | 40.82 | 25.64 | 21,408 | 9,888 | 11,762 |
| Q13 | 43.29 | 43.70 | 45.72 | 27,911 | 18,012 | 13,678 |
| Q14 | 34.90 | 26.96 | 18.18 | 12,029 | 6,674 | 7,456 |
| Q15 | 54.32 | 54.29 | 47.33 | 30,682 | 12,417 | 26,322 |
| Q16 | 135.19 | 58.06 | 40.98 | 29,480 | 18,817 | 12,681 |
| Q17 | 66.22 | 50.79 | 52.51 | 27,190 | 15,517 | 22,754 |
| Q18 | 36.31 | 25.41 | 29.05 | 10,730 | 6,109 | 6,991 |
| Q19 | 79.56 | 106.32 | 77.48 | 47,148 | 31,905 | 40,715 |
| Q20 | 60.78 | 53.67 | 66.99 | 34,065 | 16,266 | 28,252 |
| Q21 | 147.27 | 117.46 | 186.13 | 112,092 | 68,779 | 73,820 |
| Q22 | 65.33 | 59.41 | 47.12 | 43,503 | 14,990 | 14,821 |
| Q23 | 69.99 | 56.78 | 50.75 | 23,574 | 9,494 | 11,791 |
| Q24 | 118.58 | 63.09 | 53.50 | 43,088 | 23,722 | 11,882 |
| Q25 | 61.42 | 44.36 | 47.51 | 23,987 | 14,613 | 31,558 |
| Q26 | 147.02 | 167.34 | 115.29 | 86,915 | 38,177 | 63,999 |
| Q27 | 94.78 | 78.98 | 47.22 | 42,300 | 23,068 | 15,992 |
| Q28 | 368.94 | 173.28 | 257.03 | 197,014 | 101,865 | 227,249 |
| Q29 | 125.09 | 84.66 | 79.22 | 74,289 | 34,195 | 45,978 |
| Q30 | 137.97 | 92.62 | 85.91 | 86,916 | 38,859 | 48,133 |

</details>

<details>
<summary>Quality and depth scores for each question</summary>

Each cell shows the named baseline first and v20 second. The scores average the two judges for that pair. Quality is out of 10 and depth is out of 5.

| ID | Quality, v19 vs v20 | Depth, v19 vs v20 | Quality, `gh` vs v20 | Depth, `gh` vs v20 |
| --- | ---: | ---: | ---: | ---: |
| Q1 | 10 vs 10 | 5 vs 5 | 10 vs 10 | 5 vs 5 |
| Q2 | 10 vs 10 | 5 vs 5 | 10 vs 10 | 5 vs 5 |
| Q3 | 10 vs 10 | 5 vs 5 | 10 vs 10 | 5 vs 5 |
| Q4 | 10 vs 10 | 5 vs 5 | 10 vs 10 | 5 vs 5 |
| Q5 | 10 vs 10 | 5 vs 5 | 10 vs 10 | 5 vs 5 |
| Q6 | 9 vs 10 | 5 vs 5 | 10 vs 10 | 5 vs 5 |
| Q7 | 10 vs 10 | 5 vs 5 | 10 vs 10 | 5 vs 5 |
| Q8 | 10 vs 10 | 5 vs 5 | 10 vs 10 | 5 vs 5 |
| Q9 | 10 vs 10 | 4 vs 4 | 10 vs 10 | 5 vs 5 |
| Q10 | 10 vs 10 | 5 vs 5 | 10 vs 10 | 5 vs 5 |
| Q11 | 10 vs 10 | 5 vs 5 | 10 vs 10 | 5 vs 5 |
| Q12 | 10 vs 10 | 5 vs 5 | 10 vs 10 | 5 vs 5 |
| Q13 | 10 vs 10 | 5 vs 5 | 10 vs 10 | 5 vs 5 |
| Q14 | 10 vs 10 | 5 vs 5 | 10 vs 10 | 5 vs 5 |
| Q15 | 10 vs 10 | 5 vs 5 | 10 vs 10 | 5 vs 5 |
| Q16 | 10 vs 10 | 4.5 vs 5 | 10 vs 10 | 4.5 vs 5 |
| Q17 | 10 vs 10 | 5 vs 5 | 10 vs 10 | 5 vs 5 |
| Q18 | 9 vs 9 | 4 vs 4 | 9.5 vs 9.5 | 4 vs 4.5 |
| Q19 | 10 vs 10 | 5 vs 5 | 10 vs 10 | 5 vs 5 |
| Q20 | 10 vs 10 | 5 vs 5 | 10 vs 10 | 5 vs 5 |
| Q21 | 10 vs 10 | 5 vs 5 | 10 vs 10 | 5 vs 5 |
| Q22 | 9.5 vs 9.5 | 4 vs 4 | 9.5 vs 9 | 4 vs 4.5 |
| Q23 | 10 vs 10 | 5 vs 5 | 10 vs 10 | 5 vs 5 |
| Q24 | 10 vs 9.5 | 4.5 vs 4.5 | 9.5 vs 9.5 | 4.5 vs 4.5 |
| Q25 | 10 vs 10 | 5 vs 5 | 10 vs 10 | 5 vs 5 |
| Q26 | 10 vs 10 | 5 vs 5 | 10 vs 10 | 5 vs 5 |
| Q27 | 9 vs 9 | 4.5 vs 5 | 9 vs 9 | 5 vs 5 |
| Q28 | 9.5 vs 9 | 3.5 vs 3.5 | 9.5 vs 9 | 4.5 vs 4 |
| Q29 | 10 vs 10 | 4 vs 5 | 10 vs 10 | 5 vs 5 |
| Q30 | 10 vs 9.5 | 5 vs 4.5 | 10 vs 10 | 5 vs 5 |

</details>

## Tool results

### 5. Calls in the GitHub study

The seven tools below account for all 162 v20 calls. File reads alone contributed 100 calls and 74.8% of the text. The [action log][actions] also records 125 shell calls for the GitHub CLI session.

| v20 tool | Calls | Queries | Text bytes |
| --- | ---: | ---: | ---: |
| `ghGetFileContent` | 100 | 243 | 561,222 |
| `ghGetHistoryItem` | 22 | 32 | 109,647 |
| `ghStructure` | 17 | 24 | 40,698 |
| `ghSearchCode` | 14 | 20 | 31,538 |
| `artifactSearch` | 4 | 4 | 1,196 |
| `ghSearchRepo` | 3 | 3 | 414 |
| `ghSearchHistory` | 2 | 3 | 5,480 |
| **Total** | 162 | 329 | 750,195 |

### 6. Eleven workflows on real repositories

[28 December rerun with fresh v19 and local v20 measurements](#workflow-results)

The **27 December 2026** release checks paired saved v19 results with a rerun of `20.4.0+9b50d904` on macOS ARM64. All eleven workflows passed their evidence checks and returned less text on v20. The seven GitHub workflows saved **92,204 text bytes**. Repository structure alone accounted for 45,087 of those bytes.

Each row includes follow-up calls. Text measures UTF-8 content. Wire size measures the complete JSON-RPC reply, excluding the final newline. The release figures use the repeat pass. GitHub CLI has no corresponding measurement in this test.

| Starting tool | Text bytes, v19 → v20 | Less text | Wire bytes, v19 → v20 | Less wire |
| --- | ---: | ---: | ---: | ---: |
| `ghSearchRepo` | 10,005 → 2,237 | 77.6% | 19,194 → 2,594 | 86.5% |
| `ghSearchCode` | 4,831 → 1,108 | 77.1% | 9,283 → 1,462 | 84.3% |
| `ghStructure` | 47,773 → 2,686 | 94.4% | 90,328 → 3,344 | 96.3% |
| `ghGetFileContent` | 16,504 → 10,465 | 36.6% | 31,767 → 11,391 | 64.1% |
| `ghSearchHistory` | 10,024 → 1,748 | 82.6% | 18,814 → 2,123 | 88.7% |
| `ghGetHistoryItem` | 12,516 → 2,788 | 77.7% | 23,005 → 3,248 | 85.9% |
| `ghCloneRepo` | 17,214 → 5,631 | 67.3% | 33,088 → 6,178 | 81.3% |
| **GitHub subtotal** | 118,867 → 26,663 | 77.6% | 225,479 → 30,340 | 86.5% |
| `localSearch` | 38,351 → 14,271 | 62.8% | 75,314 → 16,949 | 77.5% |
| `localFetch` | 5,533 → 4,616 | 16.6% | 11,741 → 5,002 | 57.4% |
| `structureSearch` | 21,873 → 3,184 | 85.4% | 39,020 → 3,771 | 90.3% |
| `lspSearch` | 8,360 → 2,045 | 75.5% | 16,000 → 2,558 | 84.0% |
| **Local subtotal** | 74,117 → 24,116 | 67.5% | 142,075 → 28,280 | 80.1% |
| **All 11** | 192,984 → 50,779 | 73.7% | 367,554 → 58,620 | 84.1% |

The [workflow measurements][flows] record both v20 passes. Each pass ran once in the same session, excluding setup and deliberate pacing. Repository contents, local paths and service responses can change between runs.

<details>
<summary>First and repeat timings for all eleven v20 workflows</summary>

| Starting tool | First pass, ms | Repeat, ms |
| --- | ---: | ---: |
| `ghSearchRepo` | 1,459.76 | 5.35 |
| `ghSearchCode` | 1,853.89 | 7.35 |
| `ghStructure` | 2,799.73 | 10.03 |
| `ghGetFileContent` | 1,937.31 | 335.62 |
| `ghSearchHistory` | 1,181.82 | 10.06 |
| `ghGetHistoryItem` | 2,079.33 | 3.07 |
| `ghCloneRepo` | 1,905.72 | 48.53 |
| `localSearch` | 826.74 | 474.25 |
| `localFetch` | 25.57 | 2.88 |
| `structureSearch` | 137.31 | 12.27 |
| `lspSearch` | 748.74 | 28.99 |

One observation per pass cannot establish a speed ranking. The timings include follow-up calls.

- `localFetch` counts a symbol outline and one range read. An alternative block read was tested separately.
- `structureSearch` counts a tree, the five largest Rust files, module match counts and symbol locations. Excluding an unsupported graph request removed 4,028 bytes from v19 and 447 from the earlier v20 total.
- The GitHub tasks used repositories including `BurntSushi/ripgrep`, `colinhacks/zod` and `modelcontextprotocol/typescript-sdk`. Eight extra reads and searches kept repeated synthetic secrets masked.
- The [earlier tool measurements](#earlier-tool-measurements) use a separate v20 build and the same saved v19 results.

</details>

### 7. What changed in each tool

All **16 tools passed** on the macOS ARM64 release. The [tool map](V20.md#tool-map) describes the changes. Listing bytes measure each tool’s definition in the full MCP catalog. The two graph tools use the graph CLI. [Release data][ratings] These counts include expected errors and cross-tool cases. They measure coverage of the tested behavior, separately from answer quality.

| v20 tool | Capability | Calls | Checks passed | Listing bytes |
| --- | --- | ---: | ---: | ---: |
| `ghSearchRepo` | Search repositories, list an owner’s projects or look up one project. | 12 | 33/33 | 2,430 |
| `ghSearchCode` | Return matching lines with line numbers and a commit SHA. | 19 | 36/36 | 1,893 |
| `ghStructure` | Browse trees, branches, tags and language breakdowns. | 15 | 21/21 | 1,787 |
| `ghGetFileContent` | Read exact lines or a declaration at a chosen revision. | 55 | 88/88 | 2,451 |
| `ghSearchHistory` | Search workflow runs, alerts and commit diffs. | 25 | 50/50 | 3,778 |
| `ghGetHistoryItem` | Select pull request sections or open a failed job’s log. | 39 | 70/70 | 2,470 |
| `ghCloneRepo` | Clone selected paths for local follow-up. | 4 | 15/15 | 1,047 |
| `artifactSearch` | Look up packages in eight registries, including npm. | 26 | 36/36 | 1,924 |
| `localSearch` | Use one ripgrep command for text, file and count results. | 56 | 41/41 | 1,375 |
| `localFetch` | Read a range, a symbol outline or the block around a match. | 124 | 172/172 | 1,961 |
| `structureSearch` | Sort trees and files or search syntax across 13 parsers. | 109 | 72/72 | 4,538 |
| `lspSearch` | Show symbol roles and fall back to syntax when needed. | 72 | 95/95 | 2,585 |
| `securityCheck` | Look up advisories and project scorecards. | 21 | 44/44 | 2,481 |
| `clasify` | Rank evidence and return supporting passages. | 29 | 28/28 | 4,221 |
| `graphBuild` | Build a repository graph with the graph CLI. | 8 | 85/85 shared | Graph CLI |
| `graphQuery` | Explore impact, cycles, hubs and ranked files. | 38 | 85/85 shared | Graph CLI |

- **Full run** · 1,297 checks passed across 61 cases and 652 calls. Count the 85 graph checks once, then include 167 discovery and settings checks, 211 security checks and 33 release checks.
- **Live providers** · All 426 checks passed in a repeat of 32 provider cases. Those cases overlap the full run.
- **Input validation** · Each tool rejected three malformed requests, 48 in total, outside the full run. The classifier used a loopback service. Paid model accuracy remains untested.
- **Pass criteria** · Each tool had to return a successful result, pass every check in its group and reject an invalid variant, an empty batch and a query with an unknown field. Each rejection had to return `invalidInput`.

### 8. MCP startup

On the original v20 package, the default tool list and server instructions fell from **18,414 to 4,215 tokens** (77.1% fewer, `o200k_base`). The default set also changed from nine tools to seven. Local tools now require opt-in. The six-tool GitHub preset uses 3,756 tokens and omits package lookup.

| Configuration | Tools | Bytes | Tokens |
|---|---:|---:|---:|
| default | 7 | 16,956 | 4,215 |
| github | 6 | 15,068 | 3,756 |
| local | 4 | 11,074 | 2,724 |
| Default with local and clone | 12 | 28,932 | 7,186 |
| Full without classifier key | 13 | 31,482 | 7,815 |
| Full with fixture key | 14 | 36,038 | 8,901 |

Counts include the compact JSON tool array and server instructions once, tokenized separately. A synthetic key enabled classifier discovery. The two graph tools run through the graph CLI.

[Historical startup measurements](#earlier-tool-measurements) · [Configuration changes](V20.md#upgrade-from-19)

## Speed, CPU and memory

**For one GitHub read from a fresh process, GitHub CLI finished first. For two identical reads, v20 beat default `gh` and trailed `gh api --cache 1h`.** On the same two reads, v20 used 58.7% less elapsed time, 82.4% less CPU time and 67.8% less peak memory than v19.

The release measurements ran on 27 December 2026. They isolate tool execution from agent reasoning. The [30-question study](#paired-results) above measures the whole agent session.

### GitHub file reads

Each setup read [ripgrep’s MIT license](https://github.com/BurntSushi/ripgrep/blob/e50df40a1967708b9781486b1c017e48040bceb0/LICENSE-MIT) twice. Times are medians across 12 runs per setup. **One read** and **two reads** include startup. **Repeat** measures just the second request. Each `gh` command starts a new process.

| Setup | Startup, ms | One read, ms | Repeat, ms | Two reads, ms | CPU for two, ms | Peak for two, MB |
|---|---:|---:|---:|---:|---:|---:|
| v19.1.0 MCP | 359.32 | 1,263.11 | 4.18 | 1,267.31 | 666.84 | 104.68 |
| v20.4.0 MCP | 111.04 | 518.09 | 4.50 | 523.59 | 117.23 | 33.75 |
| `gh` 2.96.0 | Included | 298.32 | 294.37 | 594.38 | 125.11 | 20.65 |
| `gh` with `--cache 1h` | Included | 389.25 | 29.41 | 419.12 | 85.99 | 21.58 |

- **One read** · Default `gh` finished ahead of v20 in all 12 rounds. With the MCP server already initialized, v20’s first request took 401.02 ms and v19’s took 904.17 ms.
- **Two reads** · v20 finished ahead of default `gh` in 10 of 12 rounds. Its median elapsed time was 11.9% lower and CPU time was 6.3% lower. Its peak memory was 63.4% higher. Enabling the CLI cache in a separate control brought the CLI median total to 419.12 ms.
- **Repeats** · v20 used 64.5% less CPU time than v19 on the second request, though its median elapsed time was 0.33 ms longer. Each version finished first in six rounds. The network, service response and machine load can change the ranking.

<details>
<summary>All 12 runs of the two-read GitHub test</summary>

Each cell reports **elapsed ms / CPU ms / peak MB** for the two reads, including startup. The cached CLI control ran separately. The main tables use medians of unrounded values.

| Round | v19 | v20 | `gh` | `gh` cached |
| --- | ---: | ---: | ---: | ---: |
| 1 | 1,382.14 / 734.16 / 107.16 | 554.83 / 119.65 / 23.79 | 621.27 / 133.12 / 20.92 | 389.63 / 86.81 / 21.25 |
| 2 | 1,269.26 / 724.21 / 104.48 | 515.69 / 118.31 / 33.85 | 608.27 / 125.39 / 20.38 | 397.53 / 87.15 / 21.53 |
| 3 | 1,256.46 / 697.05 / 107.47 | 849.12 / 116.16 / 28.98 | 595.19 / 121.95 / 21.28 | 313.54 / 79.89 / 22.18 |
| 4 | 1,341.93 / 663.90 / 104.88 | 521.24 / 118.92 / 34.01 | 592.60 / 126.18 / 20.56 | 376.71 / 84.43 / 21.25 |
| 5 | 1,289.30 / 654.95 / 104.26 | 691.97 / 123.73 / 33.62 | 591.81 / 127.71 / 20.74 | 414.68 / 85.72 / 21.01 |
| 6 | 1,209.03 / 683.58 / 102.35 | 546.66 / 121.78 / 34.23 | 613.88 / 127.28 / 20.68 | 397.42 / 80.52 / 21.22 |
| 7 | 1,245.16 / 688.23 / 108.06 | 525.94 / 122.35 / 33.72 | 614.01 / 124.83 / 20.63 | 423.55 / 86.26 / 21.73 |
| 8 | 1,226.33 / 650.63 / 100.94 | 493.77 / 108.74 / 23.77 | 593.56 / 126.27 / 20.74 | 452.90 / 85.15 / 22.28 |
| 9 | 1,252.92 / 669.78 / 105.11 | 478.06 / 113.41 / 34.46 | 584.29 / 116.75 / 20.51 | 565.41 / 90.21 / 21.76 |
| 10 | 1,317.94 / 651.31 / 104.08 | 528.23 / 115.26 / 33.77 | 590.26 / 115.29 / 20.30 | 479.55 / 92.02 / 21.63 |
| 11 | 1,272.58 / 650.93 / 103.93 | 467.95 / 110.54 / 33.74 | 608.37 / 120.41 / 20.58 | 505.74 / 84.24 / 21.02 |
| 12 | 1,265.36 / 657.04 / 105.93 | 463.11 / 107.63 / 34.41 | 583.26 / 117.68 / 20.73 | 544.60 / 87.72 / 22.33 |

</details>

### MCP memory and CPU by phase

CPU time includes work across cores. It can exceed elapsed time. Memory here is the physical footprint at each response, in decimal MB. A CLI process exits after its reply, so it has no retained server footprint to compare.

| Phase | CPU ms, v19 → v20 | Less CPU time | Footprint MB, v19 → v20 |
|---|---:|---:|---:|
| Ready after tool listing | 382.68 → 75.12 | 80.4% | 81.95 → 6.90 |
| First GitHub read | 278.76 → 39.94 | 85.7% | 104.34 → 28.61 |
| Repeat GitHub read | 4.69 → 1.66 | 64.5% | 104.68 → 29.81 |

v20 had one process at tool listing and two after the first GitHub read. Its footprint rose from 6.90 MB to 29.81 MB by the second response. v19 stayed in one process and reached 104.68 MB. After the second read, v20’s footprint was 71.5% smaller than v19’s.

### Local speed and efficiency

The local tests used fresh MCP sessions and a generated 100,000-line text workspace. Both versions returned the requested 120 lines in order and all five expected matches and filenames. These times exclude startup. Each row compares v19 → v20.

| Task | Call | Elapsed ms | Less time | CPU ms | Less CPU time | Footprint MB |
|---|---|---:|---:|---:|---:|---:|
| Read 120 lines | First | 98.72 → 19.36 | 80.4% | 100.07 → 36.41 | 63.6% | 87.27 → 32.69 |
| Read 120 lines | Repeat | 20.02 → 1.61 | 92.0% | 26.14 → 4.06 | 84.5% | 88.26 → 34.35 |
| Search 100 files | First | 258.86 → 36.27 | 86.0% | 289.97 → 108.10 | 62.7% | 102.06 → 49.02 |
| Search 100 files | Repeat | 17.76 → 4.43 | 75.1% | 46.81 → 16.73 | 64.3% | 102.98 → 50.20 |

[All 264 phase measurements](../packages/octocode-benchmark/results/tool-efficiency/v20-release-performance.csv) · [Release executable checksum](#reproduce-the-release-checks)

<details>
<summary>Reproduction and measurement details</summary>

**Host** · Apple M2 Pro, 12 CPU cores, 32 GiB RAM, macOS 26.5.2, Node 26.4.0. The machine was shared. The test used `octocode-mcp@19.1.0` and the packaged `@octocodeai/octocode-mcp` launcher with native `20.4.0+9b50d904`. All trials used the same host and ran sequentially. Each MCP session had a fresh home and cache. The benchmark drained its private worker after each session.

**GitHub** · Run each of the six orders of v19, v20 and default `gh` twice. Initialize MCP and list tools, then call `ghGetFileContent` twice on `BurntSushi/ripgrep`, file `LICENSE-MIT` at `14.1.0`. Use `branch` for v19 and `ref` with `view: "content"` for v20. Run this CLI command twice per round.

```sh
gh api 'repos/BurntSushi/ripgrep/contents/LICENSE-MIT?ref=14.1.0' -H 'Accept: application/vnd.github.raw'
```

The separate cache control repeated the command with `--cache 1h` in a fresh home per pair. It used environment authentication, as did MCP. The default CLI used its configured login. Treat differences between those CLI setups as observations, since both cache and authentication setup changed. Both CLI responses had to match all 1,081 reference bytes. v19 had to contain the complete license text. v20 had to match the revision, 21-line count, original line numbers and every nonblank line. Output formatting and metadata differ.

**Local** · Alternate version order for 12 rounds per workload with local tools enabled. Create `src/file000.txt` through `src/file099.txt`, each with 1,000 LF-terminated lines. For zero-based file `i` and line `j`, format `const ROW_%04d = %06d;` with `j` and `1000 × i + j`. In every twentieth file starting at zero, replace line 500 with `const REFERENCE_MATCH_%03d = 42;` using the file number. In separate sessions, read lines 1–120 of `file001.txt` twice and search `src` for `REFERENCE_MATCH_` twice. Compare `localGetFileContent` with `localFetch` and use `localSearch` on both versions.

**Counters** · The harness timed launch through MCP discovery and each request through its reply with a monotonic clock. CLI timing covered process launch through stdout closure. CPU time uses macOS `proc_pid_rusage` user and system time, including reaped children, converted with `mach_timebase_info`. Each boundary includes live descendants. A single process can finish between samples. Memory at a response uses `ri_phys_footprint`. For peak memory, sum the observed processes’ lifetime peaks at each boundary and take the maximum for each run. Peaks can occur at different times. For CLI, use the larger of the two commands’ peaks. In five local samples, macOS reported a lifetime peak 16 KiB below the current footprint. The CSV preserves both readings. The local table uses only the footprint at the response. All GitHub samples passed the peak check.

Add elapsed and CPU times within each run before taking the median. Phase medians need not add to the total. The tests exclude shutdown and answer checking. They measure one small GitHub file and two local workloads on Apple Silicon. Large repositories, other operations and other platforms need separate measurements.

</details>

## Optimization checks

The earlier v20 optimization package [passed all 16 tool checks](../packages/octocode-benchmark/results/tool-efficiency/v20-optimization-tools.csv) on macOS ARM64. It passed 1,297 checks in 652 calls, covered 67 operations and 24 views and rejected all 48 malformed requests. Per-tool counts matched the [original release](#7-what-changed-in-each-tool). The updated full catalog includes a separate change to the `clasify` description. Its listing grew from 4,221 to 4,342 bytes. The other 13 MCP listing sizes were unchanged.

The initial [release checks](#reproduce-the-release-checks) ran on the updated executable identified below. The full run used 328 recorded provider answers. A live repeat of the provider subset passed 426 checks across 32 cases and 201 calls. Neither run had failed or unverified checks. The live cases overlap the full suite.

The earlier release review found schema drift and missing replay responses. See [production readiness](#production-readiness) for the current candidate and [the new paid sessions](#latest-paid-comparison) for the four model targets.

| Change | Before | After | Evidence preserved |
|---|---:|---:|---|
| Read five spans across two files | 5 calls | 1 call | 9 new lines matched the originals. Two verified lines completed the 11 requested lines. |
| CLI reply bytes | 941 | 744 | Same lines and revision |
| MCP reply bytes | 1,323 | 875 | Same lines and revision |
| Measure rows when expanding a mixed page | 8 measurements | 3 | Same order, errors and continuations |
| Measure rows for expansion when all remain open | 3 measurements | 0 | All remain eligible to grow |
| Compute page room for a completed batch | 1 calculation | 0 | All rows returned |
| Look up a language server on remote-only startup | 4 of 4 launches | 0 of 4 | All four local launches retained the lookup |

**Read fixture.** Run the [planner example](../skills/octocode-research/README.md#plan-pinned-github-reads) and add [Cargo.toml lines 2–3 and 6–7](https://github.com/BurntSushi/ripgrep/blob/e50df40a1967708b9781486b1c017e48040bceb0/Cargo.toml#L2-L7) at the [same revision as the README](https://github.com/BurntSushi/ripgrep/blob/e50df40a1967708b9781486b1c017e48040bceb0/README.md#L3-L15). Compare a separate content read per missing span with one batch. Count CLI `--json` stdout and MCP JSON-RPC replies with single-digit IDs and terminating newlines, excluding discovery. Both approaches produced the same measurements on the original and updated macOS ARM64 release binaries. The planner relies on the caller to identify verified lines.

**Native checks.** The [batch tests](../packages/octocode-native/crates/runtime/src/runtime/engine/channel/batch/fill_tests.rs) count work, independently of timing. For discovery, compare [MCP listings](../packages/octocode-native/crates/cli/src/cli/mcp_server/listing.rs) before and after on native development builds. Cross the two protocol versions `2025-11-25` and `2026-07-28` with full schemas or signatures and local tools on or off. All eight initialization and listing pairs matched byte for byte. All 20 call responses matched after following the four changing cursor IDs. The paginated fixture returned all 72 lines. The development binary SHA-256 prefixes were `22c246b7ec29` and `fdbc855a049e`. These checks preceded the documentation link repair.

### Paired release measurements

**Startup fell 25.6% and total CPU time fell 14.4%.** Both measurements were lower in every paired round. The updated build met the 80 ms startup goal. It missed the 90 ms CPU goal by 7.57 ms and the 25 MB observed peak goal by 8.19 MB. The original build also met the startup goal in this retest.

Each column gives the median of 12 fresh sessions on the same Apple Silicon host. The last column counts rounds where the updated build measured lower. Percentages use unrounded medians. The original package was measured again alongside the update, so these medians can differ from the earlier three-way study.

| Metric | Original v20 | Updated v20 | Change | Lower in |
|---|---:|---:|---:|---:|
| Startup, ms | 78.85 | 58.68 | −25.6% | 12/12 |
| Startup CPU, ms | 70.34 | 56.30 | −20.0% | 12/12 |
| Memory at discovery, MB | 6.86 | 6.59 | −3.9% | 12/12 |
| Total elapsed, ms | 439.20 | 404.64 | −7.9% | 9/12 |
| Total CPU, ms | 113.96 | 97.57 | −14.4% | 12/12 |
| Observed peak, MB | 33.84 | 33.19 | −1.9% | 8/12 |
| Repeat read, ms | 0.90 | 0.85 | −5.0% | 8/12 |

Use the [two-read procedure](#github-file-reads) with the packaged launcher on each side. Alternate which version starts first each round. For each session, initialize MCP, list tools, then read the same pinned license twice. Check the revision, 21-line total, line positions and complete nonblank content against GitHub. All 48 reads matched. The startup measurement ends at the listing. Totals include both calls and startup. Memory uses decimal MB and includes the warm worker when visible. Network and host load affect elapsed time.

In round 6 the updated build’s first response had a reported lifetime peak 16 KiB below its current footprint. The CSV preserves both readings. The later peak for that run exceeded both figures, so using the largest observed footprint as a lower bound leaves the result unchanged.

[Raw timings and process counts](../packages/octocode-benchmark/results/tool-efficiency/v20-optimization-performance.csv) · [Session comparison method](../packages/octocode-benchmark/HARNESS.md#compare-completed-sessions)

Both native binaries report `20.4.0+9b50d904`. Both packages used the same launcher code. The packages came from a shared working tree. The numbers describe the complete builds and cannot isolate each code change.

| macOS ARM64 native executable | SHA-256 |
|---|---|
| Original | `3e1cc335f47470b506d6c80f57d7bd42016e77993b29be81db072ed5454af73e` |
| Updated | `368b27a3d24b6965f4038ab87b6a78aab867a930865ab0f70de07eb68af0bf75` |

## Earlier runs

### 9. What changed with the model and settings

These December 2026 runs used different settings and scoring rules. Their estimated model costs apply only to those runs. In both GitHub runs v20 used fewer calls than `gh`. The cheaper option changed between runs.

| Run and measure | v19 | v20 | `gh` |
|---|---:|---:|---:|
| [10 Dec · 30 GitHub questions](#github-research) · tool calls | 239 | **167** | 327 |
| Session time | 23m 41s | **16m 13s** | 21m 07s |
| Estimated cost | $6.11 | **$3.53** | $3.73 |
| [12 Dec · 30 GitHub questions, high effort](#december-12) · tool calls | 169 | **152** | 204 |
| Mean seconds per question | 33 | **27** | 28 |
| Estimated cost | $3.30 | $2.22 | **$1.91** |

On 10 December the six-tool preset faced GitHub CLI 2.96.0. The [December 10 judge](#quality) required a two-point lead in both answer orders and recorded 30 ties. The Carbon panels above used two judges and counted their stated preferences.

In the December 10 comparison, v20 used 49% fewer tool calls and finished 4 min 54 s sooner than `gh`. The six-tool preset used 636,335 new input and output tokens against 668,177 for `gh`. More cache reads pushed total tokens to 3,491,591 against 2,951,070. [Pricing and cache counts](#github-research) explain why the estimated cost was still lower.

A [separate 68-task comparison](#all-68-tasks) used 12 v20 tools. Against v19, tool calls fell from 632 to 339, failed calls from 68 to 3, session time from 53m 44s to 37m 42s and estimated cost from $15.23 to $6.62. The test covered 30 GitHub questions, 30 local questions and eight workflows. Costs fell on 67 of 68 tasks, including [all 30 local questions](#local-code). All 68 comparisons tied under that run’s scoring rule.

### 10. Installed server performance

The [10 December server test](#server-measurements) alternated v19 and `20.4.0+49f2e3c1` on an Apple M2 Pro. It included the launcher and measured the median of ten starts and three runs per call.

| Measure | v19 | Earlier v20 | Change |
|---|---:|---:|---:|
| Time to list tools | 599 ms | 106 ms | −82.3% |
| CPU time to start | 502 ms | 136 ms | −72.9% |
| Memory at rest | 80.1 MB | 26.5 MB | −66.9% |
| Processes at rest | 1 | 2 | +1 |
| First GitHub file read | 937 ms | 477 ms | −49.1% |
| First GitHub code search | 799 ms | 1,646 ms | +106.0% |
| Repeated GitHub code search | 11 ms | 4 ms | −63.6% |

[First and repeated calls](#server-measurements) can give different rankings. All eight repeated calls were faster on v20. The first code search took longer. The [instruction counts](#cpu-instructions) also show more CPU work on the first call for whole-tree searches and TypeScript document symbols.

## Validation

**Checked against the saved records on 27 December 2026.** The agent comparison reuses the original answers and judge decisions. The [performance tests](#speed-cpu-and-memory) ran separately on the packaged release.

1. **Usage and timing** · Sum the [30 question rows][questions] by tool and compare with the [session totals][sessions]. Input and text totals match exactly. Summed question times differ from the recorded turn totals by at most 0.02 s after rounding. Use session time for elapsed comparisons. Calculate percentage change as `100 × (v20 − baseline) / baseline`.
2. **Judging** · Group the [v19 reviews][v19judges] and [CLI reviews][ghjudges] by question. All 120 judgments reproduce the scores, support counts and verdicts. The two panels share the same v20 answers.
3. **Calls** · All 287 [action rows][actions] reconcile to the question bytes for v20 and `gh`. The [two-way summary][pairsummary] confirms both call totals. The log cannot independently verify the 306 individual CLI invocations reported inside 125 shell calls.
4. **Release** · Sum the [eleven workflow rows][flows] before calculating reductions. Count shared checks once. The [release instructions](#reproduce-the-release-checks) include the executable checksum and replay and live commands.

For a fresh study, follow the [harness][harness] and record the question revision, agent settings, executable hashes and `gh` version. The saved Carbon CSVs omit the exact executable builds and question revision. They support an arithmetic audit. Reproducing the original live responses or independently regrading factual accuracy would require the original session evidence.

## Reproduce the release checks

For the [latest release check](#latest-release-check), use the [package installation and refresh instructions](../packages/octocode-benchmark/HARNESS.md#refresh-the-release-benchmark). The refresh verifies the binary hash and updates only the measured section. The historical tables retain their original inputs.

### Earlier attempts

The [27 December run ledger](../packages/octocode-benchmark/results/tool-efficiency/v20-release-rechecks.csv) includes both failed repeats. The first lacked nine recorded provider responses. The CLI and MCP differed by a three-second retry warning for `pallets/click`. Both preserved the hit and context marks. The run failed verification and contributed no measurements. The separate `ghSearchCode` retest passed all 36 checks.

The second replay missed 21 provider requests and triggered GitHub retry protection. It recorded 134 failed checks and one unverified check. It also exposed a separate change to the Core descriptions of `clasify` fields `questions`, `maxRequests` and `source`. The packaged executable passed 166 of 167 surface checks against that revised workspace. The [development build](../packages/octocode-benchmark/results/tool-efficiency/v20-development-tools.csv) passed all 167, then all 1,297 checks and 48 malformed-input probes. Its `clasify` listing was 4,486 bytes, up from 4,342 in the package. These later runs are excluded from the packaged measurements.

Those two attempts stopped before updating the report. The subsequent packaged refresh for that build completed in one run. Its development history also includes an aborted timing run caused by a progress message referencing the old loop variable. That attempt produced no timing samples.

The original 27 December baseline used `20.4.0+9b50d904` on macOS ARM64. It replayed 328 provider responses and accepted 67 operation names and 24 view selections. Both the full suite and the live subset finished with zero failed or unverified checks. The live subset used 201 calls.

To reproduce that original baseline only, set `bin` to its extracted executable from the repository root. Confirm its
SHA-256 matches `3e1cc335f47470b506d6c80f57d7bd42016e77993b29be81db072ed5454af73e`. The live run needs GitHub authentication and network access.

```sh
export OCTOCODE_LANE=benchmark-release
node skills-dev/octocode-dev/scripts/dev.mjs e2e --tier all --offline --bin "$bin"
node skills-dev/octocode-dev/scripts/dev.mjs e2e --tier github --live --bin "$bin"
```

These commands run the behavior suites. The 48 additional invalid requests, eight masking probes and eleven workflow measurements are separate. See the [tool check procedure](../packages/octocode-benchmark/CHECKS.md#every-tool-every-time).

## Source tables

The tables below preserve earlier builds and experiments. Expand a section for the recorded values. The December 10 agent tests used a fresh session per question. The Carbon comparison above kept each session open for 30 questions. Pooling them would mix different cache and judging conditions.

[Dec 10 quality](#quality) · [GitHub](#github-research) · [Dec 12](#december-12) · [68 tasks](#all-68-tasks) · [Local](#local-code) · [Server](#server-measurements) · [CPU](#cpu-instructions) · [GitHub questions](#github-question-ledger) · [Local questions](#local-question-ledger)

The archive reports paired geometric means and 95% intervals in some tables. The main report calculates percentage changes from totals. Those two methods can give different values.

### Quality

The [original scorecard](https://github.com/bgauryy/octocode/blob/accd47e5ce468196fbd76839461fcaac17a9b390/packages/octocode-benchmark/results/rounds/20.4.0-2026-12-10/SCORECARD.md) reports the results below. The benchmark used Claude Code 2.1.341, runner `claude-sonnet-5-5` and judge `claude-opus-5-5`. The judge received anonymized answers in both orders. A win required a lead of at least two points both times on the same question.

<details>
<summary>Head-to-head scores and repeat run</summary>

| Comparison | Quality (0–10), head-to-head |
| --- | --- |
| 30 GitHub: v20 `github` preset vs `gh` CLI | 9.67 vs 9.77, 30 / 30 tied |
| All 68: v20 vs v19 | **9.85** vs 9.79, 68 / 68 tied |
| 30 GitHub, second run: v20 `github` preset vs the same `gh` answers | 9.67 vs 9.73, 30 / 30 tied |

The six-tool comparison uses the first head-to-head row. The repeat used new Octocode answers and the original CLI answers. The three-way evaluation in the per-question ledger below scored the CLI separately.

</details>

### GitHub research

The [original comparison](https://github.com/bgauryy/octocode/blob/accd47e5ce468196fbd76839461fcaac17a9b390/packages/octocode-benchmark/results/rounds/20.4.0-2026-12-10/COMPARISON.md) covers GitHub research in sections 2 and 6. GitHub CLI 2.96.0 ran through the host's shell tool. The six-tool preset used fewer calls on 26 of 30 questions. The harness refused nine shell commands. The other two failed calls returned errors.

<details>
<summary>Calls, costs, timing and cache reads</summary>

| Metric | v20 (`github` preset) | v19 (8 tools) | `gh` CLI | v20 (12 tools) |
|---|---:|---:|---:|---:|
| Tool calls (failed) | **167 (0)** | 239 (2 path, 1 host, 1 unnamed) | 327 (9 refusals, 2 errors) | 195 (3 timeouts) |
| Model calls | **142** | 188 | 173 | 161 |
| Session time: median / total | **29.6 s / 973 s** | 40.1 s / 1,421 s | 34.3 s / 1,267 s | 35.3 s / 1,451 s |
| Reply characters | **902,204** | 1,673,452 | 987,778 | 945,002 |
| New input (of it, tool replies) | **519,455 (430,232)** | 905,207 (808,291) | 530,574 (446,428) | 545,416 (445,721) |
| Output | **116,880** | 167,361 | 137,603 | 129,020 |
| Cache re-reads | 2,855,256 | 8,209,611 | **2,282,893** | 4,866,929 |
| Fixed prefix re-read per model call | 11,969 | 30,516 | **4,364** | 21,253 |
| Cost / per answer with every fact right | **$3.53 / $0.177** | $6.11 / $0.359 | $3.73 / $0.196 | $3.96 / $0.198 |

The fitted model prices per million tokens were $4.00 for cache writes, $0.10 for reads and $10.00 for output. Total tokens equal new input plus output plus cache reads. The paired per-question cost ratio for the preset vs CLI was 0.96 with a 95% interval of 0.87 to 1.07. The observed total cost difference can vary across runs.

The six-tool preset saved 31,842 new input and output tokens and added 572,363 cache reads against `gh`. Cache reads represented 81.8% and 77.4% of all tokens respectively.

</details>

### December 12

The [original GitHub study](https://github.com/bgauryy/octocode/blob/accd47e5ce468196fbd76839461fcaac17a9b390/packages/octocode-benchmark/results/rounds/20.4.0-2026-12-12/GITHUB-30.md) used high effort. The comparison uses the morning's three columns. The evening judge compared the two v20 builds only.

<details>
<summary>High effort and default effort</summary>

| 30 GitHub questions, one pass | `gh` | v19 | v20 morning |
| --- | ---: | ---: | ---: |
| Quality, morning judge, three answers side by side | **9.73** | 9.60 | 9.60 |
| Questions with a false statement | 2 | **0** | 2 |
| Cost | **$1.91** | $3.30 | $2.22 |
| Tool calls (failed) | 204 | 169 | 152 (2) |
| Model calls | 155 | 149 | **131** |
| Seconds per question | 28 | 33 | 27 |

For the smaller run, see the [original comparison](https://github.com/bgauryy/octocode/blob/accd47e5ce468196fbd76839461fcaac17a9b390/packages/octocode-benchmark/results/rounds/20.4.0-2026-12-12/COMPARISON.md), ten questions at the host's default effort. The host was short of memory, so timing is approximate.

| 10 GitHub questions | **v20** (`github` preset, 6 tools) | v19 (4 GitHub tools) | `gh` CLI |
|---|---:|---:|---:|
| Answer quality (0–10) | 9.0 | 9.1 | 9.1 |
| Facts right / missing / wrong / unsupported (74, on 8 questions) | 63 / 9 / 1 / 1 | **66 / 7 / 1 / 0** | 64 / 9 / 1 / 0 |
| Cost | $0.46 | $0.56 | **$0.38** |
| Tool calls (failed) | 40 (2) | **39 (0)** | 46 (9) |
| Model calls | 40 | **36** | 49 |
| Session time, total | **182 s** | 186 s | 216 s |
| Reply characters | 66,165 | 125,427 | **48,747** |
| New input + output tokens | 75,300 | 96,507 | **60,245** |
| Total tokens, with cache re-reads | 651,636 | 783,652 | **372,959** |
| Thinking tokens | 739 | 1,169 | 785 |

</details>

### All 68 tasks

The [original comparison](https://github.com/bgauryy/octocode/blob/accd47e5ce468196fbd76839461fcaac17a9b390/packages/octocode-benchmark/results/rounds/20.4.0-2026-12-10/COMPARISON.md) covers all 68 tasks in section 5. Each session ran on the same host. GitHub response times can vary across sessions.

<details>
<summary>Local, GitHub and workflow totals</summary>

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

Total tokens including cache reads fell from 27,639,653 to 9,563,135, a 65% reduction. The cost reduction was 57%.

</details>

### Local code

See section 3 of the [December 10 comparison](#all-68-tasks). Of 53 failed calls in v19, 51 failed path validation.

<details>
<summary>Results for 30 local questions</summary>

| Metric | v19 (8 tools) | v20 (12 tools) | Change |
|---|---:|---:|---|
| Quality (0–10) / scored 10 | 9.87 / 26 | **10.00 / 30** | 30 / 30 tied |
| Facts on 13 keyed questions: right / missing / wrong | 42 / 1 / 0 | 42 / 1 / 0 | same |
| Tool calls (failed) | 271 (53: 51 `pathValidationFailed`) | **89 (0)** | 0.32× calls, no failure |
| Model calls | 226 | **98** | 0.44× |
| Session time: median / total | 35.2 s / 1,199 s | **13.5 s / 481 s** | 2.5× faster |
| Reply characters | 1,582,221 | **302,711** | 0.19× |
| New input + output | 1,029,840 | **279,546** | 0.28× (0.21–0.35) |
| Total tokens | 11,397,684 | **2,640,805** | 0.23× |
| Cost | $5.99 | **$1.69** | 0.29× (0.23–0.36), lower on 30 / 30 |

</details>

### Server measurements

See the [original server measurements](https://github.com/bgauryy/octocode/blob/accd47e5ce468196fbd76839461fcaac17a9b390/packages/octocode-benchmark/results/rounds/20.4.0-2026-12-10/EXECUTION.md). The test alternated Octocode 19.1.0 with 20.4.0+49f2e3c1 on an Apple M2 Pro running macOS 26.5.2 and Node 26.4.0. The comparison uses the installed server including its launcher. Values are medians of ten starts and three runs per call. Each first call followed a warm-up read. Peak memory sums the lifetime peaks of all processes in the server tree.

<details>
<summary>Startup, first calls and repeated calls</summary>

| | v19 | **v20, as installed** | v20, engine alone |
|---|---:|---:|---:|
| Startup: spawn to tool list | 599 ms | **106 ms** | 35 ms |
| CPU time to start, helpers included | 502 ms | **136 ms** | 80 ms |
| Memory at rest | 80.1 MB | **26.5 MB** | 11.0 MB |
| Processes at rest | 1 | 2 | 1 |
| Threads at rest | 20 | 14 | 7 |
| Short-lived helper processes at startup | 6 | 3 | 3 |
| CPU while idle | 0.02 ms/s | 0.22 ms/s | 0.22 ms/s |

**First calls**

| Call | Time, v19 → v20 | CPU time, v19 → v20 | Memory, v19 → v20 | Processes, v19 → v20 |
|---|---:|---:|---:|---:|
| `structureSearch` tree | 174 → **9 ms** | 171 → **19 ms** | 97 → **43 MB** | 1 → 2 |
| `localSearch` text in one crate | 739 → **21 ms** | 790 → **83 ms** | 104 → **56 MB** | 1 → 2 |
| `astSearch` pattern | 353 → **57 ms** | 1,563 → **244 ms** | 105 → **89 MB** | 1 → 2 |
| `localFetch` 120 lines | 34 → **2 ms** | 39 → **2 ms** | 83 → **39 MB** | 1 → 2 |
| `lspSearch` references, TypeScript | 1,620 → **624 ms** | 3,588 → **1,164 ms** | 737 → **206 MB** | **5 → 3** |
| `ghGetFileContent` 120 lines | 937 → **477 ms** | 245 → **21 ms** | 100 → **43 MB** | 1 → 2 |
| `ghSearchCode` in one repository | **799** → 1,646 ms | 223 → **45 ms** | 100 → **48 MB** | 1 → 2 |
| `artifactSearch` resolve on npm | 440 → **417 ms** | 229 → **26 ms** | 101 → **43 MB** | 1 → 2 |

**Repeated calls**

| Call | Time, v19 → v20 | CPU time, v19 → v20 |
|---|---:|---:|
| `structureSearch` tree | 15 → **3 ms** | 16 → **3 ms** |
| `localSearch` text in one crate | 573 → **12 ms** | 631 → **21 ms** |
| `astSearch` pattern | 202 → **17 ms** | 1,350 → **55 ms** |
| `localFetch` 120 lines | 47 → **3 ms** | 48 → **2 ms** |
| `lspSearch` references, TypeScript | 161 → **17 ms** | 372 → **29 ms** |
| `ghGetFileContent` 120 lines | 16 → **2 ms** | 17 → **2 ms** |
| `ghSearchCode` in one repository | 11 → **4 ms** | 14 → **3 ms** |
| `artifactSearch` resolve on npm | 12 → **2 ms** | 16 → **2 ms** |

</details>

### CPU instructions

See the [archived v20 measurements](https://github.com/bgauryy/octocode/blob/accd47e5ce468196fbd76839461fcaac17a9b390/docs/V20.md#cost-per-tool-call). Each entry shows the fewest CPU instructions executed in three alternating runs. M means million instructions. This separate test measures peak server memory differently from the whole-process measurements above. v20 used fewer instructions on 17 of 19 first calls and all 19 repeats.

<details>
<summary>First and repeated calls across 19 operations</summary>

| Flow (v20 tool · *v19 tool*) | First call, v19 → v20 | Repeat call, v19 → v20 |
|---|---|---|
| structureSearch tree, depth 2 · *localSearch tree* | 1,839M → 77M | 53M → 6.5M |
| structureSearch files · *localSearch files* | 1,834M → 72M | 142M → 13M |
| localSearch `fn ` in one crate · *localSearch text* | 6,811M → 351M | 4,808M → 49M |
| localSearch over a whole source tree, files view · *localSearch text, files view* | 6,055M → 6,492M | 3,802M → 236M |
| structureSearch match `Arc::new($X)` · *localSearch structural* | 10,122M → 1,531M | 8,206M → 146M |
| localFetch lines 1–120 · *localGetFileContent startLine/endLine* | 369M → 7.9M | 369M → 2.7M |
| localFetch matchString ±5 lines · *localGetFileContent matchString* | 43M → 19M | 37M → 2.4M |
| localFetch symbols outline · *localGetFileContent minify: symbols* | 169M → 18M | 84M → 2.7M |
| lspSearch documentSymbols, TypeScript · *lspGetSemantics documentSymbols* | 1,744M → 2,042M | 76M → 32M |
| lspSearch references, TypeScript · *lspGetSemantics references* | 29,950M → 5,109M | 1,621M → 79M |
| lspSearch callers, TypeScript · *lspGetSemantics callers* | 29,480M → 5,366M | 852M → 78M |
| ghSearchCode in one repository · *ghSearch code* | 1,973M → 67M | 33M → 4.8M |
| ghGetFileContent lines 1–120 · *ghGetFileContent* | 2,088M → 40M | 61M → 2.1M |
| ghStructure tree · *ghSearch tree* | 2,096M → 35M | 26M → 1.8M |
| ghSearchRepo, 10 by stars · *ghSearch repositories* | 2,162M → 68M | 119M → 8.1M |
| ghSearchHistory merged pull requests · *ghSearchHistory pullRequests* | 2,536M → 67M | 164M → 15M |
| ghGetHistoryItem one pull request · *ghGetHistoryItem pullRequest* | 2,074M → 59M | 51M → 3.3M |
| artifactSearch resolve an npm package · *npmSearch packageName* | 2,085M → 55M | 42M → 2.2M |
| artifactSearch search npm, 10 · *npmSearch keywords* | 2,245M → 128M | 151M → 17M |

The whole-tree test recorded a peak of 97 MB on v19 and 143 MB on v20. The first TypeScript document-symbol lookup included v20 starting its language server.

**Time, memory and reply length in the same experiment**

Times are in seconds rounded to two decimal places. Small positive durations can display as zero. Network response times affect GitHub and package calls.

| Flow | First call, v19 → v20 | Repeat call, v19 → v20 | Peak memory, v19 → v20 | Reply chars, v19 → v20 |
|---|---|---|---|---|
| structureSearch tree | 0.18 → 0.01 s | 0.01 → 0.00 s | 95 → 27 MB | 1,800 → 1,579 |
| structureSearch files | 0.17 → 0.01 s | 0.02 → 0.00 s | 95 → 28 MB | 3,609 → 7,571 |
| localSearch `fn ` | 0.74 → 0.01 s | 0.56 → 0.00 s | 112 → 41 MB | 8,013 → 6,121 |
| localSearch whole tree, files view | 0.28 → 0.15 s | 0.09 → 0.02 s | **97 → 143 MB** | 1,000 → 262 |
| structureSearch match | 0.35 → 0.05 s | 0.17 → 0.01 s | 118 → 77 MB | 8,044 → 5,081 |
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

The two versions used the same path or repository, pattern, row limit and 8,000-character page. LSP measurements include the language server. v19 used `typescript-language-server` with `tsserver` and installed type definitions on the first call. v20 used `tsgo`. Its first document-symbol lookup started the language server, increasing total instructions by 17%. The first whole-tree search used 7% more instructions and peak memory rose from 97 to 143 MB.

Initial network setup in v19 accounted for about two billion instructions. Initial GitHub code and repository searches were slower on v20 despite lower instruction counts. The records do not isolate the cause. Only operations available on both versions were compared.

</details>

### GitHub question ledger

See the [original question ledger](https://github.com/bgauryy/octocode/blob/accd47e5ce468196fbd76839461fcaac17a9b390/packages/octocode-benchmark/results/baselines/github30.md). Each cell shows the score, model calls, new input plus output tokens and model cost. The CLI scores in this ledger come from a three-way evaluation. Use the [head-to-head scores](#quality) for the direct comparison.

<details>
<summary>30 GitHub questions with model calls, tokens and costs</summary>

| Question | v20 `github` preset: score · calls · tokens · cost | v20 12 tools: score · calls · tokens · cost | `gh` CLI: score · calls · tokens · cost | v19: score · calls · tokens · cost |
|---|---|---|---|---|
| Next.js route-regex result | 10 · 4 · 6,774 · $0.0396 | 10 · 3 · 4,798 · $0.0313 | 10 · 3 · 8,195 · $0.0398 | 10 · 4 · 12,817 · $0.0737 |
| Repository discovery and bounded absence | 10 · 7 · 23,983 · $0.1284 | 9 · 9 · 22,217 · $0.1409 | 10 · 7 · 25,995 · $0.1384 | 9 · 7 · 25,179 · $0.1541 |
| Flask route history | 9 · 3 · 11,128 · $0.0622 | 9 · 3 · 10,422 · $0.0645 | 9 · 5 · 11,088 · $0.0685 | 9 · 4 · 21,058 · $0.1256 |
| Axios redirect implementation across repositories | 10 · 4 · 18,389 · $0.1025 | 10 · 4 · 20,442 · $0.1130 | 10 · 5 · 19,742 · $0.1079 | 10 · 6 · 40,734 · $0.2200 |
| Vue hydration diff review | 10 · 7 · 60,692 · $0.3200 | 9 · 7 · 67,005 · $0.3484 | 9 · 9 · 48,146 · $0.2741 | 10 · 8 · 58,444 · $0.3250 |
| Express router cross-repository trace | 10 · 5 · 17,362 · $0.0978 | 10 · 7 · 17,018 · $0.1125 | 10 · 10 · 22,522 · $0.1352 | 10 · 9 · 30,894 · $0.1914 |
| Zustand's Next.js integration contract | 10 · 5 · 12,473 · $0.0768 | 10 · 5 · 14,769 · $0.0928 | 10 · 7 · 10,784 · $0.0726 | 10 · 5 · 23,966 · $0.1408 |
| VS Code keybinding dispatch | 9 · 4 · 8,823 · $0.0512 | 9 · 4 · 9,459 · $0.0578 | 9 · 3 · 3,630 · $0.0247 | 8 · 5 · 15,521 · $0.0951 |
| Fastify lifecycle contract | 9 · 4 · 8,889 · $0.0539 | 9 · 4 · 10,753 · $0.0646 | 9 · 7 · 20,071 · $0.1072 | 9 · 5 · 19,192 · $0.1127 |
| Axios repository and Node entry chain | 10 · 5 · 12,218 · $0.0755 | 10 · 7 · 13,829 · $0.0960 | 8.5 · 4 · 10,573 · $0.0591 | 8.5 · 7 · 25,227 · $0.1534 |
| Esbuild JavaScript-to-Go service boundary | 10 · 4 · 19,760 · $0.1083 | 10 · 9 · 35,571 · $0.2113 | 10 · 7 · 34,843 · $0.1873 | 10 · 6 · 48,536 · $0.2565 |
| Stream and EventEmitter wiring | 10 · 3 · 9,364 · $0.0555 | 10 · 3 · 8,566 · $0.0569 | 10 · 4 · 9,350 · $0.0637 | 10 · 7 · 19,096 · $0.1267 |
| Redis security issue and fix PR | 10 · 4 · 14,134 · $0.0768 | 10 · 4 · 16,028 · $0.0889 | 10 · 7 · 15,612 · $0.0844 | 10 · 7 · 29,226 · $0.1664 |
| Vitest's dependency on Vite | 9 · 2 · 5,402 · $0.0297 | 10 · 2 · 5,336 · $0.0306 | 9 · 4 · 5,275 · $0.0310 | 9 · 3 · 9,623 · $0.0565 |
| Hono JSX array component PR | 9 · 4 · 15,930 · $0.0853 | 9 · 4 · 16,186 · $0.0905 | 9 · 5 · 18,771 · $0.1020 | 9 · 7 · 28,705 · $0.1673 |
| ESLint parser dependency chain | 10 · 4 · 9,924 · $0.0558 | 10 · 4 · 8,824 · $0.0579 | 10 · 4 · 6,762 · $0.0426 | 10 · 4 · 17,681 · $0.0981 |
| Next.js fetch request memoization | 10 · 5 · 20,952 · $0.1204 | 10 · 5 · 16,878 · $0.1089 | 10 · 5 · 17,015 · $0.0997 | 10 · 7 · 30,834 · $0.1899 |
| Vite dependency-section membership | 10 · 3 · 10,485 · $0.0616 | 10 · 3 · 17,064 · $0.0955 | 9 · 4 · 6,326 · $0.0420 | 9 · 5 · 29,568 · $0.1685 |
| Node child-process async and sync paths | 9 · 6 · 32,036 · $0.1719 | 9 · 5 · 30,405 · $0.1706 | 9 · 6 · 28,450 · $0.1499 | 9 · 8 · 46,792 · $0.2695 |
| Actions toolkit exec output path | 10 · 4 · 18,601 · $0.1055 | 10 · 5 · 18,694 · $0.1146 | 10 · 4 · 17,657 · $0.0925 | 10 · 7 · 44,518 · $0.2555 |
| LangChain createAgent flow and graph | 10 · 6 · 41,453 · $0.2202 | 10 · 8 · 29,952 · $0.1944 | 10 · 7 · 38,520 · $0.2085 | 10 · 9 · 63,489 · $0.3571 |
| Axios release-range compare | 9 · 4 · 14,251 · $0.0827 | 10 · 4 · 18,597 · $0.1069 | 10 · 4 · 17,605 · $0.0932 | 9 · 4 · 22,797 · $0.1248 |
| Linux write() syscall to VFS dispatch flow | 10 · 3 · 12,190 · $0.0791 | 10 · 4 · 16,604 · $0.1055 | 10 · 5 · 21,615 · $0.1328 | 10 · 5 · 40,247 · $0.2274 |
| Axios code affected by buildFullPath | 10 · 3 · 14,655 · $0.0860 | 9 · 5 · 20,109 · $0.1276 | 10 · 10 · 27,093 · $0.1722 | 10 · 5 · 24,502 · $0.1468 |
| Axios PR selected-patch and review thread | 9 · 7 · 21,908 · $0.1293 | 10 · 7 · 21,301 · $0.1342 | 10 · 5 · 23,193 · $0.1299 | 10 · 5 · 27,563 · $0.1588 |
| Zustand documentation surface | 10 · 7 · 21,921 · $0.1254 | 9 · 7 · 19,807 · $0.1243 | 10 · 6 · 27,916 · $0.1411 | 10 · 7 · 38,970 · $0.2165 |
| React Query public API surface | 10 · 5 · 26,736 · $0.1637 | 10 · 7 · 25,518 · $0.1651 | 10 · 5 · 23,521 · $0.1554 | 10 · 5 · 46,852 · $0.2596 |
| Hermes agent memory management | 9 · 8 · 64,594 · $0.3426 | 9 · 10 · 76,401 · $0.4122 | 10 · 10 · 77,198 · $0.4074 | 9 · 11 · 104,491 · $0.5754 |
| MCP HTTP transport authorization flow | 10 · 5 · 38,819 · $0.1951 | 10 · 5 · 30,000 · $0.1609 | 10 · 4 · 30,149 · $0.1532 | 10 · 8 · 57,517 · $0.3244 |
| Chromium inter-process communication | 9 · 7 · 42,489 · $0.2286 | 10 · 7 · 51,883 · $0.2794 | 10 · 7 · 40,560 · $0.2137 | 9 · 8 · 68,529 · $0.3773 |
| **All 30** | **9.67 · 142 · 636,335 · $3.53** | 9.67 · 161 · 674,436 · $3.96 | 9.68 · 173 · 668,177 · $3.73 | 9.55 · 188 · 1,072,568 · $6.11 |

</details>

### Local question ledger

See the [original question ledger](https://github.com/bgauryy/octocode/blob/accd47e5ce468196fbd76839461fcaac17a9b390/packages/octocode-benchmark/results/baselines/local-core30.md). Each cell shows the score, model calls, failed tool calls, new input plus output tokens and model cost.

<details>
<summary>30 local questions with failed calls, tokens and costs</summary>

| Question | v20: score · calls · failed tool calls · tokens · cost | v19: score · calls · failed tool calls · tokens · cost |
|---|---|---|
| Tokio's free spawn_blocking function | 10 · 4 · 0 · 9,181 · $0.0559 | 10 · 5 · 1 · 17,996 · $0.1061 |
| Lodash chunk body | 10 · 4 · 0 · 5,694 · $0.0406 | 10 · 5 · 1 · 13,154 · $0.0838 |
| Prometheus chunk encoding directory | 10 · 3 · 0 · 5,128 · $0.0363 | 10 · 4 · 2 · 7,813 · $0.0571 |
| Redis listpack encoding constant | 10 · 3 · 0 · 7,126 · $0.0404 | 10 · 6 · 1 · 27,812 · $0.1507 |
| Cats Functor type class | 10 · 4 · 0 · 7,125 · $0.0456 | 9 · 5 · 1 · 11,679 · $0.0761 |
| Django get_random_string | 10 · 3 · 0 · 5,183 · $0.0328 | 10 · 5 · 1 · 14,621 · $0.0867 |
| Excalidraw isTextBindableContainer call sites | 10 · 3 · 0 · 7,545 · $0.0489 | 10 · 11 · 3 · 90,432 · $0.4825 |
| Prometheus NewRangeQuery callers | 10 · 3 · 0 · 9,660 · $0.0577 | 10 · 13 · 1 · 58,950 · $0.3555 |
| Tokio fs functions that skip asyncify | 10 · 5 · 0 · 22,943 · $0.1303 | 10 · 7 · 2 · 60,208 · $0.3210 |
| Django SuspiciousOperation subclasses | 10 · 2 · 0 · 6,821 · $0.0418 | 10 · 13 · 3 · 66,438 · $0.3939 |
| Django query.py outline | 10 · 2 · 0 · 6,043 · $0.0405 | 10 · 5 · 1 · 20,627 · $0.1218 |
| Excalidraw package dependency sections | 10 · 2 · 0 · 3,591 · $0.0238 | 10 · 6 · 2 · 25,802 · $0.1437 |
| Tokio backtrace dependency | 10 · 2 · 0 · 6,077 · $0.0340 | 10 · 7 · 1 · 40,788 · $0.2157 |
| Guava ForwardingCollection subclasses | 10 · 3 · 0 · 8,539 · $0.0549 | 10 · 6 · 1 · 24,165 · $0.1481 |
| Redis setGenericCommand callers | 10 · 3 · 0 · 18,427 · $0.0947 | 9 · 9 · 2 · 35,829 · $0.2161 |
| Newtonsoft license headers behind a BOM | 10 · 3 · 0 · 4,231 · $0.0336 | 10 · 7 · 2 · 19,099 · $0.1253 |
| Checker declarations in an 8 MB fixture | 10 · 4 · 0 · 6,102 · $0.0480 | 10 · 5 · 2 · 18,197 · $0.1154 |
| LangChain v1 langgraph pin and lock | 10 · 2 · 0 · 1,238 · $0.0131 | 10 · 7 · 1 · 29,229 · $0.1657 |
| TypeScript assignability diagnostic codes | 10 · 2 · 0 · 4,493 · $0.0285 | 10 · 9 · 2 · 27,735 · $0.1755 |
| Histogram in Rust versus Go | 10 · 3 · 0 · 7,721 · $0.0451 | 10 · 6 · 2 · 14,491 · $0.0952 |
| Django non-ASCII static file | 10 · 3 · 0 · 8,905 · $0.0523 | 10 · 5 · 1 · 15,116 · $0.0952 |
| pkg/errors in Prometheus | 10 · 4 · 0 · 19,664 · $0.1149 | 10 · 11 · 4 · 80,960 · $0.4462 |
| Prometheus target relabeling function | 10 · 3 · 0 · 10,641 · $0.0604 | 10 · 4 · 1 · 13,806 · $0.0837 |
| TypeScript compiler pins across three repos | 10 · 3 · 0 · 7,804 · $0.0496 | 9 · 8 · 2 · 62,289 · $0.3272 |
| Kubelet eviction decisions | 10 · 4 · 0 · 20,646 · $0.1089 | 10 · 9 · 2 · 45,545 · $0.2660 |
| Sorted-set add option conflicts | 10 · 3 · 0 · 7,007 · $0.0420 | 10 · 8 · 2 · 40,660 · $0.2253 |
| Tokio work-stealing search | 10 · 5 · 0 · 16,756 · $0.0976 | 9 · 9 · 2 · 43,419 · $0.2590 |
| Django CSRF checks on HTTPS | 10 · 4 · 0 · 8,537 · $0.0573 | 10 · 7 · 2 · 23,110 · $0.1440 |
| Guava cache weight eviction | 10 · 6 · 0 · 19,754 · $0.1145 | 10 · 9 · 3 · 41,496 · $0.2473 |
| JSON lexer surrogate pairs | 10 · 3 · 0 · 6,964 · $0.0414 | 10 · 15 · 2 · 38,374 · $0.2627 |
| **All 30** | **10 · 98 · 0 · 279,546 · $1.69** | 9.87 · 226 · 53 · 1,029,840 · $5.99 |

</details>

### Earlier tool measurements

The earlier [tool checks](../packages/octocode-benchmark/CHECKS.md#every-tool-every-time) paired `20.4.0+71d8282c` with the saved v19.1.0 baseline. The [isolation study](../packages/octocode-benchmark/results/tool-efficiency/isolation-tools.md#all-16-tools) records its schema probes. The current tool results above use `20.4.0+9b50d904`.

<details>
<summary>Earlier startup sizes, tool definitions and workflow checks</summary>

| Preset | `v19.1.0` Tools | `v19.1.0` Surface (`o200k_base`) | `v20.4.0` Tools | `v20.4.0` Surface (`o200k_base`) |
| --- | ---: | ---: | ---: | ---: |
| Default startup (`GITHUB_TOKEN` only) | 9 | 84,357 B (`18,414` tok) | 7 | **17,124 B (`4,265` tok)** |
| `github` (`6` GitHub tools) | 8 | about 78.2 kB | 6 | **15,236 B (`3,806` tok)** |
| `local` (`4` local tools) | 3 | 32,202 B | 4 | **11,373 B (`2,796` tok)** |
| `local` + `clone` (`12` tools) | 10 | 86,358 B | 12 | **29,399 B (`7,308` tok)** |
| `full` (`13` tools, no `clasify` key) | 10 | 86,358 B | 13 | **31,949 B (`7,937` tok)** |
| `full` (`14` tools, w/ `clasify` key) | 10 | 127,406 B (incl. `localAnalyzeGraph`) | 14 | **36,811 B (`9,102` tok)** |

All eleven workflows passed. Timing observations came from different sessions. The definition size for v19’s combined `ghSearch` appears three times and `localSearch` appears twice. Count each shared definition once. The three dedicated GitHub definitions totaled 5,480 bytes against 6,165 bytes for `ghSearch`.

| v20 tool | v19 counterpart | Definition bytes, v19 → v20 | Text bytes, v19 → v20 | Earlier timing observations | Checks |
|---|---|---:|---:|---|---|
| `localSearch` | `localSearch` | 15,798 → 1,375 | 38,351 → 14,271 | Cold 1,575 → 1,120 ms. Warm v20 303 ms. | 14/14 plus R1–R3c |
| `localFetch` | `localGetFileContent` | 6,665 → 1,961 | 5,533 → 4,616 | Two reads 171 → 53 ms. Warm v20 12 ms. | 18/18 plus 52- and 40-page walks |
| `structureSearch` | `localSearch` (`tree`/`files`/`structural`) | 15,798 → 4,837 | 21,873 → 3,184 | Separate sweep 2,539 → 342 ms. Warm v20 45 ms. Coverage differed. | 18/18 plus 120- and 151-page walks |
| `lspSearch` | `lspGetSemantics` | 9,739 → 2,585 | 8,360 → 2,045 | Warm 139 → 89 ms. | 16/16 + 37 secret probes |
| `ghSearchRepo` | `ghSearch` (`repositories`) | 6,165 → 2,400 | 10,005 → 2,176 | Cold 4,062 → 1,608 ms. Startup 421 → 86 ms. | 14/14 plus 44/44 across 8 and 9 pages |
| `ghSearchCode` | `ghSearch` (`code`) | 6,165 → 1,622 | 4,831 → 1,108 | Cold 2,419 → 1,869 ms. Startup 657 → 80 ms. | 14/14 + `8+39=47` `testCode` |
| `ghStructure` | `ghSearch` (`tree`) | 6,165 → 1,458 | 47,773 → 2,722 | Cold 3,140 → 2,903 ms. Startup 1,213 → 269 ms. | 14/14 + `275/275` tags |
| `ghGetFileContent` | `ghGetFileContent` | 10,097 → 2,405 | 16,504 → 10,465 | Cold 2,473 → 2,033 ms. Startup 634 → 105 ms. | 16/16 + `1,022/1,022` rebuild |
| `ghSearchHistory` | `ghSearchHistory` | 8,053 → 3,668 | 10,024 → 1,748 | Cold 2,509 → 1,429 ms. | 16/16 + `14/14` SHA + `diff` `4/4` |
| `ghGetHistoryItem` | `ghGetHistoryItem` | 11,317 → 2,442 | 12,516 → 2,788 | Cold 3,204 → 2,319 ms. | 16/16 + `32/32` secret matrix |
| `ghCloneRepo` | `ghCloneRepo` | 2,001 → 1,027 | 17,214 → 5,793 | Cold 3,699 → 1,871 ms. Repeat 2,092 → 37 ms. | 16/16 + `16/16` secret matrix |

The `structureSearch` workflow covers the same four requests as the release comparison. The separate three-step sweep ended with 12,402 text bytes on v20 and just a 6,010-byte first page on v19. Its timing cannot establish a speedup for equal evidence. A separate `localFetch` check of one 500 KB line returned 20,893 bytes on v19 and 667 on v20.

| Workflows | v19 text B | Earlier v20 text B | Less text | v19 wire B | Earlier v20 wire B | Less wire |
|---|---:|---:|---:|---:|---:|---:|
| Local (4) | 74,117 | 24,116 | 67.5% | 142,075 | 28,279 | 80.1% |
| GitHub (7) | 118,867 | 26,800 | 77.5% | 225,479 | 30,477 | 86.5% |
| **All 11** | **192,984** | **50,916** | **73.6%** | **367,554** | **58,756** | **84.0%** |

**Findings from that audit**

- A fix to `localSearch` reduced a 4,000-hit search on a 2 MB line from 10,742 ms to 166 ms. These times compare v20 before and after the fix. A regression test bounds the scan by line length.
- `structureSearch` now suggests a file path for a `syntaxTree` request that omitted it. The earlier example used a directory.
- The audit recorded at least 165 masking probes across local search, file reads, language tools, history and cloning. It reported no exposed test secrets on v20. In the GitHub file fixture, v19 masked one of four secrets and v20 masked all four.

</details>

[Back to the comparison](#at-a-glance)

</details>

[Back to the benchmark](#octocode-v20-vs-v19-and-github-cli)

[sessions]: ../packages/octocode-benchmark/results/tool-efficiency/octo-carbon-3way-summary.csv
[questions]: ../packages/octocode-benchmark/results/tool-efficiency/octo-carbon-3way-questions.csv
[pairs]: ../packages/octocode-benchmark/results/tool-efficiency/octo-carbon-pairs.csv
[actions]: ../packages/octocode-benchmark/results/tool-efficiency/octo-carbon-actions.csv
[pairsummary]: ../packages/octocode-benchmark/results/tool-efficiency/octo-carbon-summary.csv
[v19judges]: ../packages/octocode-benchmark/results/tool-efficiency/octo-carbon-v19-reviews.csv
[ghjudges]: ../packages/octocode-benchmark/results/tool-efficiency/octo-carbon-reviews.csv
[ratings]: ../packages/octocode-benchmark/results/tool-efficiency/v20-release-tools.csv
[flows]: ../packages/octocode-benchmark/results/tool-efficiency/v20-release-workflows.csv
[protocol]: ../packages/octocode-benchmark/SKILL.md
[judge]: ../packages/octocode-benchmark/instructions/judge.md
[harness]: ../packages/octocode-benchmark/HARNESS.md#run-two-persistent-agents
