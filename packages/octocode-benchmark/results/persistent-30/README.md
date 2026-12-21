# Two persistent Codex agents on 30 GitHub questions

20 December 2026 · [Run this comparison](../../HARNESS.md#run-two-persistent-agents) · [Questions and answers](answers.txt) · [Per-answer metrics](agents.csv) · [Requests](requests.csv) · [Actions](actions.csv) · [Blind reviews](verdicts.txt)

**Both agents finished 30/30 questions in about 13½ minutes.** The MCP researcher used 20.2% more input after cache reads and generated 3.3% less output. Quality and depth were close. Which side led on the averages changed with the review method.

| Provider counters | gh CLI | Octocode MCP | MCP minus gh |
|---|---:|---:|---:|
| Input | 3,918,460 | 5,419,434 | +1,500,974 |
| Cached input | 3,845,965 | 5,332,318 | +1,486,353 |
| Input minus cache | 72,495 | 87,116 | +14,621 |
| Output | 27,914 | 26,984 | -930 |
| Input cached (%) | 98.15 | 98.39 | +0.24 |

| Research results | gh CLI | Octocode MCP | MCP minus gh |
|---|---:|---:|---:|
| Quality / 10 | 9.367 | 9.433 | +0.067 |
| Depth / 5 | 4.367 | 4.433 | +0.067 |
| Elapsed seconds including startup | 813.16 | 814.26 | +1.10 |
| Startup seconds | 0.589 | 2.991 | +2.402 |
| Median seconds per turn | 25.00 | 26.07 | +1.07 |
| P95 seconds per turn | 50.97 | 49.38 | -1.58 |
| Model requests | 101 | 118 | +17 |
| Tool or shell actions | 86 | 96 | +10 |
| First request of each turn, input minus cache | 22,790 | 23,107 | +317 |
| Later requests, input minus cache | 49,705 | 64,009 | +14,304 |

## Where the input difference came from

Both agents kept a single conversation for all 30 turns. Neither compacted or restarted. Across 219 model requests, MCP's extra 1,500,974 input tokens included 1,486,353 additional cache reads. **14,304 of the remaining 14,621 tokens (97.8%) came from follow-up requests.** The first requests of all 30 turns together differed by 317 tokens. These are accounting boundaries. They cannot isolate the effect of the server, the host, returned evidence or agent choices.

The MCP agent made 17 more model requests. Its 96 calls returned 262,813 bytes of tool text, compared with 142,551 bytes of filtered output from 86 shell actions. A host can process that text before the model sees it. The best places to investigate are repeated history reads, extra pagination and file selection in PR reviews. No tool behavior or cache policy changed during the run.

MCP was faster on 18 questions and used less input after cache on nine. It used 61 file reads, 18 history detail calls, 11 tree calls, three repository searches, two history searches and one code search. Neither agent used registry metadata commands. This bank offers little evidence about broad search or package discovery.

## How much did the grades change?

| Sol review | gh quality | MCP quality | gh depth | MCP depth |
|---|---:|---:|---:|---:|
| [Original keys](initial-agents.csv) | 9.267 | 9.233 | 3.800 | 3.767 |
| [Cited evidence and reversed order](agents.csv) | 9.367 | 9.433 | 4.367 | 4.433 |

The source-checked judge tied quality on 22 pairs, rated MCP higher on six and gh higher on two. It tied depth on 22, rated MCP higher on five and gh higher on three. A difference of two grade points across the full bank in each dimension is too small to establish a reliable winner. The two reviews are separate assessments by the same model family. The grades remain as returned by the judges.

## Per-question results

Each cell lists **gh / MCP**. Quality is out of 10 and depth out of 5. Seconds exclude startup. All answers include any retries within the turn.

| Question | Quality | Depth | Input minus cache | Seconds |
|---|---:|---:|---:|---:|
| Q1 Next.js route-regex result | 10 / 10 | 5 / 5 | 2,217 / 2,716 | 10.5 / 11.7 |
| Q2 Repository discovery and bounded absence | 10 / 8 | 4 / 3 | 1,111 / 2,046 | 27.7 / 24.9 |
| Q3 Flask route history | 10 / 10 | 5 / 5 | 1,400 / 2,816 | 20.3 / 18.9 |
| Q4 Axios redirect implementation across repositories | 9 / 9 | 4 / 4 | 2,035 / 2,593 | 25.4 / 25.7 |
| Q5 Vue hydration diff review | 8 / 9 | 4 / 5 | 4,355 / 4,315 | 32.4 / 36.3 |
| Q6 Express router cross-repository trace | 10 / 10 | 4 / 5 | 2,077 / 2,364 | 31.9 / 28.8 |
| Q7 Zustand's Next.js integration contract | 10 / 10 | 4 / 4 | 2,044 / 1,956 | 19.4 / 14.8 |
| Q8 VS Code keybinding dispatch | 10 / 10 | 5 / 5 | 896 / 863 | 13.7 / 12.4 |
| Q9 Fastify lifecycle contract | 10 / 10 | 5 / 5 | 1,333 / 1,039 | 12.8 / 9.6 |
| Q10 Axios repository and Node entry chain | 9 / 9 | 5 / 5 | 1,821 / 1,688 | 22.8 / 25.3 |
| Q11 Esbuild JavaScript-to-Go service boundary | 9 / 10 | 4 / 5 | 1,708 / 2,189 | 29.4 / 26.5 |
| Q12 Stream and EventEmitter wiring | 9 / 9 | 4 / 4 | 1,724 / 1,997 | 21.2 / 17.9 |
| Q13 Redis security issue and fix PR | 10 / 10 | 4 / 4 | 2,193 / 3,794 | 24.6 / 27.8 |
| Q14 Vitest’s dependency on Vite | 10 / 10 | 5 / 5 | 815 / 858 | 13.3 / 10.8 |
| Q15 Hono JSX array component PR | 10 / 10 | 4 / 4 | 2,048 / 1,870 | 17.1 / 18.7 |
| Q16 ESLint parser dependency chain | 10 / 10 | 4 / 5 | 939 / 1,163 | 19.5 / 12.8 |
| Q17 Next.js fetch request memoization | 10 / 10 | 5 / 5 | 2,456 / 2,436 | 33.2 / 32.6 |
| Q18 Vite dependency-section membership | 9 / 9 | 5 / 5 | 1,654 / 1,741 | 17.7 / 17.9 |
| Q19 Node child-process async and sync paths | 9 / 9 | 4 / 4 | 2,018 / 2,211 | 30.1 / 28.1 |
| Q20 Actions toolkit exec output path | 9 / 9 | 5 / 5 | 1,919 / 2,438 | 24.6 / 22.5 |
| Q21 LangChain createAgent flow and graph | 8 / 9 | 4 / 4 | 5,619 / 6,126 | 51.8 / 49.4 |
| Q22 Axios release-range compare | 8 / 9 | 2 / 3 | 2,248 / 3,595 | 19.0 / 26.4 |
| Q23 Linux write() syscall to VFS dispatch flow | 9 / 9 | 5 / 5 | 2,379 / 2,215 | 30.1 / 37.3 |
| Q24 Axios buildFullPath blast radius | 9 / 9 | 4 / 4 | 2,685 / 3,154 | 29.7 / 24.9 |
| Q25 Axios PR selected-patch and review thread | 9 / 10 | 4 / 4 | 2,405 / 3,906 | 20.0 / 28.3 |
| Q26 Zustand documentation surface | 10 / 8 | 4 / 3 | 2,354 / 3,281 | 51.0 / 43.5 |
| Q27 React Query public API surface | 10 / 10 | 5 / 5 | 3,291 / 3,194 | 35.7 / 30.9 |
| Q28 Hermes agent memory management | 9 / 10 | 4 / 4 | 7,052 / 9,281 | 47.7 / 66.8 |
| Q29 MCP HTTP transport authorization flow | 9 / 9 | 5 / 5 | 4,662 / 4,906 | 41.2 / 44.4 |
| Q30 Chromium inter-process communication | 9 / 9 | 5 / 4 | 3,037 / 4,365 | 38.8 / 35.4 |

## What the traces show

- **Q3, Flask.** The MCP agent chose a 3,500-character reply budget for the historical patch and fetched a continuation. Its answer used 1,416 more input tokens after cache than gh. Pagination preserved evidence and required another call.
- **Q13, Redis history.** The MCP agent submitted an identical history query twice. The two replies differed only in the expiry time. This verifies duplicate evidence. The traces do not establish whether the server repeated an upstream API request.
- **Q6, Q25 and Q26.** MCP reported a missing `2.2.0` ref and suggested `v2.2.0`, rejected a file filter with a review-only section, and reported missing Zustand directories. The agent recovered. On Q25 it then asked for files alongside the review comments. The finding worth testing is how to select a single file's review thread in one read.
- **Q16, Q20, Q21 and Q26.** Two gh pipelines surfaced HTTP 404s but exited successfully. One Q21 pipeline returned code 1 after providing partial output. Q26 hit a missing path in the old docs layout. These are distinct from a network or sandbox failure.
- **Q30, Chromium.** A batched read included the missing path `mojo/docs/README.md`. The researcher recovered with `docs/mojo_and_services.md`.
- **Q28, Hermes.** The MCP researcher spent 19.1 more seconds and 2,229 more input tokens after cache. It also generated 743 more output tokens. The [answers](answers.txt) show what each researcher covered.

### Corrections and limits of the keys

- **Q21.** The key's graph places a direct return to `before_model` after the model hook. At the cited revision the [after-model destinations](https://github.com/langchain-ai/langchainjs/blob/a0e1669cada3558eb9946d11ddc05eca07252a1a/libs/langchain/src/agents/ReactAgent.ts#L570-L601) and [router](https://github.com/langchain-ai/langchainjs/blob/a0e1669cada3558eb9946d11ddc05eca07252a1a/libs/langchain/src/agents/ReactAgent.ts#L914-L1034) route to the model, tools or exit. The [tools edge](https://github.com/langchain-ai/langchainjs/blob/a0e1669cada3558eb9946d11ddc05eca07252a1a/libs/langchain/src/agents/ReactAgent.ts#L668-L684) uses the [loop entry](https://github.com/langchain-ai/langchainjs/blob/a0e1669cada3558eb9946d11ddc05eca07252a1a/libs/langchain/src/agents/ReactAgent.ts#L432-L433), which can be a before-model hook. I corrected the second judge's copy of that edge. The questions stayed unchanged.
- **Q22.** The second judge lacked the full release diff. I checked the [comparison](https://github.com/axios/axios/compare/v1.18.0...v1.19.0) and both commits. The [gh example](https://github.com/axios/axios/commit/227c788eb702ee88791451eb53e76ef3dca67f8a) and [MCP example](https://github.com/axios/axios/commit/4918457aad892a32b2b0cd585c40d22870d48c4a) are in the range and have the stated patch hunks. The depth scores reflect some uncertainty that the follow-up checks resolved.
- **Q26.** Both researchers found the [migration notice](https://github.com/pmndrs/zustand/blob/e76346b36c1e29e4de747996748fda3b22cda6d9/docs/README.md), the [current navigation](https://github.com/zustandjs/zustand-website/blob/cb539cf8a8414eb6b328a85c71f6bb346c71f0eb/docs/en/_nav.json) and [six middleware](https://github.com/zustandjs/zustand-website/blob/cb539cf8a8414eb6b328a85c71f6bb346c71f0eb/docs/en/reference/middlewares/_meta.json). The gh answer also covered the pre-migration layout from the key. MCP explicitly labeled its [older eight-directory layout](https://github.com/pmndrs/zustand/tree/v5.0.8/docs). Both layouts existed at their reported revisions.

## Error accounting

Four MCP actions included errors and eight queries were empty. The 47 warnings include scope and coverage notices. Two shell actions exited nonzero and three contained error text, with one overlapping both counts. One shell action produced no text. Empty answers to intentional absence checks are legitimate. The action counts cannot be compared as GitHub request counts.

## How to read this run

Both researchers were headless Codex 0.174.0 using Astra 6.3 with low reasoning effort. One researcher had gh CLI, local output filters and permission to look up package metadata. The other had a single bare Octocode MCP server with default GitHub tools and no shell. The [common instructions](../../instructions/system.md) and [turn instructions](../../instructions/session.md) matched. Only the access note and available tools differed.

I verified the local and remote main revisions matched, then read [Q1–Q30 and their keys](https://github.com/bgauryy/octocode/tree/684c17db9cf8479e36c4b26095fb8b74ac34ac1e/packages/octocode-benchmark/questions/github) directly from that revision. Each side kept one app-server process, one conversation and its own home and cache. I sent one question per turn in numeric order. The first answer was saved before Q2 started, and so on. Neither researcher received the keys, the other side's answers or the judges' feedback. Requests went to live public sources. The local server was 20.4.0+e0ec3e60, SHA-256 `5937a9bc3f1dbfb466b08cce796205b0cc21502d8843e70b71569485b525c22a`.

The measured pair ran through a private Codex app-server driver. The [reusable launcher](../../HARNESS.md#run-two-persistent-agents) implements the same protocol and was tested separately on two turns per side. Those checks, source verification and judge usage are excluded from researcher totals. The original [20-question runs](../README.md) used separate conversations per answer and different prompts. Their numbers cannot establish a before-and-after saving here.

### Measuring cache and time

I took differences between cumulative provider counters at successive turn boundaries and reconciled them with each request in the two private session logs. Input includes cached tokens. Output is separate. Model cache reads measure reused input, not GitHub network requests avoided. The initial provider calls already had 5,760 cached tokens for gh and 5,120 for MCP. Neither arm received a warm-up prompt. We cannot turn provider caching on for only one arm or assume an empty cache from a fresh home.

Elapsed time runs from starting each researcher to its final reply. Both ran concurrently with no artificial delay between questions. Median and nearest-rank P95 use just the turns. Provider, network and machine conditions can vary, and a later question can reuse earlier research. These are 30 paired tasks in one run per arm. They do not give 30 independent measurements of starting a session.

A shell action can include several gh requests. A single MCP action can contain multiple queries. Failed actions count a nonzero shell exit or an MCP call with at least one failed query. The [action log](actions.csv) also separates shell error text in successful pipelines, empty replies, partial results and warnings. Neither output bytes nor action count measures accuracy.

### Reviewing answers

A fresh headless Sol 6.2 judge saw a randomly ordered pair for each question, with 15 first positions per arm. A second fresh Sol review reversed the order and added the union of available numbered source excerpts from both answers at their cited commits. Both used the [same rubric](../../instructions/judge.md). No judge saw tool costs, traces, arm labels or previous judgments. The second review had additional evidence, so a score change cannot be attributed to presentation order alone.

The main table uses the second review. [Original verdicts](initial-verdicts.txt) and [source-checked verdicts](verdicts.txt) are retained separately. The [citation audit](citations.csv) checks the availability of commit-pinned GitHub file links and the bounds of stated line ranges, deduplicated within each answer. It cannot establish that the text supports the claim. Tag links, directory trees, PRs and non-file URLs are outside this count.

All 346 checked file references resolved and their supplied ranges were in bounds. I also supplied the second judge with the live Axios language count for Q10. The [first review](initial-judges.csv) used 272,111 input, 133,888 cached, 138,223 input minus cache and 10,569 output. The [second review](judges.csv) used 342,281 input, 125,440 cached, 216,841 input minus cache and 10,342 output.
