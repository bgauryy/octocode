# Octocode v20 tied GitHub CLI on all 30 questions with 49% fewer tool calls

On December 10, 2026, agents using Octocode v20's six-tool GitHub preset finished the same research tasks **4 minutes 54 seconds sooner** than agents using GitHub CLI (`gh`). Total model cost was **5% lower**. In a separate high-effort test on December 12, v20 still used fewer calls, but cost **16% more**.

Against Octocode v19, v20 started **5.7× faster**, used **67% less memory at rest** and cut model cost by **57%** across 68 tasks. All 68 comparisons tied on answer quality.

## Octocode v20 vs GitHub CLI on 30 questions

**30 ties, no wins and no losses.** The judge scored anonymized answers twice, reversing the order. A win required a lead of at least two points out of ten on the same question both times. Neither tool met that threshold. The 0.10-point gap between the average scores did not decide any question.

| December 10 metric | GitHub CLI 2.96.0 | v20 GitHub preset | Change vs CLI |
|---|---:|---:|---:|
| Mean answer quality (out of 10) | 9.77 | 9.67 | **30/30 ties** |
| Session time | 21 min 07 s | **16 min 13 s** | **23% less** |
| Tool calls | 327 | **167** | **49% fewer** |
| Failed or blocked calls | 11 | **0** | 11 fewer |
| Model calls | 173 | **142** | 18% fewer |
| New input tokens | 530,574 | 519,455 | 2% fewer |
| Output tokens | 137,603 | **116,880** | 15% fewer |
| Cache reads (tokens) | 2,282,893 (77.4%) | 2,855,256 (81.8%) | 25% more |
| **Total tokens including cache reads** | **2,951,070** | **3,491,591** | 18% more |
| Model cost | $3.73 | **$3.53** | **5% less** |

The [head-to-head scorecard](benchmark-sources.md#quality) also recorded **30/30 ties in a repeat run**. The judge compared fresh v20 answers with the same CLI answers and scored them 9.67 and 9.73 respectively.

**Tool calls and time.** v20 made fewer tool calls on 26 of 30 questions. The test environment blocked nine shell commands and two CLI calls returned errors. Tool selection mattered, too. With 12 tools enabled, v20 took 24 min 11 s and cost $3.96. The [six-tool preset](benchmark-sources.md#github-research) was faster and cheaper in this run.

**Why more tokens cost less.** v20 used 31,842 fewer new input and output tokens combined (636,335 vs 668,177), but read 572,363 more tokens from cache. Per million tokens, the benchmark used $0.10 for cache reads, $4 for cache writes and $10 for output. Each total includes its cache reads once.

### What changed at higher effort

In the [December 12 morning run](benchmark-sources.md#december-12), v20 used 152 tool calls against 204 for `gh` and averaged 27 seconds per question against 28. Model cost was $2.22 for v20 and $1.91 for `gh`. Quality averaged 9.60 vs 9.73. In that run, v19 scored 9.60 and cost $3.30.

A separate 10-question check also favored v20 on session time (182 vs 216 seconds) and `gh` on cost ($0.38 vs $0.46). The clearest advantage across these runs was fewer calls. Which tool cost less depended on the run.

## Octocode v20 vs v19 across 68 tasks

The [December 10 comparison](benchmark-sources.md#all-68-tasks) covered 30 local questions, 30 GitHub questions and eight workflows. Agents had eight tools on v19 and 12 on v20. Scores averaged 9.79 and 9.85 out of ten. **v20 cost less on 67 of 68 tasks.**

| Total across 68 tasks | v19.1.0 | v20.4.0 | Reduction |
|---|---:|---:|---:|
| Session time | 53 min 44 s | 37 min 42 s | 30% |
| Tool calls | 632 | 339 | 46% |
| Failed tool calls | 68 | 3 | 96% |
| Model calls | 511 | 301 | 41% |
| New input and output tokens | 2,613,665 | 1,119,232 | 57% |
| Cache reads (tokens) | 25,025,988 | 8,443,903 | 66% |
| **Total tokens including cache reads** | **27,639,653** | **9,563,135** | **65%** |
| Model cost | $15.23 | **$6.62** | **57%** |

- **Local code.** [All 30 questions](benchmark-sources.md#local-code) cost less with v20. The total fell from $5.99 to $1.69. Failed calls fell from 53 to zero. Path validation accounted for 51 of v19's failures.
- **GitHub research.** The same 30 questions cost $6.11 on v19 and $3.96 on v20. The six-tool preset used in the CLI comparison brought v20's cost to $3.53.

## Server speed and memory

The installed MCP server listed its tools in **106 ms**, down **82%** from 599 ms. Startup CPU time fell **73%**, from 502 to 136 ms. Idle memory fell **67%**, from 80.1 to 26.5 MB, including v20's Node launcher and Rust engine.

Each cell shows v19 → v20 and the percentage change from v19. Negative values mean less time or memory.

| Operation | First call (ms), v19 → v20 | Repeat (ms), v19 → v20 | Peak memory (MB), v19 → v20 |
|---|---:|---:|---:|
| List a directory tree | 174 → 9 **(−95%)** | 15 → 3 **(−80%)** | 97 → 43 **(−56%)** |
| Search text in one Rust crate | 739 → 21 **(−97%)** | 573 → 12 **(−98%)** | 104 → 56 **(−46%)** |
| Match a code pattern | 353 → 57 **(−84%)** | 202 → 17 **(−92%)** | 105 → 89 **(−15%)** |
| Read 120 local lines | 34 → 2 **(−94%)** | 47 → 3 **(−94%)** | 83 → 39 **(−53%)** |
| Find TypeScript references | 1,620 → 624 **(−61%)** | 161 → 17 **(−89%)** | 737 → 206 **(−72%)** |
| Read 120 lines from GitHub | 937 → 477 **(−49%)** | 16 → 2 **(−88%)** | 100 → 43 **(−57%)** |
| Search code on GitHub | 799 → 1,646 **(+106%)** | 11 → 4 **(−64%)** | 100 → 48 **(−52%)** |
| Resolve an npm package | 440 → 417 **(−5%)** | 12 → 2 **(−83%)** | 101 → 43 **(−57%)** |

All eight repeats were faster with v20. The first GitHub code search took 106% longer, while its repeat took 64% less time. In a [separate CPU test](benchmark-sources.md#cpu-instructions), v20 used fewer instructions on 17 first calls and all 19 repeats. The first whole-tree search used 7% more instructions and raised peak server memory by 47%, from 97 to 143 MB. The first TypeScript document-symbol lookup used 17% more instructions because v20 started a language server.

## How to read the results

- **Agent sessions.** The December 10 tests used Claude Code 2.1.341 on one host, with a fresh session per question. Session times include model and network delays. The GitHub CLI comparison measured agent sessions only.
- **Server measurements.** The [execution benchmark](benchmark-sources.md#server-measurements) alternated versions on an Apple M2 Pro. Values are medians of 10 startups or three runs per operation after one warm-up read. Peak memory sums the lifetime peaks of the server and its child processes.
- **Costs and tokens.** Changes compare group totals with the baseline in each table, rounded to the nearest percent. Cache shares use each tool's total tokens. The [benchmark records](benchmark-sources.md) cover these builds and workloads on the dates shown.
