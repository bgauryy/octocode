# Octocode MCP vs gh CLI on 30 GitHub questions

20 December 2026 · [Run method](../../HARNESS.md#run-two-persistent-agents) · [Answers](answers.txt) · [Turn metrics](agents.csv) · [Tool actions](actions.csv) · [Blind reviews](verdicts.txt) · [First comparison](previous/README.md)

**MCP was faster on both models and generated less output. It missed the combined win.** Astra needed 2.8% more input after cache and Sol needed 10.6% less. Both lost some depth. The first round also split the token result between models. The speed improvement on Astra appeared only in the final round.

All four final researchers completed the same 30 questions in order. The 120 answers received 120 paired reviews. Across the two models, input minus cache fell from **236,006 to 222,180** and output from **55,290 to 51,251**. Pooling the models hides Astra’s regression. The earlier controls and the first comparison are excluded from these totals.

## Final results

| Agent | Quality / 10 | Depth / 5 | Both judges support / 30 | Total s | Median s | p95 s |
|---|---:|---:|---:|---:|---:|---:|
| Astra gh | 9.517 | 4.367 | 14 | 830.34 | 26.85 | 49.24 |
| Astra MCP | 9.567 | 4.325 | 14 | 810.90 | 24.56 | 44.69 |
| Sol gh | 9.467 | 4.367 | 9 | 914.18 | 28.83 | 62.90 |
| Sol MCP | 9.433 | 4.233 | 7 | 800.69 | 24.46 | 48.12 |

| Agent | Input | Cached input | Input minus cache | Output | First call cache hit / input |
|---|---:|---:|---:|---:|---:|
| Astra gh | 4,708,036 | 4,624,130 | 83,906 | 28,887 | 4,608 / 7,725 |
| Astra MCP | 4,803,376 | 4,717,118 | 86,258 | 27,287 | 5,120 / 6,698 |
| Astra control | 4,776,294 | 4,693,555 | 82,739 | 26,644 | 5,120 / 6,694 |
| Sol gh | 7,281,608 | 7,129,508 | 152,100 | 26,403 | 0 / 7,717 |
| Sol MCP | 6,689,755 | 6,553,833 | 135,922 | 23,964 | 4,864 / 6,696 |
| Sol control | 7,469,309 | 7,326,073 | 143,236 | 25,623 | 3,840 / 6,695 |

| Agent | Startup s | Requests | Actions | Failed actions | Empty | Warnings | Partial | Retries | Duplicates |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Astra gh | 0.72 | 110 | 147 | 2 | 5 | 0 | 0 | 0 | 0 |
| Astra MCP | 3.30 | 108 | 75 | 3 | 6 | 29 | 0 | 0 | 0 |
| Sol gh | 0.67 | 99 | 72 | 4 | 0 | 0 | 0 | 0 | 0 |
| Sol MCP | 3.31 | 96 | 69 | 4 | 6 | 24 | 1 | 0 | 0 |

### Where the difference comes from

| MCP vs gh | Input minus cache | Output | Time | First requests Δ | Later requests Δ | Requests Δ | Input minus cache Δ vs control |
|---|---:|---:|---:|---:|---:|---:|---:|
| Astra | +2.8% | -5.5% | -2.3% | -1,443 | +3,795 | -2 | +3,519 |
| Sol | -10.6% | -9.2% | -12.4% | -6,170 | -10,008 | -3 | -7,314 |

All differences are MCP minus the comparison arm. First and later request columns count input minus cache. [Paired differences](deltas.csv) show where gains and losses occurred. The two earlier MCP controls were separate runs on the original binary. Their timing and provider cache state differed.

### Judge disagreement and links

| Agent | Astra judge | Sol judge | Split support | Valid line ranges | File only | Other or unresolved |
|---|---:|---:|---:|---:|---:|---:|
| Astra gh | 9.67 / 4.77 / 26 | 9.37 / 3.97 / 14 | 12 | 167 | 14 | 0 |
| Astra MCP | 9.67 / 4.70 / 24 | 9.47 / 3.95 / 14 | 10 | 173 | 11 | 0 |
| Sol gh | 9.57 / 4.70 / 24 | 9.37 / 4.03 / 9 | 15 | 180 | 1 | 0 |
| Sol MCP | 9.63 / 4.60 / 22 | 9.23 / 3.87 / 7 | 15 | 174 | 9 | 0 |

Each judge cell gives mean quality, mean depth and the count of fully supported answers. Split support counts questions where only one judge considered the answer fully supported. Link counts use distinct GitHub blob URLs within an answer.

The 120 [judgments](grades.csv) used 1,093,078 input, 508,288 cached input, 34,674 output tokens separately from research.

### Cost sensitivity

| MCP cost per jointly supported answer vs gh | Free cache reads | 1% rate | 10% rate |
|---|---:|---:|---:|
| Astra | -2.5% | -1.7% | +0.5% |
| Sol | +15.7% | +16.2% | +17.5% |

These are scenarios. Each uses (input minus cache + 5 × output + cache rate × cached input) divided by the count both judges supported. It is sensitive to disagreement. No price or bill was measured.

### MCP actions by tool

| Tool | Astra calls | Sol calls | Bytes | Median ms | Error rows | Empty rows | Warnings |
|---|---:|---:|---:|---:|---:|---:|---:|
| ghGetFileContent | 50 | 45 | 376,871 | 392 | 6 | 11 | 45 |
| ghGetHistoryItem | 13 | 10 | 162,076 | 471 | 0 | 0 | 8 |
| ghStructure | 7 | 4 | 6,540 | 884 | 3 | 0 | 0 |
| ghSearchCode | 1 | 4 | 4,475 | 1280 | 0 | 1 | 0 |
| ghSearchRepo | 2 | 3 | 1,043 | 459 | 0 | 0 | 0 |
| ghSearchHistory | 2 | 3 | 3,459 | 551 | 1 | 0 | 0 |
| artifactSearch | 0 | 0 | 0 | — | 0 | 0 | 0 |

The [tool breakdown](tools.csv) separates models, question counts, selectors and continuations. Rarely used or absent tools have too little evidence for comparative rankings. A tool can return multiple rows in one call.

## What to improve first

1. **Make absence claims checkable.** Both MCP agents lost quality on Q2. Astra checked one source file without showing the complete source set. Sol’s code search returned an incomplete empty result. Offer a revision-pinned listing and a batched read of the remaining files when a search cannot establish absence. Never promote an empty partial search to a negative answer.
2. **Spend fewer tokens on follow-ups.** On Astra the first requests saved 1,443 input tokens after cache. Later requests cost 3,795 extra, even with two fewer model requests. Q13 and Q3 together accounted for 2,721 extra tokens. Profile which patches and sections answered the question before changing the default budget. On Sol, the full Vue patch on Q5 cost 7,903 extra input tokens and earned one extra quality point. A narrower scope must preserve that evidence.
3. **Follow moves before guessing paths.** Five of ten MCP error rows came from guessing old Zustand paths on Q26. Sol cited the old layout alongside the new site and lost two quality points. Show the active revision and a directory lookup for the nearest valid parent. Follow the repository’s documentation redirect before using historical versions.
4. **Keep file-scoped PR reads available.** Both models used `reviewPath` and `bots:false` on Q25. That turn saved 756 input tokens after cache on Astra and 1,862 on Sol. Depth rose one point on Astra and fell one point on Sol. Verify both the review thread and the exact landed hunk. A relevant discussion alone cannot prove the patch.
5. **Test package discovery separately.** Neither round used `artifactSearch`. The schema and end-to-end checks cover it. This question set cannot measure its advantage for package-to-repository resolution. A follow-up should start from only a package and version, require the repository and source directory, and let the researcher choose the tool.

### Errors, warnings and caching

Seven MCP actions had ten error rows. Nine were missing refs or paths on Q6, Q17, Q26 and Q30. The other was an invalid `mergedAt` field in a Q13 history search. Six shell actions exited nonzero, including an unquoted URL, missing refs or paths and filter misses. A nonzero shell status can mean a search found nothing. None of the four final logs reported a model reroute, thread compaction or host error. There were 53 MCP warnings, 12 empty rows and one partial result. No exact retry or duplicate was detected by the observer. Reworded probes still cost tokens.

Startup cache reads were uneven. Sol’s gh opening had zero cached tokens, compared with 4,864 on MCP. Excluding the entire first question on each side leaves Sol ahead by 11,053 input tokens after cache and Astra behind by 3,186. The conclusion survives that sensitivity check. The observed advantage is specific to the gh agent and the MCP agent, including their tools and prompts.

### Grading error found in Q22

The original key gave examples of commits in a 61-commit range. The judges discounted a valid alternative on Sol. I checked the [range](https://github.com/axios/axios/compare/v1.18.0...v1.19.0) and each answer’s added and removed lines against the corresponding GitHub patch. All eight answers across both rounds included a valid example. The final Sol MCP example was [3d253b4f](https://github.com/axios/axios/commit/3d253b4f17a5107e6f274ee5b2e96e03508dceb2).

Both judges then received all four verified alternatives for all four pairs in fresh sessions. Both marked every answer supported. [Extra grades and usage](recheck.csv) · [Blind explanations](recheck.txt). Substituting only this recheck would move final Sol MCP quality from 9.433 to 9.500 and depth from 4.233 to 4.300. Sol gh remains at 9.467 and 4.367. Astra’s two answers gained the same amount. The quality ordering is fragile. The depth gap remains. The primary tables keep the original verdicts.

## What the changes actually did

The native [file filter](../../../../docs/OCTOCODE_TOOLS.md#ghgethistoryitem) selects inline threads by the path on the original comment. A human reply keeps its automated parent. Mixed file and discussion reads can require an extra REST header to detect an incomplete list. Missing roots, redacted paths and contradictory totals surface a coverage gap. Existing changed-file filters keep their original meaning. Default page size and bot inclusion stay unchanged.

The full Rust run passed 12,071 tests with 25 ignored. All 2,193 core tests, 277 config tests and 30 benchmark tests passed. The contract inventory found native references and declared effects for 390 fields across 16 tools. This checks wiring. It cannot prove every combination.

All 51 end-to-end cases passed on the measured build, covering 472 harness calls and 919 checks across both interfaces. This run reused 321 provider answers from disk. A separate live MCP check walked the following two PRs with and without path selection and with both the default and human-participation scopes. At each of three budgets, the reconstructed IDs matched GitHub and the complete returned objects matched across budgets. A repeated ID on adjacent pages can carry the next part of a comment. Concatenating those parts before comparison detected any lost or repeated body text.

| Live PR, default budget | All inline comments | Selected path with human participation | Effect |
|---|---|---|---|
| [Vue 15035](https://github.com/vuejs/core/pull/15035) | 9 records, 3 pages, 18,921 bytes | `packages/runtime-core/src/hydration.ts` · 3 records, 1 page, 3,148 bytes | Kept the bot, human and follow-up in the selected thread |
| [Axios 10644](https://github.com/axios/axios/pull/10644) | 10 records, 2 pages, 9,812 bytes | `README.md` · 4 records, 1 page, 1,884 bytes | All comments were on the same path. Only omitting bot-only threads changed the size |

These are narrower scopes. For **unchanged scope**, raising the budget to 24,000 reduced the two full walks from five pages to two and from 28,733 to 27,008 bytes. At 1,500 characters those same walks took 35 pages. These byte counts measure only the serialized MCP text.

Two one-file reads covered all 42 distinct nonblank numbered lines in [Vitest](https://github.com/vitest-dev/vitest/blob/eb03e649296d7eb08716bb824542d7056e13d74d/packages/vitest/package.json#L127-L222) and [Next.js](https://github.com/vercel/next.js/blob/b1679ee0ad739f501a3624fdbfa9fe0a5a7c7b9d/packages/next/src/shared/lib/router/utils/route-regex.ts#L149-L172). Compared with six separate reads, the same selection went from 2,256 to 1,372 bytes and seven overlapping lines disappeared. The three Vite matches retained their enclosing keys. A reversed range failed while its valid neighbor returned the exact requested lines.

### Two small Astra pilots

Each [pilot](pilots.csv) asked for the Vue thread and then the three known Vitest windows in its own conversation. All four review answers cited all three comment IDs. The two control attempts made seven calls with two invalid inputs. Both candidate attempts used `reviewPath`, with four calls total and no errors. Review input minus cache totaled 14,702 before and 8,627 after. The two controls alone ranged from 4,479 to 10,223. These are small samples on the development examples, combining several changes. They cannot identify the effect of any one sentence.

None of the four Vitest answers used multiple ranges. All identified the three owning keys using one action per control and two per candidate. The two candidate reads used 5,594 input tokens after cache versus 4,556 for the controls. The grouped-read mechanism works, but this pilot gives no evidence that the new wording saves tokens.

## Comparison design

One complete matched run per model and method in each round. Use all 30 turns in numerical order, including errors, cache misses, and retries. No deliberate prompt-cache priming or selection among completed attempts. Restart all four researchers from clean homes if the binary or instructions change. Exclude pilot runs, controls and judgments from the comparison. The first comparison launched gh first for Astra and MCP first for Sol. The final run reversed both launch orders and the anonymous answer assignments. Keep the model, low reasoning effort and common prompt identical within each pair. No researcher sees another answer or the keys. Use two tool-free judges with the same source checks, the first in randomized order and the second in the opposite order. Average their scores and count full support only when both agree.

A directional win requires lower input minus cache, lower elapsed and p95 time, at least as many fully supported answers, and no lower mean quality or depth on **each** model. A claim of superiority on all measures requires gains in quality and depth too. These sessions share a host and provider. One session per cell cannot establish reproducibility or a confidence interval on session-level differences. Do not infer dollar savings. For a sensitivity check only, weight output at five times uncached input and cached reads at 0%, 1% and 10%. Report actual counters independently.

### What the researchers saw

The [original question bank](https://github.com/bgauryy/octocode/tree/684c17db9cf8479e36c4b26095fb8b74ac34ac1e/packages/octocode-benchmark/questions/github) and its 30 original keys were checked byte for byte against the local main snapshot. The [earlier transcript](../persistent-30/answers.txt) also contains the prompts. [Common instructions](../../instructions/system.md) and [turn handling](../../instructions/session.md) were identical. Each headless Codex app-server researcher kept one conversation and its own home and cache for Q1 through Q30. A turn ended with an answer before the next question arrived. No inserted delays. The [gh arm](../../instructions/cli.md) could run read-only gh commands, local filters and npm metadata lookups. The [MCP arm](../../instructions/mcp.md) had only the default seven GitHub tools, with shell disabled.

Codex 0.174.0, gh 2.96.0, Node 26.4.0, macOS arm64. Frozen local builds from an active shared checkout, including concurrent work. The binary digest identifies what ran. The version string alone cannot reproduce the changes.

| MCP build | Version | SHA-256 |
|---|---|---|
| Earlier control | 20.4.0+e0ec3e60 | `5937a9bc3f1dbfb466b08cce796205b0cc21502d8843e70b71569485b525c22a` |
| Evaluated candidate | 20.4.0+3626dbb1 | `a411fe4051056f5bc2e190bc89f3e6744fa80d15c9443560f6144d5c2bdb3a3e` |

One preliminary comparison stopped after six completed turns across four arms. A live check found a dropped `bots:false` on an implicit inline selection. All four conversations, their tool caches and four early reviews were discarded from the comparison. Both subsequent full rounds started after their pins passed all 24 live review walks. The last questions of the first round overlapped the start of this round. The host also ran builds and tests. No answer or judgment was carried over. Clean local state cannot force the provider to forget shared prefixes.

### What the judges saw

One fresh Astra and one fresh Sol judge for each of 60 answer pairs. Each saw the question, the source checks and two answers, with no tool identities or metrics supplied. [Grading instructions](../../instructions/judge.md) plus a final result containing quality, depth and a boolean for each answer. Full support requires every requested material claim to be present and supported against those checks. Graders could accept equivalent sources and updated revisions. Their explanations and X/Y assignments are in [the review transcript](verdicts.txt). The graders had no live tools. Their support labels reflect the supplied checks. Independent verification of every claim remains open.

Three checks had extra notes before grading. Q21 accepts LangChain’s later routing through the tools node and distinguishes the loop entrance from a direct edge. Q22 accepts additional in-range Axios commits when the answer proves a change under `lib/`. Q26 accepts the Zustand docs move to a separate website repository. All prompts stayed unchanged. [Source link audit](links.csv) checks GitHub blob destinations and line boundaries separately. A valid line range does not prove an interpretation.

### How to read the data

- [Session totals](summary.csv) include research only. [Turn metrics](agents.csv) include the earlier MCP controls, which ran first and have no grades. [Provider requests](requests.csv) reconcile cumulative counters and individual request increments. Cached input is a subset of input. `uncached` means input minus cached. Output stays separate. `firstFresh` counts the first model request **of each turn**. `laterFresh` counts the rest.
- Total time uses the process timer through shutdown. Active time sums startup and question times. Startup measures the time to thread creation. Tool initialization can continue into Q1. Median and nearest-rank p95 use the 30 turn durations. Parallel work overlaps. Tool durations do not sum to wall time.
- [Actions](actions.csv) count shell executions and MCP calls. A shell command can run multiple requests and an MCP call can batch queries. Provider request counts, hidden retries and per-call model token costs are unknown. Failed actions have at least one error row or a failed shell execution. Shell diagnostics also flag apparent errors in output from successful commands. Empty output can be a valid search result. Warnings and unmatched terms have separate counters.
- The [observer](../../scripts/metrics.mjs) compares calls inside one thread. Duplicate evidence requires a repeated successful input and matching evidence after ignoring known expiry fields. Repeated lines can serve a valid verification step. Cursors, changed selectors and revised evidence are separate. No response was suppressed.
