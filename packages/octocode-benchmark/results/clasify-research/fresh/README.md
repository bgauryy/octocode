# Does scouting change what an agent verifies?

27 December 2026 · [Design recorded before inference](protocol.md) · [Previous run](../README.md)

**Rank long lists. Read short text lists directly. Consider a scout for ambiguous image matches.** On 56 paired tasks a forced scout helped on six image tasks and lost one text task. The separate routing call cost more time than either branch. The [shared skill](../../../../../skills/common/references/scout.md) now puts the choice in the current read and keeps unsupported scores out of reader handoffs.

## What the agents verified

Each cell shows verified matches within two reads, then a rating out of ten equal to ten times that success rate. The direct and scout columns are independent runs. The optional column combines a separate model routing decision with the already measured branch. It is a replay, as is the fixed rule below. Neither adds billable provider calls.

| Primary tasks | Direct | Attempt scout first | Optional | First hit, direct → scout |
|---|---:|---:|---:|---:|
| GitHub descriptions | 16/16 · 10.0 | 16/16 · 10.0 | 16/16 · 10.0 | 14 → 15 |
| arXiv titles | 16/16 · 10.0 | 15/16 · 9.4 | 15/16 · 9.4 | 15 → 14 |
| GitHub icons | 8/12 · 6.7 | 12/12 · 10.0 | 9/12 · 7.5 | 8 → 11 |
| arXiv figures | 9/12 · 7.5 | 11/12 · 9.2 | 10/12 · 8.3 | 8 → 10 |
| Overall | 49/56 · 8.8 | 54/56 · 9.6 | 50/56 · 8.9 | 45 → 50 |

The agent selected scouting on 16/32 text tasks and 10/24 visual tasks. Of 48 supported recommendations, 41 matched a correct option and 33 were the agent's first read. On the 54 pairs where the classifier returned scores, direct reading verified 47, assisted reading 52. Both verified 46, only assisted verified six, only direct verified one and both missed one. These small samples support trying the workflow. They cannot predict the outcome for another agent.

| Primary workflow | Reads | Local input / cached / output | Provider input / output | Estimated USD | Seconds |
|---|---:|---:|---:|---:|---:|
| Direct | 67 | 29,286 / 12,551 / 490 | 0 / 0 | 0 | 192.63 |
| Attempt scout first | 62 | 31,672 / 7,354 / 331 | 67,122 / 8,556 | 0.002819 | ≥260.74 |
| Optional, model chooses | 66 | 56,303 / 11,893 / 883 | 28,192 / 4,212 | 0.001184 | 450.96 |
| Direct text, scout image matches | 62 | 28,312 / 7,528 / 390 | 29,922 / 1,452 | 0.001257 | ≥226.19 |

The fixed rule scored **55/56** on the primary tasks that suggested it. The [protocol amendment](protocol.md) specifies the subsequent check. For short text alone the extra scout took 144.52 seconds versus 109.96 and verified 31/32 versus 32/32. For images the comparison was at least 116.23 seconds versus 82.67 and 23/24 versus 17/24.

**Two previews passed and live classification failed.** Figure tasks 0 and 9 returned `invalidClassificationRequest`. The second reported HTTP 400 and zero usage. Both used direct fallback and neither was resubmitted. The first interrupted the runner. We repeated that task's local route and read, retained only the completed pair, and reused the next figure's successful receipt including preview and live time. The first rejection's elapsed time and usage are unknown. Totals cover completed trials and reported usage only. On successful pairs alone, elapsed time was 185.01 seconds direct and 246.31 assisted. Concurrent workstation activity, model cache effects and alternating order limit timing comparisons.

## Reserved check after the workflow change

All four GitHub descriptions, four arXiv titles, four icons and four figures were verified within two reads in each workflow. Every workflow therefore rates 10/10 at this depth. The first-read results and cost separate them. Keep this check separate from the primary run.

| Reserved workflow | First / verified | Local input / cached / output | Provider input / output | Estimated USD | Seconds |
|---|---:|---:|---:|---:|---:|
| Direct | 14 / 16 | 9,182 / 2,320 / 113 | 0 / 0 | 0 | 92.25 |
| Attempt scout first | 13 / 16 | 8,740 / 1,525 / 121 | 20,147 / 2,238 | 0.000846 | 103.61 |
| Optional, model chooses | 14 / 16 | 16,898 / 2,102 / 244 | 7,091 / 1,020 | 0.000298 | 192.34 |
| Direct text, scout image matches | 14 / 16 | 8,198 / 1,125 / 115 | 10,859 / 462 | 0.000456 | 96.27 |

The reader followed 14/14 compact leads. Eleven were correct. Three required a second read. With no confirmed advantage on these new tasks, keep source verification and use image scouting selectively. Figure 12 received HTTP 400 and reported zero provider tokens. Both arms verified it by direct inspection. The other 15 pairs also tied at two reads, with first hits of 14 direct versus 12 assisted. This small check cannot isolate changes to the guide, the amount of advice shown or the image fit question.

The archived excerpts record what each agent saw. The final guide further distinguishes matching similar images from reading simple charts. The fixed rule reuses measured branches. We did not run another agent trial on that last wording.

Across both phases and all six pools, **87 of 90 live attempts returned scores**. Reported usage totaled 292,978 provider input tokens and 95,286 output tokens, estimated at **$0.012305**. One rejection lacks usage. Both routing replays are excluded from spend.

## Ranking large pools

In the held-out comparison, independent `clasify` questions improved average precision on **24 of 24 searches**. Each search ranked a pool of 120 candidates with 20 matches. A simulated reader checked the source labels until ten matched. Scores below use ten times mean average precision. The read count spans all 24 searches and counts a source again when used for another query.

