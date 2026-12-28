# Shared file batches, smart minification and patch pagination

[Next paired run with targeted first calls and compact context windows](../research-precision/README.md)

**Octocode MCP led on mean quality, depth and elapsed time on both models. It missed the input-token target on both.** Across 60 research answers per method, MCP used 226,723 input tokens after cache, against 218,909 with gh. That adds 7,814 (+3.6%). Output fell from 54,319 to 53,504 tokens. The two MCP sessions together took 112.7 fewer seconds.

These are observed differences on one paired run per model. Each side completed all 30 original questions. Two independent reviewers judged each of the 60 answer pairs. Most quality scores tied. The [previous decision rule](../research-recovery/README.md#how-to-read-the-comparison) requires lower uncached input and lower total and p95 time on both models, with quality, depth and joint support at least maintained. An across-the-board win also requires lower output and higher quality and depth on each model.

## Per agent

| Session | Quality /10 | Depth /5 | Joint support /30 | Split | Total s | Median s | p95 s | Failed actions |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Astra gh | 9.433 | 3.900 | 7 | 11 | 835.37 | 26.57 | 56.46 | 3 |
| Astra MCP | 9.508 | 3.967 | 7 | 13 | 805.84 | 24.46 | 56.07 | 1 |
| Sol gh | 9.467 | 4.050 | 8 | 10 | 780.46 | 24.17 | 50.31 | 2 |
| Sol MCP | 9.600 | 4.100 | 9 | 11 | 697.25 | 22.40 | 41.13 | 2 |

| Session | Input | Cached | Input minus cache | Output | First requests after cache | Later requests after cache |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Astra gh | 4,114,307 | 4,036,269 | 78,038 | 28,298 | 24,944 | 53,094 |
| Astra MCP | 5,119,059 | 5,034,038 | 85,021 | 29,106 | 24,410 | 60,611 |
| Sol gh | 7,051,799 | 6,910,928 | 140,871 | 26,021 | 25,705 | 115,166 |
| Sol MCP | 7,543,245 | 7,401,543 | 141,702 | 24,398 | 20,337 | 121,365 |

## MCP change relative to gh

| Model | Session time | p95 | Input minus cache | Output | Quality points | Depth points |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Astra | -3.5% | -0.7% | +8.9% | +2.9% | +0.075 | +0.067 |
| Sol | -10.7% | -18.2% | +0.6% | -6.2% | +0.133 | +0.050 |

## Audit

[Verification and method](verification.md) · [Agent summaries](summary.csv) · [Questions by agent](agents.csv) · [Matched differences](deltas.csv) · [Provider counters](requests.csv) · [Actions](actions.csv) · [Per tool](tools.csv) · [Payload estimates](payloads.csv) · [Answers](answers.txt) · [Blind reviews](verdicts.txt) · [Grades](grades.csv) · [Interrupted attempts](interrupted.csv)


## Where the difference came from

[Follow-up analysis, design review and replay measurements](follow-up.md) · [Response size audit](wire-audit.md) · [Astra paired review](astra-pairs.md)

**Astra.** MCP saved 534 input tokens after cache on the first requests of the 30 turns. Later requests added 7,517, leaving 6,983 extra. Questions 2, 3 and 25 accounted for 3,994 of those net extra tokens. These involved revisiting file selectors, a Flask commit continuation, and four history actions on one PR. MCP was faster on 17 questions and used less uncached input on 9. Quality improved on 6, fell on 3 and tied on 21.

**Sol.** MCP saved 5,368 first-request tokens and added 6,199 on later requests. It used fewer input tokens after cache on 17 questions, yet its total was 831 higher. Question 5 alone added 8,417. The Vue review asked for the body, files and patches with an explicit 48k budget. Two sizable tests appeared before the last implementation file. The next targeted read supplied that missing file. An evidence-preserving experiment would compare choosing paths from a file inventory first against reading full patches immediately. MCP was faster on 21 questions. Quality improved on 7, fell on 4 and tied on 19.

**Scope and views.** Agents shared the repository in 99 of 107 file calls. Repeating it per row would have added an estimated 1,972 argument tokens. Compact JSON estimates show that arguments shrank while replies grew. Astra saw 71,136 estimated MCP reply tokens versus 42,096 from shell output. Sol saw 100,390 versus 91,216. These counts cannot be added to provider totals. Of 237 file rows, 231 omitted the view, six requested compact and zero requested auto. The local auto savings therefore do not explain the benchmark results. Preserve exact evidence by default and test targeted selectors before considering different defaults.

**Reliability.** MCP had three failed actions against five nonzero shell commands. Astra and Sol each had one file lookup miss. Sol also requested PR-only fields on an issue search, then corrected the query. The valid PR sibling succeeded. Two of Astra's gh failures ended in grep misses. Both models hit the Zustand documentation move on gh. Sol also had a shell expansion error. Neither arm recorded an identical successful duplicate or an exact retry. Semantically similar requests can still overlap. The observer found 58 overlapping source lines for Astra and 164 for Sol among reads with known coordinates.

**Interpretation.** A high quality score can coexist with missing support for an individual claim. Both judges considered all material claims supported on only 7 of 30 Astra MCP and 9 of 30 Sol MCP answers. The 30 questions exercised all six GitHub readers. Neither agent chose the seventh default tool, artifactSearch. Its coverage comes from the separate end-to-end cases. No model switches, tool crossovers or context compactions were recorded. The two judges used 1,161,073 input, 531,584 cached and 51,102 output tokens, excluded from researcher totals.
