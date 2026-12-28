# First calls and repeated evidence on 30 GitHub questions

**MCP used 11,416 fewer input tokens after cache (4.72%), generated 4,251 fewer output tokens (7.52%) and saved 46.86 seconds (2.98%) across the two models.** Sol drove the input savings. Astra still needed 6,523 more input tokens after cache. The comparison missed the goal of a win on both models.

Four isolated headless Codex sessions completed all 120 answers. Two independent judges returned 120 blind reviews of 60 matched pairs. Sessions used the same 30 questions from main as the [previous benchmark](../research-batching/README.md). See the [changes, live probes, test results and measurement protocol](method.md).

## Results

| Session | Quality/10 | Depth/5 | Supported | Split | Seconds | Failures |
|---|---:|---:|---:|---:|---:|---:|
| Astra gh | 9.467 | 4.050 | 11 | 10 | 830.19 | 2 |
| Astra MCP | 9.450 | 4.000 | 11 | 10 | 805.59 | 4 |
| Sol gh | 9.433 | 4.083 | 9 | 11 | 740.95 | 8 |
| Sol MCP | 9.467 | 4.117 | 11 | 9 | 718.69 | 5 |
| Both gh | 9.450 | 4.067 | 20 | 21 | 1,571.14 | 10 |
| Both MCP | 9.458 | 4.058 | 22 | 19 | 1,524.28 | 9 |

Support counts answers for which both judges considered all required material claims supported. Split counts disagreements on support. Each session has 30 answers. Combined time sums both sessions for each method, including startup. The two arms ran concurrently.

| Session | Input | Cached | Input−cached | Output | First | Later |
|---|---:|---:|---:|---:|---:|---:|
| Astra gh | 4,421,710 | 4,334,661 | 87,049 | 29,937 | 30,366 | 56,683 |
| Astra MCP | 5,282,335 | 5,188,763 | 93,572 | 27,568 | 28,445 | 65,127 |
| Sol gh | 7,036,458 | 6,881,599 | 154,859 | 26,597 | 26,435 | 128,424 |
| Sol MCP | 7,350,135 | 7,213,215 | 136,920 | 24,715 | 20,492 | 116,428 |
| Both gh | 11,458,168 | 11,216,260 | 241,908 | 56,534 | 56,801 | 185,107 |
| Both MCP | 12,632,470 | 12,401,978 | 230,492 | 52,283 | 48,937 | 181,555 |

First and Later split input minus cache into the first request of each question and all remaining requests. The first request of a question usually includes the ongoing conversation. Input includes cached context. All 419 [provider requests](requests.csv) reconcile to the four cumulative session totals. Judges used another 1,130,379 input tokens including 97,536 cached, and 45,782 output, excluded above.

| Session | Startup(s) | Median(s) | P95(s) | Requests | Actions | Errors | Warnings | Empty | Partial | CLI-text | Retries | Duplicates |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Astra gh | 0.48 | 23.62 | 60.03 | 102 | 132 | 2 | 0 | 3 | 0 | 3 | 0 | 0 |
| Astra MCP | 2.64 | 25.79 | 48.91 | 114 | 91 | 4 | 37 | 9 | 0 | 0 | 0 | 0 |
| Sol gh | 0.45 | 24.12 | 41.92 | 99 | 144 | 8 | 0 | 1 | 0 | 8 | 0 | 2 |
| Sol MCP | 2.63 | 24.10 | 43.27 | 104 | 82 | 5 | 33 | 9 | 1 | 0 | 0 | 0 |

No rerouting, compaction, tool crossover or interrupted research session was recorded. The [full metrics](summary.csv) include startup in milliseconds. Individual [actions](actions.csv) may overlap.

## Did the earlier regression go away?

The observed gap changed from 7,814 extra uncached input tokens (+3.57%) to 11,416 fewer (−4.72%). **MCP itself used 3,769 more than in the last run.** The gh baseline increased by 22,999. A rise in the baseline accounts for the reversal. This single repeat cannot establish that the implementation caused a reduction in total agent input.

| Input minus cached | Earlier gh | Current gh | Earlier MCP | Current MCP | Current MCP minus gh |
|---|---:|---:|---:|---:|---:|
| Astra 6.3 | 78,038 | 87,049 | 85,021 | 93,572 | +6,523 (+7.49%) |
| Sol 6.2 | 140,871 | 154,859 | 141,702 | 136,920 | −17,939 (−11.58%) |
| Both | 218,909 | 241,908 | 226,723 | 230,492 | −11,416 (−4.72%) |

**Astra.** The first requests saved 1,921 input tokens after cache. Later requests added 8,444. Compared with gh, MCP made 12 more model requests despite 41 fewer public actions. The biggest net increases came from Q2 (+1,715), Q13 (+1,637), Q25 (+1,138) and Q4 (+1,028). MCP used fewer uncached input tokens on 10 of 30 questions. Its total time and p95 fell, while median time rose 2.16 seconds.