| Held-out task | BM25 alone | Clasify alone | Reciprocal rank fusion |
|---|---:|---:|---:|
| GitHub descriptions, rating | 5.6/10 | 9.1/10 | 8.1/10 |
| arXiv titles, rating | 4.6/10 | 8.0/10 | 7.0/10 |
| Overall rating | 5.1/10 | 8.5/10 | 7.6/10 |
| Primary category | 245/480 | 401/480 | Unscored |
| Precision at 10 | 63.3% | 91.3% | 84.2% |
| Recall at 20 | 49.4% | 79.2% | 67.7% |
| Reads for 240 confirmed matches | 618 | 272 | 319 |
| Excerpt tokens inspected | 9,687 | 4,514 | 5,104 |

The two individual methods uniquely got 28 and 184 categories right respectively. The highest score tied on 171 and six records. Using fractional credit across ties instead of the first maximum gives 244 and 402.5 correct. Fusion uses the same two rankings and a reciprocal rank constant of 60. It adds no calls. Keep lexical hits available as a fallback.

The four held-out pools took 201 ms for local BM25. Classifier preview, scoring and joining took 255, 1,382 and 3 ms respectively. Twelve provider calls used 137,004 input and 56,328 output tokens, estimated at $0.005754. Excerpt counts use gpt-tokenizer 4.1.2 with o200k_base. They estimate reading effort separately from provider use. The full six pools including development used 18 calls, 205,709 input and 84,492 output tokens, estimated at $0.008640. These are sequential workstation measurements. Acquisition and simulated reading time are excluded.

## Scope and sources

- **720 fresh texts** across 12 categories, 50% more than the earlier 480. The held-out set doubled from 240 to 480. We excluded prior source identifiers, arXiv versions of the same paper, repeated candidate IDs, duplicate texts and prior excerpt hashes. GitHub labels come from the [pinned Awesome Go sections](https://github.com/avelino/awesome-go/blob/38edc7d5736620a3f0eb32a69e65582cc3485252/README.md). Paper labels use the primary category from the [arXiv API](https://info.arxiv.org/help/api/user-manual.html) for the 2025 submission window. The sampling code records the exclusion filter. These curated labels can overlap. This tests discovery from short descriptions and titles. It cannot establish code correctness, paper quality or final answer quality.
- **32 original images** include 16 [OpenMoji icons](https://github.com/hfg-gmuend/openmoji/tree/122132b88b586f31f75e50794908a81c9718314e) and the first eligible image from each of 16 different [arXiv HTML papers](https://arxiv.org/html/2512.17389v1). The [image manifest](visuals.json) pins URLs and hashes. The task selects the matching annotation or paper title from four alternatives. An exact file hash supplies the answer. Some figures provide little distinguishing information. Titles and annotations may recur as distractors. Each target image appears once per arm.
- **Agent protocol** uses local Ollama `gemma4:12b-mlx` with temperature zero, constrained actions and fresh contexts. The guide excerpts were loaded from the research skill. Each reader chooses which metadata record to open through the Octocode CLI. The harness executes `localFetch`, checks the original label or hash and permits one more selection after failure. Each text board contains twelve shuffled entries including two matches. The two arms alternate order across tasks. This is a bounded agent experiment with one reader model. Neither arm writes a report or browses arbitrary websites.
- **Billing** uses [TypeSafe standard pricing](https://typesafe.ai/pricing) of $0.042 per million input tokens with free output for the requested `jev-1.14.0`. Usage comes from live replies. These estimates exclude local compute, electricity and account-specific discounts. Ollama token counts and TypeSafe counts have different tokenizers. Cached counts are reported separately as supplied by Ollama. Timings include model calls, preview, live tool execution and verification. They exclude warmup and preparing fixtures.

## Reproduce

Run from the repository root. Offline replay uses saved IDs, hashes, scores, actions and counters. It checks complete coverage, disjoint records, regenerated correct options, the two-read limit, skill hashes and valid advice. No API key is needed.

```sh
F=packages/octocode-benchmark/results/clasify-research/fresh
node "$F/score.mjs"
node "$F/score-agents.mjs" primary
node "$F/score-agents.mjs" followup
```

To reproduce the live workload, use a new scratch directory, the built local CLI, a configured TypeSafe account and the local Ollama model. The public feeds may change. Stop on a lock mismatch. Use the live commands only with approval to send the public data and incur charges for up to 90 provider requests. Run sequentially to avoid queuing on the same local model.

```sh
T=$(mktemp -d .octocode/tmp/fresh-study.XXXXXXXX)
python3 "$F/sample.py" "$T" --download --images
npm install --prefix "$T" --ignore-scripts --no-audit --no-fund gpt-tokenizer@4.1.2
node "$F/pools.mjs" --live-fresh "$T"
node "$F/score.mjs" "$T"
for phase in primary followup
do
  node "$F/agents.mjs" --live-fresh "$T" "$phase" github arxiv icon figure
  node "$F/score-agents.mjs" "$phase" "$T"
done
```

Pool rows store source ID, category, excerpt SHA-256, BM25 scores and independent Noul scores. The [GitHub questions](topics.json) and [arXiv questions](../topics.json) define vector order. Pool 0 is development. Pools 1 and 2 are held out. The agent logs store option keys, actions, routing, advice, counters and durations. No raw source texts, pixels, account identifiers or credentials are stored here.

On interruption, inspect the saved `.scout` receipt before restarting an agent run. A receipt containing only a key or a pool's `.pending` marker has unknown billing status. A completed agent receipt can be renamed with a `.reviewed` suffix after review. The runner checks its task key and reuses the original provider time. An unreviewed receipt stops the run.
