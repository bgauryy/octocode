# Octocode v20 vs v19 and GitHub CLI

**Octocode v20 used 13.1% fewer uncached input tokens than GitHub CLI** and 23.2% fewer than v19 across 30 questions. All three averaged **9.9/10** for answer quality at one decimal place. Without [Q26 on Zustand documentation](#model-tokens), v20 used **7.5% more** uncached input than GitHub CLI.

**Two GitHub file reads took 36.9% less time with v20 than with default GitHub CLI.** The separate cached CLI run was faster. Against v19, v20 was faster on all four repeat calls and used 50–75% less memory at the first reply. The first TypeScript reference lookup took longer.

<!-- local:comparison -->

| Measure | GitHub CLI | Octocode v20 | Change vs GitHub CLI |
|---|---:|---:|---:|
| Uncached input tokens | 779,779 | 677,607 | 13.1% fewer |
| Tool text delivered, bytes | 1,116,564 | 886,797 | 20.6% fewer |
| Tool calls | 156 | 169 | 8.3% more |
| Session time | 44m 22s | 44m 13s | 0.3% less |
| Two reads · elapsed ms | 732.3 | 462.2 | 36.9% less |
| Two reads · CPU ms | 132.5 | 101.2 | 23.6% less |
| Two reads · memory peak MB | 20.5 | 30.7 | 49.9% higher |

<!-- /local:comparison -->

The first four rows cover one session per setup. The last three show medians over 12 rounds of two reads of the same file. Changes in this table use GitHub CLI as the baseline. Scores and measurements show at most one decimal place. Comparisons and target checks use unrounded values.

[Quality](#answer-quality) · [Tokens](#model-tokens) · [Time](#session-time) · [Local tools](#local-tools-by-task) · [Workflows](#tool-workflows) · [GitHub reads](#github-read-times) · [Evidence](#evidence-and-methods) · [Release readiness](../packages/octocode-benchmark/results/release-20.4.0/README.md)

![Across 11 workflows v20 returned 58.1% fewer reply tokens than v19. In the separate agent study v20 used 677,607 uncached tokens and scored 9.9/10 in both comparisons.](benchmark-comparison.svg)

## Research sessions

**28 December 2026 · Optimized v20.4.0 candidate `e9d981b1d2e2` on macOS arm64.** The same agent used Gemini 4 Carbon at low reasoning effort with Octocode v20, Octocode 19.1.0 or GitHub CLI 2.96.0. Each setup ran once, answering the same 30 questions in order with its own conversation history.

### Answer quality

Gemini 4 Carbon and Neon reviewed anonymous answer pairs in opposite orders. Carbon also wrote the answers. The judges returned [120 valid reviews in 121 attempts](#reviews-of-the-new-sessions). Each panel scored the same v20 answers against a different baseline. All four means round to **9.9/10**.

| Baseline → v20 | Quality /10 | Depth /5 | Fully supported /30 |
|---|---:|---:|---:|
| v19 → v20 | 9.9 → 9.9 | 4.8 → 4.9 | 26 → 26 |
| GitHub CLI → v20 | 9.9 → 9.9 | 4.9 → 4.9 | 26 → 26 |

The judges preferred v20 on 3 of 30 questions (10%) and GitHub CLI on another 3 (10%). They agreed on 17 ties (56.7%) and split on 7 questions (23.3%). Full support required both judges to confirm every required claim.

### Model tokens

**Uncached input** is total input minus cache hits. Across 30 questions, v20 used 677,607 uncached tokens, compared with 882,840 for v19 and 779,779 for GitHub CLI. Provider charges were unavailable.

<details>
<summary>Uncached input by setup</summary>

<!-- chart:uncached -->

```text
Octocode v20      677,607  ███████████████▍
Octocode v19      882,840  ████████████████████
GitHub CLI        779,779  █████████████████▋
```

</details>

v20 used fewer uncached tokens with equal or higher quality on **13 of 30 questions against GitHub CLI (43.3%)** and **21 of 30 against v19 (70%)**.

**Q26 asked the agent to map the Zustand docs and identify middleware.** Both answers scored 10/10. v20 used 36,693 uncached tokens against GitHub CLI's 183,499, a difference of 146,806. Subtracting Q26 leaves 640,914 for v20 and 596,280 for GitHub CLI. Later turns still contain the earlier conversation history. [Compare all questions](#new-results-by-question)

<details>
<summary>Input, cache hits and output tokens</summary>

| Tokens | v19 | v20 | GitHub CLI |
|---|---:|---:|---:|
| Total input | 20,327,672 | 21,428,956 | 26,298,465 |
| Cached input | 19,444,832 | 20,751,349 | 25,518,686 |
| Output | 77,053 | 73,408 | 70,057 |

Median uncached input per question was 16,906 tokens for v20, 21,491 for v19 and 15,403 for GitHub CLI. Including cache hits, v20 processed 5.4% more input than v19. [Session totals](#latest-paid-comparison)

</details>

### Session time

v20 finished in **44 minutes 13 seconds**, nine seconds ahead of GitHub CLI. GitHub CLI had the shortest median turn (65.5 seconds vs 75.3 for v20). The sessions ran concurrently on a shared host and included model and network waits. A single run cannot establish a consistent speed advantage.

<details>
<summary>Session time by setup</summary>

<!-- chart:session -->

```text
Octocode v20      44m 13s  ███████████████████▋
Octocode v19      45m 03s  ████████████████████
GitHub CLI        44m 22s  ███████████████████▊
```

</details>

All 90 answers completed. Errors occurred on 5 of 169 tool calls for v20, 2 of 179 for v19 and 5 of 156 for GitHub CLI. v20 met the [quality target](#latest-paid-comparison) but exceeded all three budgets of 500,000 uncached input tokens, 28 minutes and 120 tool calls.

Compared with the [27 December session](../packages/octocode-benchmark/results/tool-efficiency/paid-906bf451b25a/octo-carbon-3way-summary.csv), v20 used 12.3% more uncached input (603,446 → 677,607 tokens) and finished about two minutes sooner. The prompts matched, but live repositories, provider caches and host load can vary between runs.

## Tool performance

These tests measure individual tasks and tool replies separately from the research sessions. All [14 MCP tools and two graph commands](#local-build-tool-ratings) passed their behavior checks on the same v20.4.0 host build.

**Release checks.** All eight platforms built and passed output verification. All 18 repository gates and full workspace verification passed with published Core 22.1.0. The Apple Silicon release binary (`a88ec80346e0`) passed [all 16 tool checks](../packages/octocode-benchmark/results/release-20.4.0/candidate-tools.csv) and [456 CLI and MCP comparisons](../packages/octocode-benchmark/results/release-20.4.0/candidate-contract.json). Its full CLI schema matched the measured binary (`e9d981b1d2e2`) apart from the executable path. The timings and answer scores apply to the measured binary. [Package checks and platform coverage](../packages/octocode-benchmark/results/release-20.4.0/README.md)

### Local tools by task

On the first call, v20 read 120 lines in **12.6 ms** versus 101.1 ms for v19. The first TypeScript reference lookup took 467.1 ms versus 369.9 ms on v19, then fell to 5.4 ms versus 25.5 ms on repeat. These medians exclude MCP startup.

![v20 used less memory at the first reply for all four tasks. Only the first TypeScript reference lookup took longer than v19.](benchmark-local.svg)

<details>
<summary>Local timings and memory in text</summary>

**Elapsed time in milliseconds · v19 → v20**

Medians cover 12 rounds per task, alternating which version ran first. Timings exclude MCP startup.

<!-- local:timing -->

| v20 tool and task | First call | Repeat |
|---|---:|---:|
| `localFetch` · 120 lines | 101.1 → 12.6 | 20.9 → 0.8 |
| `localSearch` · 100 files | 267.0 → 29.7 | 19.8 → 3.7 |
| `structureSearch` · directory tree | 448.7 → 28.2 | 12.1 → 1.7 |
| `lspSearch` · TypeScript references | 369.9 → 467.1 | 25.5 → 5.4 |

<!-- /local:timing -->

**Memory at the first reply** includes the server and its live child processes. All eight measurements use the same scale.

<!-- chart:footprint -->

```text
Read v19          93.7 MB  ████████████▎
Read v20          23.8 MB  ███▏
Search v19       108.8 MB  ██████████████▎
Search v20        41.4 MB  █████▍
Tree v19         107.7 MB  ██████████████▏
Tree v20          27.1 MB  ███▌
Refs v19         152.8 MB  ████████████████████
Refs v20          76.3 MB  ██████████
```

</details>

<details>
<summary>CPU time and repeat memory by tool, plus local workflow tokens</summary>

**v19 → v20.** The first search across 100 files took 88.9% less elapsed time and 69.4% less CPU time. CPU time sums work across cores. All four tasks used less CPU on both calls.

<!-- local:resources -->

| Tool | First CPU ms | Repeat CPU ms | Repeat MB |
|---|---:|---:|---:|
| `localFetch` | 103.6 → 23.5 | 27.2 → 2.1 | 94.1 → 24.9 |
| `localSearch` | 298.8 → 91.4 | 52.5 → 15.7 | 109.5 → 45.9 |
| `structureSearch` | 297.8 → 42.7 | 8.3 → 3.3 | 107.9 → 27.8 |
| `lspSearch` | 446.4 → 208.8 | 31.5 → 5.3 | 154.8 → 77.1 |

<!-- /local:resources -->

In the [four local workflows](#workflow-results), each version made 16 calls. v20 returned **36.0% fewer reply tokens** (15,730 → 10,060).

</details>

Both versions returned the same 120 lines, five text hits, 11 files and two directories, and 21 TypeScript reference locations including the declaration. [Fixtures and raw measurements](#local-tools)

### Tool workflows

Across [11 scripted workflows](#workflow-results), v20 returned **58.1% fewer reply tokens than v19** in 39 calls versus 42. These counts measure only tool replies with `o200k_base`. The research sessions above also counted prompts and conversation history.

![Reply tokens for all 11 workflows. The biggest reduction was ghStructure, from 11,170 to 970. Only structureSearch returned more tokens on v20.](benchmark-workflows.svg)

<details>
<summary>Workflow totals in text</summary>

<!-- chart:workflow -->

```text
Octocode v20       19,196  ████████▍
Octocode v19       45,851  ████████████████████
```

</details>

Ten workflows returned fewer tokens on v20. The Rust syntax search grew from 162 reply tokens to 1,886. The v20 replay confirmed function definitions, but the v19 records do not show which functions it found.

**Batch related reads.** Grouping five ranges into one request cut argument tokens from 327 to 119 and returned all nine missing lines, completing the 11-line request. [Read measurements](#tool-payload-tokens)

### GitHub read times

**Reading the same file twice took 462.2 ms on v20**, 62.4% less time than v19 and 36.9% less than default GitHub CLI. v20 used 23.6% less CPU time than default GitHub CLI but had a higher median memory peak (30.7 vs 20.5 MB). These 12-round medians include one startup per Octocode pair. v20 met its startup target but exceeded its CPU and memory budgets.

The separate `gh api --cache 1h` run took 350.0 ms, the lowest median. Its home directory, authentication and schedule also differed, so the result cannot isolate the effect of caching. [Full timing results](#local-build-check)

![Two GitHub reads took 462.2 ms on v20, 1,229.7 ms on v19, 732.3 ms on GitHub CLI and 350.0 ms in the separate cached control.](benchmark-reads.svg)

<details>
<summary>Elapsed time by setup</summary>

<!-- chart:reads -->

```text
Octocode v20     462.2 ms  ███████▌
Octocode v19   1,229.7 ms  ████████████████████
GitHub CLI       732.3 ms  ███████████▉
gh (cached)      350.0 ms  █████▊
```

</details>

[Reproduce the research study](../packages/octocode-benchmark/HARNESS.md#run-the-paid-comparison) · [Run local checks](../packages/octocode-benchmark/HARNESS.md#measure-a-local-development-build) · [Release readiness](../packages/octocode-benchmark/results/release-20.4.0/README.md)

## Evidence and methods

The two optimized v20 builds used different source revisions. Other workloads, including agent sessions, ran on the shared host. The [paired measurements](#paired-v20-timing) compare the installed builds as a whole. They cannot attribute a timing change to one edit.

<details>
<summary>28 December · Research sessions, all 30 questions and judge scores</summary>

<!-- paid-study -->
## Latest paid comparison

**90 answers and 120 reviews of anonymized answer pairs.** The Octocode agent ran Gemini 4 Carbon at low reasoning effort in three separate sessions, each with the same 30 questions. For uncached input, v20 used 23.2% less than v19 and 13.1% less than GitHub CLI. v20 finished fastest at 44m 13.3s. Each setup ran once. The sessions ran concurrently on a shared machine, alongside tool measurements and reviews. Network and model wait time count toward elapsed time.

| Session metric | Octocode 19.1.0 | Octocode 20.4.0 | GitHub CLI 2.96.0 |
|---|---:|---:|---:|
| Total input including cache | 20,327,672 | 21,428,956 | 26,298,465 |
| Uncached input | 882,840 | 677,607 | 779,779 |
| Uncached on the first request of each turn | 170,416 | 125,692 | 89,299 |
| Uncached on later requests | 712,424 | 551,915 | 690,480 |
| Cached input | 19,444,832 | 20,751,349 | 25,518,686 |
| Output tokens | 77,053 | 73,408 | 70,057 |
| Model requests | 167 | 183 | 186 |
| Tool calls | 179 | 169 | 156 |
| Tool text delivered, bytes | 1,529,311 | 886,797 | 1,116,564 |
| Calls with errors | 2 | 5 | 5 |
| Trimmed calls | 42 | 0 | 0 |
| Conversation compactions | 2 | 1 | 2 |
| Session time | 45m 02.8s | 44m 13.3s | 44m 22.3s |
| Median turn, s | 76.3 | 75.3 | 65.5 |
| 95th percentile turn, s | 179.4 | 220.8 | 160.6 |
| Median uncached input per question | 21,491 | 16,906 | 15,403 |

The two uncached subtotals split each turn at its first model request. The first request can include earlier conversation history. A call with an error can be followed by a successful retry. All 90 turns completed.

The v20 goals were at most 500,000 uncached input tokens, 28 minutes and 120 tool calls, with mean quality of at least 9.9 against GitHub CLI. v20 met 1 of these four goals.

### Quality and token savings by question

Each comparison covers all 30 questions. "Both" counts questions where v20 used strictly fewer uncached input tokens and earned an equal or higher mean quality score from the two judges. Scores measure correctness and completeness. Judges also recorded a separate preference.

| Baseline | Uncached tokens saved | Fewer tokens | Both | Largest saving (tokens) | Saving without that question |
|---|---:|---:|---:|---:|---:|
| v19 | 205,233 | 23 | 21 | Q27 (85,053) | 15.4% |
| GitHub CLI | 102,172 | 13 | 13 | Q26 (146,806) | -7.5% |

The final column removes the same question from both totals and recalculates the percentage. It shows how much the largest saving affected this run. Later turns still include earlier conversation history. The percentages describe token use, and provider charges are unavailable.

### Uncached input and conversation growth

The [request ledger](../packages/octocode-benchmark/results/tool-efficiency/paid/octo-carbon-request-usage.csv) compares each request with the previous request in the same session, including across questions. Growth starts from zero for the first request. A smaller input counts as zero growth.

| Session | Within growth | Beyond growth | Total uncached tokens |
|---|---:|---:|---:|
| v19 | 523,737 | 359,103 | 882,840 |
| v20 | 411,266 | 266,341 | 677,607 |
| GitHub CLI | 464,999 | 314,780 | 779,779 |

For example, if input grows by 200 tokens and 500 tokens are uncached, 200 count within growth and 300 beyond it. This splits the same uncached total shown above. A conversation can change or be compacted without growing. The counts alone cannot explain why tokens were uncached.

### Reviews of the new sessions

Gemini 4 Carbon and Gemini 4 Neon independently compared the same v20 answers against each baseline in reversed order. Scores are means out of ten. Wins and ties require agreement. A split means the judges differed. Carbon also wrote the answers.

| Baseline | Baseline score | v20 score | Baseline wins | v20 wins | Ties | Splits |
|---|---:|---:|---:|---:|---:|---:|
| v19 | 9.9 | 9.9 | 4 | 6 | 13 | 7 |
| GitHub CLI | 9.9 | 9.9 | 3 | 3 | 17 | 7 |

The [judging rubric](../packages/octocode-benchmark/instructions/judge.md) scores depth out of five for reasoning and evidence. "Supported" requires both judges to confirm that every required material claim was present and supported. Each panel reviewed the same v20 answers against a different baseline.

| Baseline | Baseline depth | v20 depth | Baseline supported | v20 supported |
|---|---:|---:|---:|---:|
| v19 | 4.8 | 4.9 | 26/30 | 26/30 |
| GitHub CLI | 4.9 | 4.9 | 26/30 | 26/30 |

The [review log](../packages/octocode-benchmark/results/tool-efficiency/paid/octo-carbon-panel-costs.csv) counts 121 attempts, including 1 unaccepted attempt. The 120 attempts with recorded usage consumed 712,641 uncached input tokens and 239,724 output tokens. Some attempts lack counters, so total judge usage is unknown. Judge usage is separate from the research totals.

### New results by question

All three sessions used the same ordered prompts from [the GitHub bank](https://github.com/bgauryy/octocode/tree/684c17db9cf8479e36c4b26095fb8b74ac34ac1e/packages/octocode-benchmark/questions/github), with [Q13 restricted to patch metadata](../packages/octocode-benchmark/results/tool-efficiency/paid/Q13.md). Compare the three arms within this run. The [issue](https://github.com/redis/redis/issues/15389) and [merged pull request](https://github.com/redis/redis/pull/15433) are the references for Q13. The [27 December study](../packages/octocode-benchmark/results/tool-efficiency/paid-906bf451b25a/study.json) used the same prompts on an earlier build. Live repositories and provider caches can change between runs. Each row shows uncached input with the lowest value in bold. Each arrow compares the baseline's mean quality score with v20's score on that panel. The last two columns give the judges' preference.

| ID | v19 | v20 | gh | Quality v19 → v20 | Quality gh → v20 | Pick vs v19 | Pick vs gh |
|---|---:|---:|---:|---:|---:|---|---|
| Q1 | 27,730 | **11,890** | 13,599 | 10 → 10 | 10 → 10 | tie | tie |
| Q2 | 36,563 | **14,808** | 16,474 | 10 → 10 | 10 → 10 | v19 | tie |
| Q3 | 15,247 | **9,073** | 12,888 | 10 → 10 | 10 → 10 | tie | gh |
| Q4 | 31,912 | **23,596** | 25,055 | 10 → 10 | 10 → 10 | v20 | tie |
| Q5 | 28,010 | **20,222** | 20,329 | 10 → 10 | 10 → 10 | tie | tie |
| Q6 | **23,604** | 25,115 | 24,859 | 9.5 → 10 | 10 → 10 | v20 | split |
| Q7 | 10,960 | 10,386 | **9,461** | 10 → 10 | 10 → 10 | tie | tie |
| Q8 | 16,569 | 20,287 | **14,988** | 10 → 10 | 10 → 10 | tie | tie |
| Q9 | 10,976 | 8,575 | **7,954** | 10 → 10 | 10 → 10 | split | tie |
| Q10 | 13,448 | 11,998 | **10,507** | 10 → 10 | 10 → 10 | split | tie |
| Q11 | **20,206** | 24,131 | 21,624 | 9 → 10 | 10 → 10 | v20 | v20 |
| Q12 | 10,339 | 10,208 | **7,795** | 10 → 10 | 10 → 10 | tie | tie |
| Q13 | 12,498 | 9,012 | **8,161** | 10 → 10 | 10 → 10 | split | tie |
| Q14 | 11,491 | **6,170** | 6,227 | 10 → 10 | 10 → 10 | split | tie |
| Q15 | 14,105 | **11,588** | 14,973 | 10 → 10 | 10 → 10 | tie | split |
| Q16 | 88,595 | **11,684** | 16,122 | 10 → 10 | 10 → 10 | v19 | tie |
| Q17 | 56,420 | **15,915** | 20,926 | 10 → 10 | 10 → 10 | tie | tie |
| Q18 | 9,353 | **6,742** | 6,811 | 9.5 → 9.5 | 9.5 → 9.5 | tie | split |
| Q19 | 29,295 | 32,654 | **24,411** | 10 → 10 | 10 → 10 | split | tie |
| Q20 | 17,000 | 23,370 | **13,693** | 10 → 10 | 10 → 10 | split | tie |
| Q21 | **34,852** | 122,052 | 38,615 | 10 → 10 | 10 → 10 | tie | tie |
| Q22 | 19,175 | 51,429 | **15,818** | 9.5 → 9.5 | 10 → 9.5 | tie | split |
| Q23 | 16,882 | 14,234 | **12,516** | 10 → 10 | 10 → 10 | tie | split |
| Q24 | 28,737 | 17,897 | **16,602** | 10 → 9 | 10 → 9 | v19 | gh |
| Q25 | 17,843 | **13,765** | 14,873 | 10 → 10 | 9.5 → 10 | tie | v20 |
| Q26 | 38,469 | **36,693** | 183,499 | 10 → 10 | 10 → 10 | split | split |
| Q27 | 104,087 | 19,034 | **12,669** | 9 → 9.5 | 9 → 10 | v20 | v20 |
| Q28 | 92,546 | **52,433** | 146,614 | 10 → 9.5 | 9.5 → 10 | v19 | split |
| Q29 | 23,152 | 22,172 | **21,675** | 10 → 10 | 10 → 10 | v20 | tie |
| Q30 | 22,776 | 20,474 | **20,041** | 10 → 10 | 10 → 10 | v20 | gh |

[Session totals](../packages/octocode-benchmark/results/tool-efficiency/paid/octo-carbon-3way-summary.csv) · [Tokens, seconds and scores](../packages/octocode-benchmark/results/tool-efficiency/paid/octo-carbon-3way-questions.csv) · [v19 reviews](../packages/octocode-benchmark/results/tool-efficiency/paid/octo-carbon-v19-reviews.csv) · [gh reviews](../packages/octocode-benchmark/results/tool-efficiency/paid/octo-carbon-reviews.csv) · [Build and question fingerprints](../packages/octocode-benchmark/results/tool-efficiency/paid/study.json) · [Procedure](../packages/octocode-benchmark/HARNESS.md#run-the-paid-comparison)
<!-- /paid-study -->

</details>

Earlier measurements are archived separately for the [debug build `43a275a0a8c0`](../packages/octocode-benchmark/results/tool-efficiency/local-43a275a0a8c0/run.json) and the [navigation build `ee6ce7e75558`](../packages/octocode-benchmark/results/tool-efficiency/navigation-ee6ce7e75558/README.md).

<details>
<summary>28 December · GitHub and local timings, grouped reads and all 16 tool ratings</summary>

<!-- local-benchmark -->
## Local build check

**2026-12-28 · 16/16 tools passed the local suite (20.4.0+9bcd0599, SHA-256 e9d981b1d2e2)** on macOS 26.5.2 (arm64). For two GitHub reads, v20 used 85.7% less CPU time than v19 and 23.6% less than GitHub CLI. These measurements cover tool execution. See [the model study](#latest-paid-comparison) for research costs and [production readiness](../packages/octocode-benchmark/results/release-20.4.0/README.md) for platform coverage.

| Setup | Startup ms | One read ms | Repeat ms | Two reads ms | CPU ms | Peak MB |
|---|---:|---:|---:|---:|---:|---:|
| v19.1.0 | 308.5 | 1225.1 | 4.1 | 1229.7 | 709.3 | 109.7 |
| v20.4.0 | 61.4 | 461.2 | 1.2 | 462.2 | 101.2 | 30.7 |
| GitHub CLI 2.96.0 | Included | 350.5 | 380.0 | 732.3 | 132.5 | 20.5 |

Medians cover 12 rounds per setup, with each launch order used twice. All 72 reads matched the [pinned license](https://github.com/BurntSushi/ripgrep/blob/e50df40a1967708b9781486b1c017e48040bceb0/LICENSE-MIT). Startup is counted once. The peak is the largest sum of process lifetime peaks observed at a response. Short-lived helpers can disappear between samples.

Against the v20 performance goals, startup met the 80 ms target, CPU exceeded the 90 ms target and peak exceeded the 25 MB target. These are engineering targets for this fixture.

The separate GitHub CLI cache control used a fresh cache and environment authentication for each pair. All 24 reads matched. Its two-read medians were 350.0 ms elapsed, 88.1 ms CPU and 21.3 MB peak memory.

| Local fixture | Call | Elapsed ms, v19 → v20 | CPU ms, v19 → v20 | Footprint MB, v19 → v20 |
|---|---|---:|---:|---:|
| Read 120 lines | first | 101.1 → 12.6 | 103.6 → 23.5 | 93.7 → 23.8 |
| Read 120 lines | repeat | 20.9 → 0.8 | 27.2 → 2.1 | 94.1 → 24.9 |
| Search 100 files | first | 267.0 → 29.7 | 298.8 → 91.4 | 108.8 → 41.4 |
| Search 100 files | repeat | 19.8 → 3.7 | 52.5 → 15.7 | 109.5 → 45.9 |

All 96 local calls matched the [100,000-line fixture](#local-speed-and-efficiency). Each workload alternated version order over 12 rounds. The table excludes startup and shows memory at the reply. Timings include contention on a shared host.

| Separate spans → grouped read | Calls | Input bytes | Reply bytes | Elapsed ms |
|---|---:|---:|---:|---:|
| CLI | 5 → 1 | 889 → 341 | 941 → 744 | 1,893.8 → 381 |
| MCP | 5 → 1 | 889 → 341 | 1,323 → 875 | 3.6 → 0.7 |

Both methods returned all nine missing lines. Two lines verified before timing completed the 11-line request. These are single observations, with separate reads first. CLI times include process launches. MCP uses one open session. [Fixture and byte counts](#optimization-checks)

The offline run passed 1,440 checks in 682 calls using 328 recorded responses. The live subset repeated 478 checks in 235 calls. All 48 extra malformed requests were rejected.

### Local build tool ratings

A pass requires every check in the tool's group and rejection of all malformed requests. Both graph tools share one check group. The overall total also includes cross-tool checks. Calls count valid and invalid scenarios from the behavior suite. The last column counts separate probes.

| Tool | Rating | Calls | Group checks passed | Invalid requests rejected |
|---|---|---:|---:|---:|
| localSearch | Pass | 56 | 41/41 | 3/3 |
| localFetch | Pass | 124 | 172/172 | 3/3 |
| structureSearch | Pass | 110 | 74/74 | 3/3 |
| lspSearch | Pass | 72 | 97/97 | 3/3 |
| clasify | Pass | 30 | 31/31 | 3/3 |
| graphBuild | Pass | 8 | 85/85 | 3/3 |
| graphQuery | Pass | 38 | 85/85 | 3/3 |
| ghSearchRepo | Pass | 12 | 33/33 | 3/3 |
| artifactSearch | Pass | 26 | 40/40 | 3/3 |
| ghSearchCode | Pass | 19 | 36/36 | 3/3 |
| ghStructure | Pass | 15 | 21/21 | 3/3 |
| ghGetHistoryItem | Pass | 39 | 70/70 | 3/3 |
| ghGetFileContent | Pass | 55 | 88/88 | 3/3 |
| ghSearchHistory | Pass | 25 | 50/50 | 3/3 |
| securityCheck | Pass | 49 | 84/84 | 3/3 |
| ghCloneRepo | Pass | 4 | 15/15 | 3/3 |

[Raw times](../packages/octocode-benchmark/results/tool-efficiency/local-build/performance.csv) · [Build hashes](../packages/octocode-benchmark/results/tool-efficiency/local-build/performance.json) · [Tool ratings](../packages/octocode-benchmark/results/tool-efficiency/local-build/tools.csv) · [Read grouping](../packages/octocode-benchmark/results/tool-efficiency/local-build/reads.json) · [Verification](../packages/octocode-benchmark/results/tool-efficiency/local-build/run.json) · [Rerun](../packages/octocode-benchmark/HARNESS.md#measure-a-local-development-build)
<!-- /local-benchmark -->

</details>

<details>
<summary>28 December · Test inputs, 11 workflows, token counts and excluded runs</summary>

## Local build provenance

The optimized macOS arm64 build came from `12abdc422d72` with local changes and the sibling Core checkout. The host, frozen and npm-installed executables all reported `20.4.0+9bcd0599` and matched [SHA-256 `e9d981b1d2e2`](../packages/octocode-benchmark/results/tool-efficiency/local-build/run.json). The benchmarks used Node 26.4.0, Octocode 19.1.0 and GitHub CLI 2.96.0.

[Three-way measurements](#local-build-check) · [Raw observations](../packages/octocode-benchmark/results/tool-efficiency/local-build/performance.csv) · [Manifest](../packages/octocode-benchmark/results/tool-efficiency/local-build/performance.json) · [Reproduce](../packages/octocode-benchmark/HARNESS.md#measure-a-local-development-build)

The [contract checks](../packages/octocode-benchmark/results/tool-efficiency/local-build/contract-checks.json) covered 101 examples, 93 schema selections, 630 valid inputs and 459 replies containing results. All 450 paired CLI and MCP comparisons matched. The two graph tools ran through the graph CLI.

**Excluded runs.** In the [first timing run](../packages/octocode-benchmark/results/tool-efficiency/local-build/rejected/performance.csv), macOS reported a lifetime memory peak below the sampled footprint in 13 of 264 observations. The same inconsistency affected 3 of 144 [additional local samples](../packages/octocode-benchmark/results/tool-efficiency/local-build/rejected/local-tools.csv), 4 of 216 [initial paired samples](../packages/octocode-benchmark/results/tool-efficiency/local-build/rejected/paired.csv) and 1 of 216 [confirmation samples](../packages/octocode-benchmark/results/tool-efficiency/local-build/rejected/confirmation/paired.csv). The revised sampler rereads only inconsistent counters. We repeated the full timing sequence. When diagnostic text appeared in a separate payload CSV, we moved diagnostics to stderr and repeated the complete suite again. The tables use one complete run.

## Local tools

[Chart and timings](#local-tools-by-task) · [File reads and text searches](../packages/octocode-benchmark/results/tool-efficiency/local-build/performance.csv) · [Trees and references](../packages/octocode-benchmark/results/tool-efficiency/local-build/local-tools.csv) · [Additional run manifest](../packages/octocode-benchmark/results/tool-efficiency/local-build/local-tools.json) · [Reproduction steps](../packages/octocode-benchmark/HARNESS.md#measure-a-local-development-build)

Each task used 12 rounds, alternating which version ran first. Every version started a fresh session, listed its tools, then made the same call twice. The first and repeat timings exclude discovery. CPU time covers work across cores. Memory is the physical footprint of the server and live descendants when the reply arrived, in decimal MB. A helper can start and stop between samples.

| v19 call | v20 call | Evidence checked on both calls |
|---|---|---|
| `localGetFileContent` | `localFetch` | Lines 1–120 of a 1,000-line file |
| `localSearch` text | `localSearch` | Five matches at line 500 across 100 files |
| `localSearch` tree | `structureSearch` | All 11 files and two directories, depth two |
| `lspGetSemantics` references | `lspSearch` | One declaration, ten imports and ten calls in a TypeScript project |

The [main run](../packages/octocode-benchmark/results/tool-efficiency/local-build/performance.json) covered reads and text searches. A [second run](../packages/octocode-benchmark/results/tool-efficiency/local-build/local-tools.json) on the same binaries covered trees and TypeScript references with language server 6.1.0. The [fixture](../packages/octocode-benchmark/scripts/local_tools.py) checks each path and reference location, including duplicates. The [large repository LSP tests](../packages/octocode-benchmark/results/lsp-latency/fleet.md) measured concurrent hovers on an earlier build.

## Workflow results

Both versions ran the workflows on 28 December. Each arrow runs from v19 to local v20. Counts include follow-ups. Ten workflows used fewer reply tokens on v20. The [81 MCP calls](../packages/octocode-benchmark/results/tool-efficiency/local-build/workflows.csv) exclude CLI diagnostics, discovery and deliberate pacing. The first three rows measure one pass each. LSP and GitHub use the repeat pass of the same session. Per-call times are single observations on a shared machine.

| Workflow | Calls | Argument tokens | Reply tokens | Text bytes | Wire bytes |
|---|---:|---:|---:|---:|---:|
| localSearch | 7 → 7 | 322 → 194 | 10,160 → 4,100 | 39,265 → 15,409 | 77,000 → 18,236 |
| localFetch | 2 → 2 | 75 → 62 | 1,445 → 1,412 | 5,533 → 4,758 | 11,741 → 5,152 |
| structureSearch | 3 → 3 | 129 → 104 | 1,891 → 3,800 | 5,993 → 12,615 | 11,868 → 13,481 |
| lspSearch | 4 → 4 | 164 → 174 | 2,234 → 748 | 8,366 → 2,329 | 16,012 → 2,858 |
| ghSearchRepo | 4 → 3 | 118 → 130 | 2,661 → 642 | 10,007 → 2,209 | 19,176 → 2,566 |
| ghSearchCode | 3 → 3 | 123 → 149 | 1,257 → 419 | 4,831 → 1,108 | 9,283 → 1,462 |
| ghStructure | 4 → 5 | 161 → 228 | 11,170 → 970 | 47,773 → 2,795 | 90,328 → 3,457 |
| ghGetFileContent | 4 → 3 | 221 → 168 | 4,674 → 3,516 | 16,506 → 10,465 | 31,771 → 11,391 |
| ghSearchHistory | 3 → 3 | 117 → 142 | 2,711 → 710 | 10,024 → 1,748 | 18,814 → 2,123 |
| ghGetHistoryItem | 3 → 3 | 131 → 127 | 3,024 → 885 | 12,516 → 2,788 | 23,005 → 3,248 |
| ghCloneRepo | 5 → 3 | 333 → 349 | 4,624 → 1,994 | 17,186 → 5,811 | 33,032 → 6,358 |
| Total | 42 → 39 | 1,894 → 1,827 | 45,851 → 19,196 | 178,000 → 62,035 | 342,030 → 70,332 |

The [v20 replay](../packages/octocode-benchmark/results/tool-efficiency/local-build/checks.json) passed 41 evidence checks and eight redaction probes. The replay confirmed that v20 found Rust function definitions. The v19 measurements do not identify which functions it found. The workflows used the interfaces available to each version. For repository structure, v20 materialized files and searched locally while v19 fetched two files.

The [behavior suite](../packages/octocode-benchmark/results/tool-efficiency/local-build/tools.csv) also covered the other five tools, including controlled classifier responses. GitHub CLI had no equivalent local workflow arm.

## Tool payload tokens

[Payload samples](../packages/octocode-benchmark/results/tool-efficiency/local-build/payloads.csv) use `gpt-tokenizer@4.1.2` with `o200k_base`. Each MCP call counts compact argument JSON and content text independently. The GitHub CLI sample counts the command and raw response. Discovery counts instructions and listed tools once. These counts exclude model prompts, caching, history and billing.

| Fixture | v19 | Local v20 | GitHub CLI |
|---|---:|---:|---:|
| GitHub discovery tokens | 18,425 | 4,197 | — |
| Local discovery tokens | 18,425 | 6,844 | — |
| Two GitHub replies | 702 | 598 | 448 |
| Two local file replies | 3,494 | 3,158 | — |
| Two local search replies | 1,798 | 276 | — |

Both optimized v20 builds produced the [same grouped request](../packages/octocode-benchmark/results/tool-efficiency/local-build/arguments.csv). Combining five reads cut argument tokens by 63.6% (327 → 119) and [MCP reply bytes](../packages/octocode-benchmark/results/tool-efficiency/local-build/reads.json) from 1,323 to 875. All nine outstanding lines arrived in one call.

[Static discovery counts](../packages/octocode-benchmark/results/tool-efficiency/local-build/discovery.json) measure the generated definitions and optional guides separately. The [navigation experiment](../packages/octocode-benchmark/results/tool-efficiency/local-build/navigation.json) measured compact JSON bytes for a search and its follow-up reads. With one declaration per file, opening two paths cost 728 bytes on short paths and 923 on nested paths. Simulated numbered selection cost 826 and 943 bytes respectively. The [warm replay](../packages/octocode-benchmark/results/tool-efficiency/local-build/warm.json) preserved the same byte counts across CLI and MCP.

</details>

<details>
<summary>Optimized candidate vs packaged v20 · Two paired runs</summary>

## Paired v20 timing

Both runs compared the [optimized candidate `e9d981b1d2e2`](../packages/octocode-benchmark/results/tool-efficiency/local-build/run.json) with the [optimized package `906bf451b25a`](../packages/octocode-benchmark/results/tool-efficiency/latest/run.json). The candidate took 1.3–2.3% longer for GitHub reads and 1.6–2.4% longer for local searches. Its median GitHub memory peak was 9.7–12.0% lower. Local read times changed direction between runs, from 0.3% longer to 10.6% shorter.

Each table uses 12 alternating pairs per workload. Total includes startup, first call and repeat. The last column counts paired rounds where local v20 was lower. Memory is decimal MB. The startup footprint pools 36 launches.

[Initial pairs](../packages/octocode-benchmark/results/tool-efficiency/local-build/paired.csv) · [Manifest](../packages/octocode-benchmark/results/tool-efficiency/local-build/paired.json)

| Workload | Metric | Packaged | Local | Change | Lower locally |
| --- | ---: | ---: | ---: | ---: | ---: |
| github | Startup ms | 60.4 | 59.8 | -1.0% | 8/12 |
| github | Total ms | 424.2 | 429.9 | +1.3% | 5/12 |
| github | CPU ms | 92.1 | 91.6 | -0.6% | 6/12 |
| github | Peak MB | 31.1 | 27.4 | -12.0% | 8/12 |
| read | Startup ms | 78.2 | 78.5 | +0.5% | 4/12 |
| read | Total ms | 90.9 | 91.2 | +0.3% | 5/12 |
| read | CPU ms | 98.5 | 97.9 | -0.6% | 5/12 |
| read | Peak MB | 25.0 | 24.9 | -0.6% | 8/12 |
| search | Startup ms | 78.4 | 79.0 | +0.7% | 7/12 |
| search | Total ms | 104.8 | 106.5 | +1.6% | 5/12 |
| search | CPU ms | 177.0 | 178.8 | +1.0% | 6/12 |
| search | Peak MB | 46.3 | 46.2 | -0.1% | 6/12 |

| Run | Startup footprint MB, packaged | Local | Lower locally |
| --- | ---: | ---: | ---: |
| local-build | 7.1 | 7.0 | 32/36 |

### Confirmation

[Second schedule](../packages/octocode-benchmark/results/tool-efficiency/local-build/confirmation/paired.csv) · [Manifest](../packages/octocode-benchmark/results/tool-efficiency/local-build/confirmation/paired.json)

| Workload | Metric | Packaged | Local | Change | Lower locally |
| --- | ---: | ---: | ---: | ---: | ---: |
| github | Startup ms | 62.3 | 63.7 | +2.1% | 6/12 |
| github | Total ms | 432.7 | 442.6 | +2.3% | 6/12 |
| github | CPU ms | 100.7 | 96.1 | -4.6% | 8/12 |
| github | Peak MB | 31.2 | 28.2 | -9.7% | 8/12 |
| read | Startup ms | 93.6 | 85.7 | -8.5% | 7/12 |
| read | Total ms | 110.6 | 98.9 | -10.6% | 7/12 |
| read | CPU ms | 107.0 | 102.9 | -3.9% | 5/12 |
| read | Peak MB | 25.1 | 25.2 | +0.5% | 5/12 |
| search | Startup ms | 84.7 | 84.1 | -0.7% | 4/12 |
| search | Total ms | 119.9 | 122.7 | +2.4% | 7/12 |
| search | CPU ms | 183.6 | 184.0 | +0.2% | 7/12 |
| search | Peak MB | 46.3 | 46.2 | -0.2% | 8/12 |

| Run | Startup footprint MB, packaged | Local | Lower locally |
| --- | ---: | ---: | ---: |
| confirmation | 7.1 | 7.0 | 30/36 |

</details>

<details>
<summary>27 December · Packaged performance, earlier v20 comparisons and release checks</summary>

<!-- release-benchmark -->
## Packaged release check

**2026-12-27 · 16/16 tools passed the packaged suite** on macOS 26.5.2 (arm64). For two GitHub reads, v20 used 85.5% less CPU time than v19 and 25.3% less than GitHub CLI. These measurements cover tool execution. See [the model study](#paid-results-compared-with-the-last-v20-build) for research costs and [production readiness](#production-readiness) for platform coverage.

| Setup | Startup ms | One read ms | Repeat ms | Two reads ms | CPU ms | Peak MB |
|---|---:|---:|---:|---:|---:|---:|
| v19.1.0 | 915.6 | 2009.2 | 11.0 | 2058.3 | 865.9 | 107.1 |
| v20.4.0 | 86.7 | 447.6 | 1.8 | 459.5 | 125.4 | 31.3 |
| GitHub CLI 2.96.0 | Included | 358.7 | 353.8 | 721.6 | 168.0 | 20.4 |

Medians cover 12 rounds per setup, with each launch order used twice. All 72 reads matched the [pinned license](https://github.com/BurntSushi/ripgrep/blob/e50df40a1967708b9781486b1c017e48040bceb0/LICENSE-MIT). Startup is counted once. The peak is the largest sum of process lifetime peaks observed at a response. Short-lived helpers can disappear between samples.

Against the v20 performance goals, startup exceeded the 80 ms target, CPU exceeded the 90 ms target and peak exceeded the 25 MB target. These are engineering targets for this fixture.

The separate GitHub CLI cache control used a fresh cache and environment authentication for each pair. All 24 reads matched. Its two-read medians were 372.4 ms elapsed, 114.4 ms CPU and 21.3 MB peak memory.

| Local fixture | Call | Elapsed ms, v19 → v20 | CPU ms, v19 → v20 | Footprint MB, v19 → v20 |
|---|---|---:|---:|---:|
| Read 120 lines | first | 156.8 → 17.8 | 129.5 → 26.6 | 93.0 → 20.9 |
| Read 120 lines | repeat | 54.2 → 1.2 | 34.3 → 2.8 | 93.2 → 22.0 |
| Search 100 files | first | 281.0 → 34.3 | 312.1 → 94.8 | 108.3 → 41.6 |
| Search 100 files | repeat | 21.0 → 4.5 | 54.0 → 15.9 | 109.1 → 45.6 |

All 96 local calls matched the [100,000-line fixture](#local-speed-and-efficiency). Each workload alternated version order over 12 rounds. The table excludes startup and shows memory at the reply. Timings include contention on a shared host.

| Separate spans → grouped read | Calls | Input bytes | Reply bytes | Elapsed ms |
|---|---:|---:|---:|---:|
| CLI | 5 → 1 | 889 → 341 | 941 → 744 | 2,012.5 → 379.4 |
| MCP | 5 → 1 | 889 → 341 | 1,323 → 875 | 7.9 → 3.1 |

Both methods returned all nine missing lines. Two lines verified before timing completed the 11-line request. These are single observations, with separate reads first. CLI times include process launches. MCP uses one open session. [Fixture and byte counts](#optimization-checks)

The offline run passed 1,339 checks in 652 calls using 328 recorded responses. The live subset repeated 426 checks in 201 calls. All 48 extra malformed requests were rejected.

### Packaged tool ratings

A pass requires every check in the tool's group and rejection of all malformed requests. Both graph tools share one check group. The overall total also includes cross-tool checks. Calls count valid and invalid scenarios from the behavior suite. The last column counts separate probes.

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

The [previous run](../packages/octocode-benchmark/results/tool-efficiency/swarm-54e41f1b498e/paid/study.json) and [current run](../packages/octocode-benchmark/results/tool-efficiency/paid-906bf451b25a/study.json) used the same question digest, model, agent and GitHub CLI version. Uncached input fell for v20 while elapsed time increased. v20 went from using more uncached tokens than GitHub CLI to using fewer. GitHub CLI overtook v20 on elapsed time. With one session per setup per run, these differences cannot be attributed to the code changes alone.

| Session | Previous uncached input | Current uncached input | Previous time | Current time |
|---|---:|---:|---:|---:|
| v19 | 1,249,104 | 1,098,809 | 46m 37s | 51m 20s |
| v20 | 764,073 | 603,446 | 36m 53s | 46m 11s |
| GitHub CLI | 607,949 | 866,920 | 37m 58s | 42m 29s |

[Previous totals](../packages/octocode-benchmark/results/tool-efficiency/swarm-54e41f1b498e/paid/octo-carbon-3way-summary.csv) · [Current totals](../packages/octocode-benchmark/results/tool-efficiency/paid-906bf451b25a/octo-carbon-3way-summary.csv)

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
| paired | 7.2 | 7.1 | 23/36 |
| confirmation | 7.2 | 7.1 | 29/36 |

Both builds report `20.4.0+9b50d904`. Their native SHA-256 prefixes are `54e41f1b498e` and `906bf451b25a` respectively. Each test alternated launch order for 12 rounds, opened a fresh session and made two calls. Totals include startup. The final column counts rounds in which the current build used less time or memory. Percentages use unrounded medians.

| Workload | Metric | Previous | Current | Change | Lower in |
|---|---|---:|---:|---:|---:|
| github | Startup ms | 66.6 | 64.0 | -4.0% | 8/12 |
| github | Total ms | 413.6 | 398.3 | -3.7% | 5/12 |
| github | CPU ms | 107.0 | 101.6 | -5.1% | 7/12 |
| github | Peak MB | 31.2 | 31.2 | +0.1% | 7/12 |
| read | Startup ms | 126.3 | 118.3 | -6.3% | 8/12 |
| read | Total ms | 149.1 | 137.2 | -8.0% | 8/12 |
| read | CPU ms | 115.4 | 123.5 | +7.0% | 7/12 |
| read | Peak MB | 25.1 | 24.4 | -3.1% | 6/12 |
| search | Startup ms | 147.2 | 147.2 | <0.1% lower | 5/12 |
| search | Total ms | 265.4 | 232.6 | -12.3% | 8/12 |
| search | CPU ms | 234.7 | 228.0 | -2.8% | 8/12 |
| search | Peak MB | 50.1 | 49.6 | -0.9% | 7/12 |

The [samples](../packages/octocode-benchmark/results/tool-efficiency/paired/performance.csv) and [manifest](../packages/octocode-benchmark/results/tool-efficiency/paired/performance.json) cover 48 GitHub reads and 96 local calls. The [previous measurements](../packages/octocode-benchmark/results/tool-efficiency/swarm-54e41f1b498e/latest/run.json) and [previous paid sessions](../packages/octocode-benchmark/results/tool-efficiency/swarm-54e41f1b498e/paid/octo-carbon-3way-summary.csv) remain available.

### Confirmation run

**Two GitHub reads took 33.9% less time and 19.2% less CPU time with v20 than with default GitHub CLI in the confirmation run.** GitHub CLI finished the first read sooner. It also used less peak memory. With caching enabled, GitHub CLI led on all three two-read metrics at 360.5 ms elapsed, 100.5 ms CPU and 21.7 MB peak.

| Setup | Startup ms | One read ms | Repeat ms | Two reads ms | CPU ms | Peak MB |
|---|---:|---:|---:|---:|---:|---:|
| v19 | 677.6 | 1692.8 | 7.0 | 1699.4 | 879.5 | 108.5 |
| v20 | 85.3 | 466.5 | 3.5 | 473.0 | 130.0 | 31.3 |
| gh | Included | 350.3 | 361.6 | 715.1 | 161.0 | 20.7 |

The [three-way repeat](../packages/octocode-benchmark/results/tool-efficiency/confirmation/performance.csv) verified 72 GitHub reads, 24 cached reads and 96 local calls. The [manifest](../packages/octocode-benchmark/results/tool-efficiency/confirmation/performance.json) identifies the same executables as the first run. One-minute [host load averages](../packages/octocode-benchmark/results/tool-efficiency/confirmation/load.csv) were 39.4 before this test, 54.8 before the paired test and 43.0 afterward. Other work was running on this 12-core Mac.

| Workload | Metric | Previous | Current | Change | Lower in |
|---|---|---:|---:|---:|---:|
| github | Startup ms | 92.0 | 99.8 | +8.5% | 5/12 |
| github | Total ms | 453.8 | 465.2 | +2.5% | 6/12 |
| github | CPU ms | 127.2 | 128.4 | +0.9% | 4/12 |
| github | Peak MB | 31.6 | 31.4 | -0.7% | 4/12 |
| read | Startup ms | 120.9 | 118.9 | -1.6% | 7/12 |
| read | Total ms | 149.5 | 144.1 | -3.6% | 5/12 |
| read | CPU ms | 125.7 | 127.9 | +1.7% | 6/12 |
| read | Peak MB | 23.6 | 23.4 | -0.9% | 7/12 |
| search | Startup ms | 126.7 | 126.8 | +0.1% | 6/12 |
| search | Total ms | 199.7 | 220.2 | +10.3% | 4/12 |
| search | CPU ms | 211.0 | 208.7 | -1.1% | 6/12 |
| search | Peak MB | 47.0 | 48.1 | +2.4% | 5/12 |

In the [paired repeat](../packages/octocode-benchmark/results/tool-efficiency/confirmation/paired.csv), GitHub elapsed time and CPU changed direction. There is no consistent GitHub speedup over the previous v20 build. Local reads took less time and used slightly less peak memory in both runs, but their median CPU time increased. Search CPU fell in both. The [repeat manifest](../packages/octocode-benchmark/results/tool-efficiency/confirmation/paired.json) covers 48 more GitHub reads and 96 local calls.

### What to improve next

Only the quality goal passed in the paid run. To reach the other three goals, v20 needs to save 103,446 uncached input tokens, 18 minutes 11 seconds and 33 tool calls. The [request ledger](../packages/octocode-benchmark/results/tool-efficiency/paid-906bf451b25a/octo-carbon-request-usage.csv) shows 234,906 uncached tokens beyond net conversation growth. Test history reuse with the same recorded tool responses before changing how evidence is returned. For the Mac runtime, profile the first GitHub read and the worker's peak memory separately. The repeat read already takes under 4 ms at the median.

## Production readiness

**These checks cover the 27 December package `906bf451b25a`.** See the [28 December candidate preflight](../packages/octocode-benchmark/results/release-20.4.0/README.md) for the latest Core and platform checks. This run covered macOS arm64 only. The installed 94.3 MB executable matched the paid and timed binary byte for byte. The launcher passed version, schema, local search, configuration and contract fingerprint checks against published Core 22.0.0. Preflight ran in an isolated copy with local Yarn overrides removed. Rust lint, the skills check and documentation verification passed. Nothing was published.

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
- A preliminary Rust `hover` check returned a diagnostic availability flag on only one interface. The complete offline suite passed with a private Cargo home for the fixture. A second run passed all 95 language-server checks. The failed run recorded one extra check because the harness adds a check when it detects a difference. The cause remains open.

These checks cover the frozen Mac package. Other sessions changed the CLI and language server after the build. The [earlier platform checks](../packages/octocode-benchmark/results/tool-efficiency/platforms/checks.csv), [development gates](../packages/octocode-benchmark/results/tool-efficiency/platforms/gates.csv) and [workspace results](../packages/octocode-benchmark/results/tool-efficiency/platforms/workspaces.csv) apply to the earlier build. They cannot establish readiness for this binary or for later checkout changes.

</details>

<details>
<summary>Historical results · Earlier builds, models and test conditions</summary>

## At a glance

**Historical baseline.** The remaining tables describe earlier builds unless explicitly marked current. See [the 28 December check](#local-build-check) for the current candidate. The first six rows cover [30 GitHub research questions](#paired-results). The last four cover [one file read twice](#speed-cpu-and-memory) on Apple Silicon, including startup. Bold marks the lowest value in each row. The CPU and memory figures apply only to the file test.

| Benchmark metric | Octocode 19.1.0 | Octocode 20.4.0 | GitHub CLI (`gh`) |
| --- | ---: | ---: | ---: |
| Uncached input tokens | 989,016 | **634,665** | 972,143 |
| Output tokens | 84,532 | **62,469** | 68,713 |
| Text received, bytes | 1,475,077 | **750,195** | 1,003,379 |
| Tool calls | 177 | 162 | **125** |
| Calls trimmed by the host | 31 | **0** | 60 |
| Session time | 44m 53s | 33m 35s | **32m 35s** |
| One read, ms | 1,263.1 | 518.1 | **298.3** |
| Two reads, ms | 1,267.3 | **523.6** | 594.4 |
| CPU for two reads, ms | 666.8 | **117.2** | 125.1 |
| Peak memory for two reads, MB | 104.7 | 33.8 | **20.7** |

- **v20 vs v19** · The agent used 35.8% fewer uncached tokens and finished 11 min 19 s sooner. In the two-read test v20 used 82.4% less CPU time and 67.8% less peak memory.
- **v20 vs GitHub CLI** · The agent used 34.7% fewer uncached tokens and finished 60 s later. Default `gh` was quickest for one file read. For two identical reads, v20 finished ahead of default `gh`. The separate `gh api --cache 1h` test had a median of 419.1 ms for both reads.
- **Release checks** · All 16 tools passed their tested cases. Across 11 workflows, v20 returned 73.7% fewer text bytes and 84.1% fewer bytes in complete replies than v19.

> [!IMPORTANT]
> **Two questions explain the net token savings over `gh`.** On Q15 and Q21, v20 saved 359,789 uncached tokens. Across the other 28 questions it used 22,311 more. Both judges called each comparison a tie. [Question data][questions] · [Judge scores][ghjudges]

| What do you want to compare? | Results |
|---|---|
| Agent sessions | [Tokens and time](#paired-results) · [Reviews](#reviews-of-anonymized-answers) · [All 30 questions](#all-30-questions) |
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

Uncached input equals all input minus cache reads. The provider reused 95.3% of input for v19, 96.6% for v20 and 95.3% for `gh`. Delivered text counts bytes after the host trimmed replies. The shell and MCP had different output limits. Token savings alone cannot establish a dollar cost.

[Session counters][sessions] · [Per-question input and text][questions] · [Paired differences][pairs]

### 2. Time and reliability

| Metric | v19 | v20 | `gh` | vs v19 | vs `gh` |
| --- | ---: | ---: | ---: | ---: | ---: |
| Session, seconds | 2,693.2 | 2,014.6 | 1,954.9 | −25.2% | +3.1% |
| Median question, seconds | 68.1 | 57.4 | 51.6 | −15.7% | +11.2% |
| 95th percentile, seconds | 147.3 | 167.3 | 186.1 | +13.6% | −10.1% |
| Slowest question, seconds | 368.9 | 173.3 | 257.0 | −53.0% | −32.6% |
| Model requests | 174 | 173 | 155 | −0.6% | +11.6% |
| Tool calls | 177 | 162 | 125 | −8.5% | +29.6% |

v20 finished sooner than v19 on **25 of 30** questions, though its 95th percentile was 20.1 seconds slower. Against `gh` it finished sooner on **12 of 30**. A tool call can batch several queries or shell commands.

| Reliability measure | v19 | v20 | `gh` |
|---|---:|---:|---:|
| Calls trimmed by the host | 31/177 | **0/162** | 60/125 |
| Recorded errors per call | 3/177 (1.7%) | 1/162 (0.6%) | 1/125 (0.8%) |
| Conversation compactions | 2 | 1 | 1 |
| Failed questions | 0 | 0 | 0 |

The [action log][actions] records zero retries for both v20 and `gh`. It flags two shell replies containing error text, separate from the recorded error count. There is no equivalent v19 action log in this set. [Timing and error counters][sessions] include startup once in session time.

## Reviews of anonymized answers

### 3. Quality and depth

Carbon and Neon each reviewed 30 anonymous answer pairs per comparison. The [rubric][judge] scores correctness and completeness out of 10 and reasoning and evidence out of 5. Each score below averages 60 judgments. The two panels scored v20 separately.

| Pair, v20 first | Quality out of 10 | Depth out of 5 | Fully supported out of 30 | v20 wins | Other wins | Ties | Split |
|---|---:|---:|---:|---:|---:|---:|---:|
| [v20 vs v19][v19judges] | 9.9 vs 9.9 | 4.8 vs 4.8 | 27 vs 27 | 5 | 4 | 12 | 9 |
| [v20 vs `gh`][ghjudges] | 9.9 vs 9.9 | 4.9 vs 4.9 | 28 vs 28 | 2 | 4 | 14 | 10 |

Both judges had to agree on a win, a tie or full support for an answer. A split means the judges gave different preferences. In both panels, v20 scored slightly higher on depth and slightly lower on quality before rounding. The differences disappear at one decimal place. Neither comparison produced a majority of wins for either side.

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

| Question | Opening tokens | Later tokens | Total tokens | Calls | Requests | Seconds | Verdict |
|---|---:|---:|---:|---:|---:|---:|---|
| Q23 · Linux | −58 | +87,894 | +87,836 | 0 | 0 | +6.0 | Tie |
| Q27 · React Query | +36,745 | +2,860 | +39,605 | +2 | +2 | +31.8 | `gh` |
| Q26 · Zustand | +92 | −69,274 | −69,182 | +1 | −1 | +52.1 | Split |
| Q6 · Express | +439 | +13,212 | +13,651 | +7 | +7 | +42.7 | Split |
| Q5 · Vue | −205 | +6,035 | +5,830 | +4 | +4 | +37.8 | Split |

Q23 and Q27 account for 127,441 of 164,409 extra tokens across all turns where v20 used more input. Inspect follow-up requests on Q23 and the context entering Q27. Check the read sequence on Q6 and Q5. Q26 illustrates why time needs its own measurement.

All 30 [paired rows][pairs] reconcile to the [session totals][sessions] for opening, later and total uncached input, output, calls, model requests and reply bytes. Verdicts agree with the [60 reviews of anonymized answers][ghjudges]. The [session comparison command](../packages/octocode-benchmark/HARNESS.md#compare-completed-sessions) checks individual request counters for future runs.

### 4. Input and verdicts by question

Numbers are uncached input tokens. **Bold** marks the lowest count in each row. The last two columns name the preferred answer in each comparison or report a tie or split. Topic labels follow the [GitHub question index](#github-question-ledger). Expand the tables below for the time, reply size and scores for each question. [Source data][questions]

| ID | Topic | v19 | v20 | `gh` | vs v19 | vs `gh` |
| --- | --- | ---: | ---: | ---: | --- | --- |
| Q1 | Next.js route regular expression | 29,200 | **12,748** | 13,775 | tie | tie |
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
| Q1 | 47.5 | 24.0 | 26.3 | 32,455 | 9,169 | 17,386 |
| Q2 | 102.2 | 61.6 | 58.9 | 57,602 | 23,435 | 16,536 |
| Q3 | 46.1 | 37.9 | 53.9 | 16,466 | 13,792 | 13,032 |
| Q4 | 85.8 | 62.2 | 76.1 | 91,924 | 30,783 | 43,446 |
| Q5 | 141.6 | 120.0 | 82.2 | 87,670 | 55,972 | 55,503 |
| Q6 | 82.2 | 98.5 | 55.8 | 63,953 | 33,366 | 35,051 |
| Q7 | 39.7 | 28.8 | 35.6 | 14,971 | 9,334 | 10,486 |
| Q8 | 51.1 | 44.9 | 41.9 | 30,262 | 22,466 | 28,119 |
| Q9 | 38.4 | 26.6 | 44.2 | 25,388 | 9,903 | 14,238 |
| Q10 | 39.0 | 40.6 | 38.0 | 29,967 | 12,621 | 10,000 |
| Q11 | 114.9 | 70.7 | 67.4 | 50,098 | 25,987 | 43,748 |
| Q12 | 57.2 | 40.8 | 25.6 | 21,408 | 9,888 | 11,762 |
| Q13 | 43.3 | 43.7 | 45.7 | 27,911 | 18,012 | 13,678 |
| Q14 | 34.9 | 27.0 | 18.2 | 12,029 | 6,674 | 7,456 |
| Q15 | 54.3 | 54.3 | 47.3 | 30,682 | 12,417 | 26,322 |
| Q16 | 135.2 | 58.1 | 41.0 | 29,480 | 18,817 | 12,681 |
| Q17 | 66.2 | 50.8 | 52.5 | 27,190 | 15,517 | 22,754 |
| Q18 | 36.3 | 25.4 | 29.1 | 10,730 | 6,109 | 6,991 |
| Q19 | 79.6 | 106.3 | 77.5 | 47,148 | 31,905 | 40,715 |
| Q20 | 60.8 | 53.7 | 67.0 | 34,065 | 16,266 | 28,252 |
| Q21 | 147.3 | 117.5 | 186.1 | 112,092 | 68,779 | 73,820 |
| Q22 | 65.3 | 59.4 | 47.1 | 43,503 | 14,990 | 14,821 |
| Q23 | 70.0 | 56.8 | 50.8 | 23,574 | 9,494 | 11,791 |
| Q24 | 118.6 | 63.1 | 53.5 | 43,088 | 23,722 | 11,882 |
| Q25 | 61.4 | 44.4 | 47.5 | 23,987 | 14,613 | 31,558 |
| Q26 | 147.0 | 167.3 | 115.3 | 86,915 | 38,177 | 63,999 |
| Q27 | 94.8 | 79.0 | 47.2 | 42,300 | 23,068 | 15,992 |
| Q28 | 368.9 | 173.3 | 257.0 | 197,014 | 101,865 | 227,249 |
| Q29 | 125.1 | 84.7 | 79.2 | 74,289 | 34,195 | 45,978 |
| Q30 | 138.0 | 92.6 | 85.9 | 86,916 | 38,859 | 48,133 |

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
| `ghSearchRepo` | 1,459.8 | 5.4 |
| `ghSearchCode` | 1,853.9 | 7.4 |
| `ghStructure` | 2,799.7 | 10.0 |
| `ghGetFileContent` | 1,937.3 | 335.6 |
| `ghSearchHistory` | 1,181.8 | 10.1 |
| `ghGetHistoryItem` | 2,079.3 | 3.1 |
| `ghCloneRepo` | 1,905.7 | 48.5 |
| `localSearch` | 826.7 | 474.3 |
| `localFetch` | 25.6 | 2.9 |
| `structureSearch` | 137.3 | 12.3 |
| `lspSearch` | 748.7 | 29.0 |

One observation per pass cannot establish a speed ranking. The timings include follow-up calls.

- `localFetch` counts a symbol outline and one range read. An alternative block read was tested separately.
- `structureSearch` counts a tree, the five largest Rust files, module match counts and symbol locations. Excluding an unsupported graph request removed 4,028 bytes from v19 and 447 from the earlier v20 total.
- The GitHub tasks used repositories including `BurntSushi/ripgrep`, `colinhacks/zod` and `modelcontextprotocol/typescript-sdk`. Eight extra reads and searches kept repeated synthetic secrets masked.
- The [earlier tool measurements](#earlier-tool-measurements) use a separate v20 build and the same saved v19 results.

</details>

### 7. What changed in each tool

All **16 tools passed** on the macOS ARM64 release. The [tool map](V20.md#tool-map) describes the changes. Listing bytes measure each tool's definition in the full MCP catalog. The two graph tools use the graph CLI. [Release data][ratings] These counts include expected errors and cross-tool cases. They measure coverage of the tested behavior, separately from answer quality.

| v20 tool | Capability | Calls | Checks passed | Listing bytes |
| --- | --- | ---: | ---: | ---: |
| `ghSearchRepo` | Search repositories, list an owner's projects or look up one project. | 12 | 33/33 | 2,430 |
| `ghSearchCode` | Return matching lines with line numbers and a commit SHA. | 19 | 36/36 | 1,893 |
| `ghStructure` | Browse trees, branches, tags and language breakdowns. | 15 | 21/21 | 1,787 |
| `ghGetFileContent` | Read exact lines or a declaration at a chosen revision. | 55 | 88/88 | 2,451 |
| `ghSearchHistory` | Search workflow runs, alerts and commit diffs. | 25 | 50/50 | 3,778 |
| `ghGetHistoryItem` | Select pull request sections or open a failed job's log. | 39 | 70/70 | 2,470 |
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

Each setup read [ripgrep's MIT license](https://github.com/BurntSushi/ripgrep/blob/e50df40a1967708b9781486b1c017e48040bceb0/LICENSE-MIT) twice. Times are medians across 12 runs per setup. **One read** and **two reads** include startup. **Repeat** measures only the second request. Each `gh` command starts a new process.

| Setup | Startup, ms | One read, ms | Repeat, ms | Two reads, ms | CPU for two, ms | Peak for two, MB |
|---|---:|---:|---:|---:|---:|---:|
| v19.1.0 MCP | 359.3 | 1,263.1 | 4.2 | 1,267.3 | 666.8 | 104.7 |
| v20.4.0 MCP | 111.0 | 518.1 | 4.5 | 523.6 | 117.2 | 33.8 |
| `gh` 2.96.0 | Included | 298.3 | 294.4 | 594.4 | 125.1 | 20.7 |
| `gh` with `--cache 1h` | Included | 389.2 | 29.4 | 419.1 | 86.0 | 21.6 |

- **One read** · Default `gh` finished ahead of v20 in all 12 rounds. With the MCP server already initialized, v20's first request took 401.0 ms and v19's took 904.2 ms.
- **Two reads** · v20 finished ahead of default `gh` in 10 of 12 rounds. Its median elapsed time was 11.9% lower and CPU time was 6.3% lower. Its peak memory was 63.4% higher. Enabling the CLI cache in a separate control brought the CLI median total to 419.1 ms.
- **Repeats** · v20 used 64.5% less CPU time than v19 on the second request, though its median elapsed time was 0.3 ms longer. Each version finished first in six rounds. The network, service response and machine load can change the ranking.

<details>
<summary>All 12 runs of the two-read GitHub test</summary>

Each cell reports **elapsed ms / CPU ms / peak MB** for the two reads, including startup. The cached CLI control ran separately. The main tables use medians of unrounded values.

| Round | v19 | v20 | `gh` | `gh` cached |
| --- | ---: | ---: | ---: | ---: |
| 1 | 1,382.1 / 734.2 / 107.2 | 554.8 / 119.6 / 23.8 | 621.3 / 133.1 / 20.9 | 389.6 / 86.8 / 21.3 |
| 2 | 1,269.3 / 724.2 / 104.5 | 515.7 / 118.3 / 33.9 | 608.3 / 125.4 / 20.4 | 397.5 / 87.1 / 21.5 |
| 3 | 1,256.5 / 697.0 / 107.5 | 849.1 / 116.2 / 29.0 | 595.2 / 122.0 / 21.3 | 313.5 / 79.9 / 22.2 |
| 4 | 1,341.9 / 663.9 / 104.9 | 521.2 / 118.9 / 34.0 | 592.6 / 126.2 / 20.6 | 376.7 / 84.4 / 21.3 |
| 5 | 1,289.3 / 654.9 / 104.3 | 692.0 / 123.7 / 33.6 | 591.8 / 127.7 / 20.7 | 414.7 / 85.7 / 21.0 |
| 6 | 1,209.0 / 683.6 / 102.3 | 546.7 / 121.8 / 34.2 | 613.9 / 127.3 / 20.7 | 397.4 / 80.5 / 21.2 |
| 7 | 1,245.2 / 688.2 / 108.1 | 525.9 / 122.3 / 33.7 | 614.0 / 124.8 / 20.6 | 423.6 / 86.3 / 21.7 |
| 8 | 1,226.3 / 650.6 / 100.9 | 493.8 / 108.7 / 23.8 | 593.6 / 126.3 / 20.7 | 452.9 / 85.2 / 22.3 |
| 9 | 1,252.9 / 669.8 / 105.1 | 478.1 / 113.4 / 34.5 | 584.3 / 116.7 / 20.5 | 565.4 / 90.2 / 21.8 |
| 10 | 1,317.9 / 651.3 / 104.1 | 528.2 / 115.3 / 33.8 | 590.3 / 115.3 / 20.3 | 479.6 / 92.0 / 21.6 |
| 11 | 1,272.6 / 650.9 / 103.9 | 467.9 / 110.5 / 33.7 | 608.4 / 120.4 / 20.6 | 505.7 / 84.2 / 21.0 |
| 12 | 1,265.4 / 657.0 / 105.9 | 463.1 / 107.6 / 34.4 | 583.3 / 117.7 / 20.7 | 544.6 / 87.7 / 22.3 |

</details>

### MCP memory and CPU by phase

CPU time includes work across cores. It can exceed elapsed time. Memory here is the physical footprint at each response, in decimal MB. A CLI process exits after its reply, so it has no retained server footprint to compare.

| Phase | CPU ms, v19 → v20 | Less CPU time | Footprint MB, v19 → v20 |
|---|---:|---:|---:|
| Ready after tool listing | 382.7 → 75.1 | 80.4% | 81.9 → 6.9 |
| First GitHub read | 278.8 → 39.9 | 85.7% | 104.3 → 28.6 |
| Repeat GitHub read | 4.7 → 1.7 | 64.5% | 104.7 → 29.8 |

v20 had one process at tool listing and two after the first GitHub read. Its footprint rose from 6.9 MB to 29.8 MB by the second response. v19 stayed in one process and reached 104.7 MB. After the second read, v20's footprint was 71.5% smaller than v19's.

### Local speed and efficiency

The local tests used fresh MCP sessions and a generated 100,000-line text workspace. Both versions returned the requested 120 lines in order and all five expected matches and filenames. These times exclude startup. Each row compares v19 → v20.

| Task | Call | Elapsed ms | Less time | CPU ms | Less CPU time | Footprint MB |
|---|---|---:|---:|---:|---:|---:|
| Read 120 lines | First | 98.7 → 19.4 | 80.4% | 100.1 → 36.4 | 63.6% | 87.3 → 32.7 |
| Read 120 lines | Repeat | 20.0 → 1.6 | 92.0% | 26.1 → 4.1 | 84.5% | 88.3 → 34.4 |
| Search 100 files | First | 258.9 → 36.3 | 86.0% | 290.0 → 108.1 | 62.7% | 102.1 → 49.0 |
| Search 100 files | Repeat | 17.8 → 4.4 | 75.1% | 46.8 → 16.7 | 64.3% | 103.0 → 50.2 |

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

**Counters** · The harness timed launch through MCP discovery and each request through its reply with a monotonic clock. CLI timing covered process launch through stdout closure. CPU time uses macOS `proc_pid_rusage` user and system time, including reaped children, converted with `mach_timebase_info`. Each boundary includes live descendants. A single process can finish between samples. Memory at a response uses `ri_phys_footprint`. For peak memory, sum the observed processes' lifetime peaks at each boundary and take the maximum for each run. Peaks can occur at different times. For CLI, use the larger of the two commands' peaks. In five local samples, macOS reported a lifetime peak 16 KiB below the current footprint. The CSV preserves both readings. The local table uses only the footprint at the response. All GitHub samples passed the peak check.

Add elapsed and CPU times within each run before taking the median. Phase medians need not add to the total. The tests exclude shutdown and answer checking. They measure one small GitHub file and two local workloads on Apple Silicon. Large repositories, other operations and other platforms need separate measurements.

</details>

## Optimization checks

The earlier v20 optimization package [passed all 16 tool checks](../packages/octocode-benchmark/results/tool-efficiency/v20-optimization-tools.csv) on macOS ARM64. It passed 1,297 checks in 652 calls, covered 67 operations and 24 views and rejected all 48 malformed requests. Per-tool counts matched the [original release](#7-what-changed-in-each-tool). The updated full catalog includes a separate change to the `clasify` description. Its listing grew from 4,221 to 4,342 bytes. The other 13 MCP listing sizes were unchanged.

The initial [release checks](#reproduce-the-release-checks) ran on the updated executable identified below. The full run used 328 recorded provider answers. A live repeat of the provider subset passed 426 checks across 32 cases and 201 calls. Neither run had failed or unverified checks. The live cases overlap the full suite.

The earlier release review found schema drift and missing replay responses. See [production readiness](../packages/octocode-benchmark/results/release-20.4.0/README.md) for the current candidate and [the new paid sessions](#latest-paid-comparison) for the four model targets.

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

**Startup fell 25.6% and total CPU time fell 14.4%.** Both measurements were lower in every paired round. The updated build met the 80 ms startup goal. It missed the 90 ms CPU goal by 7.6 ms and the 25 MB observed peak goal by 8.2 MB. The original build also met the startup goal in this retest.

Each column gives the median of 12 fresh sessions on the same Apple Silicon host. The last column counts rounds where the updated build measured lower. Percentages use unrounded medians. The original package was measured again alongside the update, so these medians can differ from the earlier three-way study.

| Metric | Original v20 | Updated v20 | Change | Lower in |
|---|---:|---:|---:|---:|
| Startup, ms | 78.8 | 58.7 | −25.6% | 12/12 |
| Startup CPU, ms | 70.3 | 56.3 | −20.0% | 12/12 |
| Memory at discovery, MB | 6.9 | 6.6 | −3.9% | 12/12 |
| Total elapsed, ms | 439.2 | 404.6 | −7.9% | 9/12 |
| Total CPU, ms | 114.0 | 97.6 | −14.4% | 12/12 |
| Observed peak, MB | 33.8 | 33.2 | −1.9% | 8/12 |
| Repeat read, ms | 0.9 | 0.9 | −5.0% | 8/12 |

Use the [two-read procedure](#github-file-reads) with the packaged launcher on each side. Alternate which version starts first each round. For each session, initialize MCP, list tools, then read the same pinned license twice. Check the revision, 21-line total, line positions and complete nonblank content against GitHub. All 48 reads matched. The startup measurement ends at the listing. Totals include both calls and startup. Memory uses decimal MB and includes the warm worker when visible. Network and host load affect elapsed time.

In round 6 the updated build's first response had a reported lifetime peak 16 KiB below its current footprint. The CSV preserves both readings. The later peak for that run exceeded both figures, so using the largest observed footprint as a lower bound leaves the result unchanged.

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
| Estimated cost | $6.1 | **$3.5** | $3.7 |
| [12 Dec · 30 GitHub questions, high effort](#december-12) · tool calls | 169 | **152** | 204 |
| Mean seconds per question | 33 | **27** | 28 |
| Estimated cost | $3.3 | $2.2 | **$1.9** |

On 10 December the six-tool preset faced GitHub CLI 2.96.0. The [December 10 judge](#quality) required a two-point lead in both answer orders and recorded 30 ties. The Carbon panels above used two judges and counted their stated preferences.

In the December 10 comparison, v20 used 49% fewer tool calls and finished 4 min 54 s sooner than `gh`. The six-tool preset used 636,335 new input and output tokens against 668,177 for `gh`. More cache reads pushed total tokens to 3,491,591 against 2,951,070. [Pricing and cache counts](#github-research) explain why the estimated cost was still lower.

A [separate 68-task comparison](#all-68-tasks) used 12 v20 tools. Against v19, tool calls fell from 632 to 339, failed calls from 68 to 3, session time from 53m 44s to 37m 42s and estimated cost from $15.2 to $6.6. The test covered 30 GitHub questions, 30 local questions and eight workflows. Costs fell on 67 of 68 tasks, including [all 30 local questions](#local-code). All 68 comparisons tied under that run's scoring rule.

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

1. **Usage and timing** · Sum the [30 question rows][questions] by tool and compare with the [session totals][sessions]. Input and text totals match exactly. Summed question times differ from the recorded turn totals by at most 20 ms after rounding. Use session time for elapsed comparisons. Calculate percentage change as `100 × (v20 − baseline) / baseline`.
2. **Judging** · Group the [v19 reviews][v19judges] and [CLI reviews][ghjudges] by question. All 120 judgments reproduce the scores, support counts and verdicts. The two panels share the same v20 answers.
3. **Calls** · All 287 [action rows][actions] reconcile to the question bytes for v20 and `gh`. The [two-way summary][pairsummary] confirms both call totals. The log cannot independently verify the 306 individual CLI invocations reported inside 125 shell calls.
4. **Release** · Sum the [eleven workflow rows][flows] before calculating reductions. Count shared checks once. The [release instructions](#reproduce-the-release-checks) include the executable checksum and replay and live commands.

For a fresh study, follow the [harness][harness] and record the question revision, agent settings, executable hashes and `gh` version. The saved Carbon CSVs omit the exact executable builds and question revision. They support an arithmetic audit. Reproducing the original live responses or independently regrading factual accuracy requires the original session evidence.

## Reproduce the release checks

For the [27 December release check](#packaged-release-check), use the [package installation and refresh instructions](../packages/octocode-benchmark/HARNESS.md#refresh-the-release-benchmark). The refresh verifies the binary hash and updates only the measured section. The historical tables retain their original inputs.

### Earlier attempts

The [27 December run ledger](../packages/octocode-benchmark/results/tool-efficiency/v20-release-rechecks.csv) includes both failed repeats. The first lacked nine recorded provider responses. The CLI and MCP differed by a three-second retry warning for `pallets/click`. Both preserved the hit and context marks. The run failed verification and contributed no measurements. The separate `ghSearchCode` retest passed all 36 checks.

The second replay missed 21 provider requests and triggered GitHub retry protection. It recorded 134 failed checks and one unverified check. It also exposed a separate change to the Core descriptions of `clasify` fields `questions`, `maxRequests` and `source`. The packaged executable passed 166 of 167 surface checks against that revised workspace. The [development build](../packages/octocode-benchmark/results/tool-efficiency/v20-development-tools.csv) passed all 167, then all 1,297 checks and 48 malformed-input probes. Its `clasify` listing was 4,486 bytes, up from 4,342 in the package. These later runs are excluded from the packaged measurements.

Those two attempts stopped before updating the report. The subsequent packaged refresh for that build completed in one run. An earlier timing run stopped when a progress message referenced the old loop variable. That attempt produced no timing samples.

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

The tables below preserve earlier builds and experiments. Expand a section for the recorded values. The December 10 agent tests used a fresh session per question. The Carbon comparison above kept each session open for 30 questions. Pooling them mixes different cache and judging conditions.

[Dec 10 quality](#quality) · [GitHub](#github-research) · [Dec 12](#december-12) · [68 tasks](#all-68-tasks) · [Local](#local-code) · [Server](#server-measurements) · [CPU](#cpu-instructions) · [GitHub questions](#github-question-ledger) · [Local questions](#local-question-ledger)

The archive reports paired geometric means and 95% intervals in some tables. The main report calculates percentage changes from totals. Those two methods can give different values.

### Quality

The [original scorecard](https://github.com/bgauryy/octocode/blob/accd47e5ce468196fbd76839461fcaac17a9b390/packages/octocode-benchmark/results/rounds/20.4.0-2026-12-10/SCORECARD.md) reports the results below. The benchmark used Claude Code 2.1.341, runner `claude-sonnet-5-5` and judge `claude-opus-5-5`. The judge received anonymized answers in both orders. A win required a lead of at least two points both times on the same question.

<details>
<summary>Head-to-head scores and repeat run</summary>

| Comparison | Quality (0–10), head-to-head |
| --- | --- |
| 30 GitHub: v20 `github` preset vs `gh` CLI | 9.7 vs 9.8, 30 / 30 tied |
| All 68: v20 vs v19 | **9.9** vs 9.8, 68 / 68 tied |
| 30 GitHub, second run: v20 `github` preset vs the same `gh` answers | 9.7 vs 9.7, 30 / 30 tied |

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
| Cost in cents, total / per answer with every fact right | **353 / 17.7** | 611 / 35.9 | 373 / 19.6 | 396 / 19.8 |

The fitted model prices per million tokens were $4.0 for cache writes, $0.1 for reads and $10.0 for output. Total tokens equal new input plus output plus cache reads. The paired cost per question for the preset was 96% of the CLI cost, with a 95% interval of 87% to 107%. The observed total cost difference can vary across runs.

The six-tool preset saved 31,842 new input and output tokens and added 572,363 cache reads against `gh`. Cache reads represented 81.8% and 77.4% of all tokens respectively.

</details>

### December 12

The [original GitHub study](https://github.com/bgauryy/octocode/blob/accd47e5ce468196fbd76839461fcaac17a9b390/packages/octocode-benchmark/results/rounds/20.4.0-2026-12-12/GITHUB-30.md) used high effort. The comparison uses the morning's three columns. The evening judge compared the two v20 builds only.

<details>
<summary>High effort and default effort</summary>

| 30 GitHub questions, one pass | `gh` | v19 | v20 morning |
| --- | ---: | ---: | ---: |
| Quality, morning judge, three answers side by side | **9.7** | 9.6 | 9.6 |
| Questions with a false statement | 2 | **0** | 2 |
| Cost | **$1.9** | $3.3 | $2.2 |
| Tool calls (failed) | 204 | 169 | 152 (2) |
| Model calls | 155 | 149 | **131** |
| Seconds per question | 28 | 33 | 27 |

For the smaller run, see the [original comparison](https://github.com/bgauryy/octocode/blob/accd47e5ce468196fbd76839461fcaac17a9b390/packages/octocode-benchmark/results/rounds/20.4.0-2026-12-12/COMPARISON.md), ten questions at the host's default effort. The host was short of memory, so timing is approximate.

| 10 GitHub questions | **v20** (`github` preset, 6 tools) | v19 (4 GitHub tools) | `gh` CLI |
|---|---:|---:|---:|
| Answer quality (0–10) | 9.0 | 9.1 | 9.1 |
| Facts right / missing / wrong / unsupported (74, on 8 questions) | 63 / 9 / 1 / 1 | **66 / 7 / 1 / 0** | 64 / 9 / 1 / 0 |
| Cost | $0.5 | $0.6 | **$0.4** |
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
| Quality (0–10) / scored 10 | 9.8 / 54 | **9.9 / 59** | 68 / 68 tied |
| Facts on 43 keyed questions: right / missing / wrong / unsupported | 308 / 15 / 0 / 2 | 307 / 17 / 0 / 1 | — |
| Tool calls (failed) | 632 (68) | **339 (3)** | 0.5 (0.4–0.6) |
| Model calls | 511 | **301** | 0.6 (0.5–0.7) |
| Session time: median / total | 39.8 s / 3,224 s | **23.2 s / 2,262 s** | — |
| Reply characters | 4,040,816 | **1,460,447** | 0.3 (0.2–0.3) |
| New input + output | 2,613,665 | **1,119,232** | 0.4 (0.3–0.5) |
| Cache re-reads | 25,025,988 | **8,443,903** | 0.4 (0.3–0.4) |
| Cost | $15.2 | **$6.6** | 0.4 (0.4–0.5), lower on 67 / 68 |

Total tokens including cache reads fell from 27,639,653 to 9,563,135, a 65% reduction. The cost reduction was 57%.

</details>

### Local code

See section 3 of the [December 10 comparison](#all-68-tasks). Of 53 failed calls in v19, 51 failed path validation.

<details>
<summary>Results for 30 local questions</summary>

| Metric | v19 (8 tools) | v20 (12 tools) | Change |
|---|---:|---:|---|
| Quality (0–10) / scored 10 | 9.9 / 26 | **10.0 / 30** | 30 / 30 tied |
| Facts on 13 keyed questions: right / missing / wrong | 42 / 1 / 0 | 42 / 1 / 0 | same |
| Tool calls (failed) | 271 (53: 51 `pathValidationFailed`) | **89 (0)** | 0.3× calls, no failure |
| Model calls | 226 | **98** | 0.4× |
| Session time: median / total | 35.2 s / 1,199 s | **13.5 s / 481 s** | 2.5× faster |
| Reply characters | 1,582,221 | **302,711** | 0.2× |
| New input + output | 1,029,840 | **279,546** | 0.3× (0.2–0.4) |
| Total tokens | 11,397,684 | **2,640,805** | 0.2× |
| Cost | $6.0 | **$1.7** | 0.3× (0.2–0.4), lower on 30 / 30 |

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
| CPU while idle | 20 µs/s | 220 µs/s | 220 µs/s |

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

Times are in milliseconds, converted from seconds recorded to the nearest 10 ms. Values below 5 ms appear as <5 ms. Network response times affect GitHub and package calls.

| Flow | First call, v19 → v20 | Repeat call, v19 → v20 | Peak memory, v19 → v20 | Reply chars, v19 → v20 |
|---|---|---|---|---|
| structureSearch tree | 180 → 10 ms | 10 → <5 ms | 95 → 27 MB | 1,800 → 1,579 |
| structureSearch files | 170 → 10 ms | 20 → <5 ms | 95 → 28 MB | 3,609 → 7,571 |
| localSearch `fn ` | 740 → 10 ms | 560 → <5 ms | 112 → 41 MB | 8,013 → 6,121 |
| localSearch whole tree, files view | 280 → 150 ms | 90 → 20 ms | **97 → 143 MB** | 1,000 → 262 |
| structureSearch match | 350 → 50 ms | 170 → 10 ms | 118 → 77 MB | 8,044 → 5,081 |
| localFetch lines 1–120 | 30 → <5 ms | 40 → <5 ms | 79 → 24 MB | 5,215 → 4,497 |
| localFetch matchString | 10 → <5 ms | 10 → <5 ms | 79 → 24 MB | 949 → 776 |
| localFetch symbols | 20 → <5 ms | 10 → <5 ms | 81 → 24 MB | 2,157 → 1,939 |
| lspSearch documentSymbols | 160 → 60 ms | 10 → <5 ms | 92 → 27 MB | 3,222 → 914 |
| lspSearch references | 1530 → 670 ms | 80 → 10 ms | 98 → 68 MB | 3,207 → 1,797 |
| lspSearch callers | 1500 → 660 ms | 50 → 10 ms | 97 → 63 MB | 2,778 → 1,108 |
| ghSearchCode | **660 → 1700 ms** | <5 → <5 ms | 97 → 32 MB | 1,551 → 1,219 |
| ghGetFileContent | 1050 → 340 ms | 10 → <5 ms | 98 → 27 MB | 3,421 → 3,278 |
| ghStructure tree | 470 → 320 ms | <5 → <5 ms | 97 → 27 MB | 1,030 → 299 |
| ghSearchRepo | **1140 → 1610 ms** | 10 → <5 ms | 99 → 28 MB | 6,331 → 1,503 |
| ghSearchHistory | 1440 → 690 ms | 20 → <5 ms | 104 → 28 MB | 3,116 → 1,116 |
| ghGetHistoryItem | 630 → 400 ms | 10 → <5 ms | 99 → 28 MB | 3,309 → 545 |
| artifactSearch resolve | 360 → 290 ms | 10 → <5 ms | 99 → 27 MB | 781 → 222 |
| artifactSearch search | 430 → 250 ms | 20 → <5 ms | 105 → 31 MB | 6,846 → 1,662 |

The two versions used the same path or repository, pattern, row limit and 8,000-character page. LSP measurements include the language server. v19 used `typescript-language-server` with `tsserver` and installed type definitions on the first call. v20 used `tsgo`. Its first document-symbol lookup started the language server, increasing total instructions by 17%. The first whole-tree search used 7% more instructions and peak memory rose from 97 to 143 MB.

Initial network setup in v19 accounted for about two billion instructions. Initial GitHub code and repository searches were slower on v20 despite lower instruction counts. The records do not isolate the cause. Only operations available on both versions were compared.

</details>

### GitHub question ledger

See the [original question ledger](https://github.com/bgauryy/octocode/blob/accd47e5ce468196fbd76839461fcaac17a9b390/packages/octocode-benchmark/results/baselines/github30.md). Each cell shows the score, model calls, new input plus output tokens and model cost in US cents. The CLI scores in this ledger come from a three-way evaluation. Use the [head-to-head scores](#quality) for the direct comparison.

<details>
<summary>30 GitHub questions with model calls, tokens and costs</summary>

| Question | v20 `github` preset: score · calls · tokens · cost | v20 12 tools: score · calls · tokens · cost | `gh` CLI: score · calls · tokens · cost | v19: score · calls · tokens · cost |
|---|---|---|---|---|
| Next.js route-regex result | 10 · 4 · 6,774 · 4.0¢ | 10 · 3 · 4,798 · 3.1¢ | 10 · 3 · 8,195 · 4.0¢ | 10 · 4 · 12,817 · 7.4¢ |
| Repository discovery and bounded absence | 10 · 7 · 23,983 · 12.8¢ | 9 · 9 · 22,217 · 14.1¢ | 10 · 7 · 25,995 · 13.8¢ | 9 · 7 · 25,179 · 15.4¢ |
| Flask route history | 9 · 3 · 11,128 · 6.2¢ | 9 · 3 · 10,422 · 6.5¢ | 9 · 5 · 11,088 · 6.9¢ | 9 · 4 · 21,058 · 12.6¢ |
| Axios redirect implementation across repositories | 10 · 4 · 18,389 · 10.3¢ | 10 · 4 · 20,442 · 11.3¢ | 10 · 5 · 19,742 · 10.8¢ | 10 · 6 · 40,734 · 22.0¢ |
| Vue hydration diff review | 10 · 7 · 60,692 · 32.0¢ | 9 · 7 · 67,005 · 34.8¢ | 9 · 9 · 48,146 · 27.4¢ | 10 · 8 · 58,444 · 32.5¢ |
| Express router cross-repository trace | 10 · 5 · 17,362 · 9.8¢ | 10 · 7 · 17,018 · 11.3¢ | 10 · 10 · 22,522 · 13.5¢ | 10 · 9 · 30,894 · 19.1¢ |
| Zustand's Next.js integration contract | 10 · 5 · 12,473 · 7.7¢ | 10 · 5 · 14,769 · 9.3¢ | 10 · 7 · 10,784 · 7.3¢ | 10 · 5 · 23,966 · 14.1¢ |
| VS Code keybinding dispatch | 9 · 4 · 8,823 · 5.1¢ | 9 · 4 · 9,459 · 5.8¢ | 9 · 3 · 3,630 · 2.5¢ | 8 · 5 · 15,521 · 9.5¢ |
| Fastify lifecycle contract | 9 · 4 · 8,889 · 5.4¢ | 9 · 4 · 10,753 · 6.5¢ | 9 · 7 · 20,071 · 10.7¢ | 9 · 5 · 19,192 · 11.3¢ |
| Axios repository and Node entry chain | 10 · 5 · 12,218 · 7.6¢ | 10 · 7 · 13,829 · 9.6¢ | 8.5 · 4 · 10,573 · 5.9¢ | 8.5 · 7 · 25,227 · 15.3¢ |
| Esbuild JavaScript-to-Go service boundary | 10 · 4 · 19,760 · 10.8¢ | 10 · 9 · 35,571 · 21.1¢ | 10 · 7 · 34,843 · 18.7¢ | 10 · 6 · 48,536 · 25.7¢ |
| Stream and EventEmitter wiring | 10 · 3 · 9,364 · 5.6¢ | 10 · 3 · 8,566 · 5.7¢ | 10 · 4 · 9,350 · 6.4¢ | 10 · 7 · 19,096 · 12.7¢ |
| Redis security issue and fix PR | 10 · 4 · 14,134 · 7.7¢ | 10 · 4 · 16,028 · 8.9¢ | 10 · 7 · 15,612 · 8.4¢ | 10 · 7 · 29,226 · 16.6¢ |
| Vitest's dependency on Vite | 9 · 2 · 5,402 · 3.0¢ | 10 · 2 · 5,336 · 3.1¢ | 9 · 4 · 5,275 · 3.1¢ | 9 · 3 · 9,623 · 5.7¢ |
| Hono JSX array component PR | 9 · 4 · 15,930 · 8.5¢ | 9 · 4 · 16,186 · 9.1¢ | 9 · 5 · 18,771 · 10.2¢ | 9 · 7 · 28,705 · 16.7¢ |
| ESLint parser dependency chain | 10 · 4 · 9,924 · 5.6¢ | 10 · 4 · 8,824 · 5.8¢ | 10 · 4 · 6,762 · 4.3¢ | 10 · 4 · 17,681 · 9.8¢ |
| Next.js fetch request memoization | 10 · 5 · 20,952 · 12.0¢ | 10 · 5 · 16,878 · 10.9¢ | 10 · 5 · 17,015 · 10.0¢ | 10 · 7 · 30,834 · 19.0¢ |
| Vite dependency-section membership | 10 · 3 · 10,485 · 6.2¢ | 10 · 3 · 17,064 · 9.6¢ | 9 · 4 · 6,326 · 4.2¢ | 9 · 5 · 29,568 · 16.9¢ |
| Node child-process async and sync paths | 9 · 6 · 32,036 · 17.2¢ | 9 · 5 · 30,405 · 17.1¢ | 9 · 6 · 28,450 · 15.0¢ | 9 · 8 · 46,792 · 27.0¢ |
| Actions toolkit exec output path | 10 · 4 · 18,601 · 10.6¢ | 10 · 5 · 18,694 · 11.5¢ | 10 · 4 · 17,657 · 9.3¢ | 10 · 7 · 44,518 · 25.6¢ |
| LangChain createAgent flow and graph | 10 · 6 · 41,453 · 22.0¢ | 10 · 8 · 29,952 · 19.4¢ | 10 · 7 · 38,520 · 20.9¢ | 10 · 9 · 63,489 · 35.7¢ |
| Axios release-range compare | 9 · 4 · 14,251 · 8.3¢ | 10 · 4 · 18,597 · 10.7¢ | 10 · 4 · 17,605 · 9.3¢ | 9 · 4 · 22,797 · 12.5¢ |
| Linux write() syscall to VFS dispatch flow | 10 · 3 · 12,190 · 7.9¢ | 10 · 4 · 16,604 · 10.6¢ | 10 · 5 · 21,615 · 13.3¢ | 10 · 5 · 40,247 · 22.7¢ |
| Axios code affected by buildFullPath | 10 · 3 · 14,655 · 8.6¢ | 9 · 5 · 20,109 · 12.8¢ | 10 · 10 · 27,093 · 17.2¢ | 10 · 5 · 24,502 · 14.7¢ |
| Axios PR selected-patch and review thread | 9 · 7 · 21,908 · 12.9¢ | 10 · 7 · 21,301 · 13.4¢ | 10 · 5 · 23,193 · 13.0¢ | 10 · 5 · 27,563 · 15.9¢ |
| Zustand documentation surface | 10 · 7 · 21,921 · 12.5¢ | 9 · 7 · 19,807 · 12.4¢ | 10 · 6 · 27,916 · 14.1¢ | 10 · 7 · 38,970 · 21.7¢ |
| React Query public API surface | 10 · 5 · 26,736 · 16.4¢ | 10 · 7 · 25,518 · 16.5¢ | 10 · 5 · 23,521 · 15.5¢ | 10 · 5 · 46,852 · 26.0¢ |
| Hermes agent memory management | 9 · 8 · 64,594 · 34.3¢ | 9 · 10 · 76,401 · 41.2¢ | 10 · 10 · 77,198 · 40.7¢ | 9 · 11 · 104,491 · 57.5¢ |
| MCP HTTP transport authorization flow | 10 · 5 · 38,819 · 19.5¢ | 10 · 5 · 30,000 · 16.1¢ | 10 · 4 · 30,149 · 15.3¢ | 10 · 8 · 57,517 · 32.4¢ |
| Chromium inter-process communication | 9 · 7 · 42,489 · 22.9¢ | 10 · 7 · 51,883 · 27.9¢ | 10 · 7 · 40,560 · 21.4¢ | 9 · 8 · 68,529 · 37.7¢ |
| **All 30** | **9.7 · 142 · 636,335 · 353.0¢** | 9.7 · 161 · 674,436 · 396.0¢ | 9.7 · 173 · 668,177 · 373.0¢ | 9.6 · 188 · 1,072,568 · 611.0¢ |

</details>

### Local question ledger

See the [original question ledger](https://github.com/bgauryy/octocode/blob/accd47e5ce468196fbd76839461fcaac17a9b390/packages/octocode-benchmark/results/baselines/local-core30.md). Each cell shows the score, model calls, failed tool calls, new input plus output tokens and model cost in US cents.

<details>
<summary>30 local questions with failed calls, tokens and costs</summary>

| Question | v20: score · calls · failed tool calls · tokens · cost | v19: score · calls · failed tool calls · tokens · cost |
|---|---|---|
| Tokio's free spawn_blocking function | 10 · 4 · 0 · 9,181 · 5.6¢ | 10 · 5 · 1 · 17,996 · 10.6¢ |
| Lodash chunk body | 10 · 4 · 0 · 5,694 · 4.1¢ | 10 · 5 · 1 · 13,154 · 8.4¢ |
| Prometheus chunk encoding directory | 10 · 3 · 0 · 5,128 · 3.6¢ | 10 · 4 · 2 · 7,813 · 5.7¢ |
| Redis listpack encoding constant | 10 · 3 · 0 · 7,126 · 4.0¢ | 10 · 6 · 1 · 27,812 · 15.1¢ |
| Cats Functor type class | 10 · 4 · 0 · 7,125 · 4.6¢ | 9 · 5 · 1 · 11,679 · 7.6¢ |
| Django get_random_string | 10 · 3 · 0 · 5,183 · 3.3¢ | 10 · 5 · 1 · 14,621 · 8.7¢ |
| Excalidraw isTextBindableContainer call sites | 10 · 3 · 0 · 7,545 · 4.9¢ | 10 · 11 · 3 · 90,432 · 48.3¢ |
| Prometheus NewRangeQuery callers | 10 · 3 · 0 · 9,660 · 5.8¢ | 10 · 13 · 1 · 58,950 · 35.6¢ |
| Tokio fs functions that skip asyncify | 10 · 5 · 0 · 22,943 · 13.0¢ | 10 · 7 · 2 · 60,208 · 32.1¢ |
| Django SuspiciousOperation subclasses | 10 · 2 · 0 · 6,821 · 4.2¢ | 10 · 13 · 3 · 66,438 · 39.4¢ |
| Django query.py outline | 10 · 2 · 0 · 6,043 · 4.1¢ | 10 · 5 · 1 · 20,627 · 12.2¢ |
| Excalidraw package dependency sections | 10 · 2 · 0 · 3,591 · 2.4¢ | 10 · 6 · 2 · 25,802 · 14.4¢ |
| Tokio backtrace dependency | 10 · 2 · 0 · 6,077 · 3.4¢ | 10 · 7 · 1 · 40,788 · 21.6¢ |
| Guava ForwardingCollection subclasses | 10 · 3 · 0 · 8,539 · 5.5¢ | 10 · 6 · 1 · 24,165 · 14.8¢ |
| Redis setGenericCommand callers | 10 · 3 · 0 · 18,427 · 9.5¢ | 9 · 9 · 2 · 35,829 · 21.6¢ |
| Newtonsoft license headers behind a BOM | 10 · 3 · 0 · 4,231 · 3.4¢ | 10 · 7 · 2 · 19,099 · 12.5¢ |
| Checker declarations in an 8 MB fixture | 10 · 4 · 0 · 6,102 · 4.8¢ | 10 · 5 · 2 · 18,197 · 11.5¢ |
| LangChain v1 langgraph pin and lock | 10 · 2 · 0 · 1,238 · 1.3¢ | 10 · 7 · 1 · 29,229 · 16.6¢ |
| TypeScript assignability diagnostic codes | 10 · 2 · 0 · 4,493 · 2.9¢ | 10 · 9 · 2 · 27,735 · 17.6¢ |
| Histogram in Rust versus Go | 10 · 3 · 0 · 7,721 · 4.5¢ | 10 · 6 · 2 · 14,491 · 9.5¢ |
| Django non-ASCII static file | 10 · 3 · 0 · 8,905 · 5.2¢ | 10 · 5 · 1 · 15,116 · 9.5¢ |
| pkg/errors in Prometheus | 10 · 4 · 0 · 19,664 · 11.5¢ | 10 · 11 · 4 · 80,960 · 44.6¢ |
| Prometheus target relabeling function | 10 · 3 · 0 · 10,641 · 6.0¢ | 10 · 4 · 1 · 13,806 · 8.4¢ |
| TypeScript compiler pins across three repos | 10 · 3 · 0 · 7,804 · 5.0¢ | 9 · 8 · 2 · 62,289 · 32.7¢ |
| Kubelet eviction decisions | 10 · 4 · 0 · 20,646 · 10.9¢ | 10 · 9 · 2 · 45,545 · 26.6¢ |
| Sorted-set add option conflicts | 10 · 3 · 0 · 7,007 · 4.2¢ | 10 · 8 · 2 · 40,660 · 22.5¢ |
| Tokio work-stealing search | 10 · 5 · 0 · 16,756 · 9.8¢ | 9 · 9 · 2 · 43,419 · 25.9¢ |
| Django CSRF checks on HTTPS | 10 · 4 · 0 · 8,537 · 5.7¢ | 10 · 7 · 2 · 23,110 · 14.4¢ |
| Guava cache weight eviction | 10 · 6 · 0 · 19,754 · 11.5¢ | 10 · 9 · 3 · 41,496 · 24.7¢ |
| JSON lexer surrogate pairs | 10 · 3 · 0 · 6,964 · 4.1¢ | 10 · 15 · 2 · 38,374 · 26.3¢ |
| **All 30** | **10 · 98 · 0 · 279,546 · 169.0¢** | 9.9 · 226 · 53 · 1,029,840 · 599.0¢ |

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

All eleven workflows passed. Timing observations came from different sessions. The definition size for v19's combined `ghSearch` appears three times and `localSearch` appears twice. Count each shared definition once. The three dedicated GitHub definitions totaled 5,480 bytes against 6,165 bytes for `ghSearch`.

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

The `structureSearch` workflow covers the same four requests as the release comparison. The separate three-step sweep ended with 12,402 text bytes on v20 and only a 6,010-byte first page on v19. Its timing cannot establish a speedup for equal evidence. A separate `localFetch` check of one 500 KB line returned 20,893 bytes on v19 and 667 on v20.

| Workflows | v19 text B | Earlier v20 text B | Less text | v19 wire B | Earlier v20 wire B | Less wire |
|---|---:|---:|---:|---:|---:|---:|
| Local (4) | 74,117 | 24,116 | 67.5% | 142,075 | 28,279 | 80.1% |
| GitHub (7) | 118,867 | 26,800 | 77.5% | 225,479 | 30,477 | 86.5% |
| **All 11** | **192,984** | **50,916** | **73.6%** | **367,554** | **58,756** | **84.0%** |

**Findings from that audit**

- A fix to `localSearch` reduced a 4,000-hit search on a 2 MB line from 10,742 ms to 166 ms. These times compare v20 before and after the fix. A regression test bounds the scan by line length.
- `structureSearch` now suggests a path to a file for a `syntaxTree` request that omitted it. The earlier example used a directory.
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