**Sol.** The first requests saved 5,943 input tokens after cache. Later requests saved another 11,996. The first Sol MCP request alone had 4,864 cached tokens. None of the other three session openings had a cache hit. The advantage survived beyond the opening. Q28 (−6,720), Q23 (−5,389) and Q29 (−4,549) were large savings. Q13 (+4,384), Q26 (+3,476) and Q5 (+3,441) went the other way. MCP used less uncached input on 18 of 30 questions. The p95 rose 1.35 seconds.

Across all four sessions, after the opening request, cached input was always at least the preceding request’s input count minus three. This is consistent with effective prefix reuse. The counters cannot identify which individual tokens the provider reused. Overall MCP input before cache subtraction grew 10.25% relative to gh. Output fell on both models.

## What the agents actually did

- **Vue review, Q5.** Both MCP agents listed files first and selected code and tests. Sol MCP fell from 15,885 to 10,671 uncached input tokens on this question, but needed five actions versus two before and took 33.92 seconds versus 20.58. Astra MCP rose from 4,408 to 4,850. Both agents revisited tests. Inventory alone did not eliminate repeated investigation.
- **Reads and patches.** File reads and history items accounted for 161,001 of 167,323 estimated MCP reply tokens (96.2%). The comparable shell estimate was 161,567 across all commands. Astra saw 70,414 estimated MCP reply tokens against 45,941 from shell. Sol saw 96,909 against 115,626. Estimate tool payloads separately from billed usage. See [per-tool measurements](tools.csv).
- **Representation.** Four context selections used the new sparse form. Four filtered patch tables appeared. No batch used the new shared PR fields. The controlled Vue and Express probes establish that the representations can save space. Real usage of these paths was limited. Of 250 file queries, 248 omitted a view, one used content and one compact. Neither agent chose auto. All 113 file calls used a shared repository argument.
- **Overlap.** Astra reread 137 known source lines and Sol 154. Q21 alone accounted for 51 and 104 respectively. The observer counted eight exact repeated spans for Astra and twelve for Sol. Fifteen reads and 29 patches had unresolved coordinates. There were no exact duplicate successful MCP actions, even though different queries returned overlapping lines.
- **Scope.** All six GitHub reader tools were used. Neither model selected artifactSearch. Seven actions offered a continuation and neither agent called a cursor. Unread tails include search results on Q13, history on Q15, a tree on Q26 and source reads on Q28 and Q30. Evidence outside the returned pages remains unverified by those calls. These runs cannot prove exhaustive retrieval.

## Quality and failures

MCP won 12 quality comparisons, tied 36 and lost 12. Depth was higher on seven, tied on 43 and lower on ten. Differences in mean quality (+0.008/10) and depth (−0.008/5) were small. Only 22 of 60 MCP answers and 20 of 60 gh answers met the strict joint support standard. Do not infer complete support from a high mean quality score.

- On Q2, Astra MCP looked for wildcard re-exports and saw no literal match. Its answer omitted that check and left the route from source to public entry points unclear. The judges penalized the resulting absence claim. The trace can diagnose the omission but cannot give the answer credit after grading.
- On Q30, both pairs favored gh for explaining how the initial communication channel and a later transferable endpoint fit together. On Q26, supplementary checks confirmed historical paths missing from the original key. The blind scores stand. See [review details](verdicts.txt).
- The nine MCP failures comprised eight path or revision misses and one invalid field. Astra missed a router tag, an Axios distribution file, an ESLint path and a website index. Sol missed the former Express router path, a Zustand guide, an Axios filename and a Next.js guide. Sol also requested the PR-only mergedAt field on an issue in Q13. Its valid PR sibling succeeded. This restriction already appears in the catalog.
- The ten nonzero gh actions included five Q6 failures from using one repository’s SHA in the other. The rest included two unsuccessful Astra filters and three Sol lookups on Q17, Q25 and Q26. Eleven gh actions printed error text, some in pipelines returning success. These counts overlap. No sandbox or connectivity failure was found.
- The 70 MCP warnings included 49 block coverage notices, four block-selection notices, five notices about hidden HTML comments and other scope or redaction notices. One partial code search on Sol Q2 was followed by source reads. Empty rows may be useful negative evidence. No exact retry was recorded. Sol gh repeated two successful commands.

## Highest-value next test

Test a workflow that reuses known file ranges and adds only uncovered evidence on a second read. Focus on broad graph traces like Q21 and use a separate test for negative claims that requires the answer to explain which entry points were covered. Keep every requested line available and leave the scored research prompts identical. Repeat independent pairs before attributing any improvement to a specific change.

## Audit files

[Session totals](summary.csv) · [Per answer](agents.csv) · [MCP minus gh by question](deltas.csv) · [Provider requests](requests.csv) · [All actions](actions.csv) · [Tool totals](tools.csv) · [MCP selections](selections.csv) · [Answers](answers.txt) · [Blind scores](grades.csv) · [Judge explanations](verdicts.txt) · [Protocol and verification](method.md)
