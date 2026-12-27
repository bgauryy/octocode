# Does clasify help a researcher find sources?

27 December 2026 · Live TypeSafe calls · [Frozen design](protocol.md) · [Questions](topics.json)

**Latest study.** The [fresh GitHub and arXiv benchmark](fresh/README.md) covers 720 new texts and 32 original images. The primary agent verified 49/56 directly and 54/56 with a scout attempt. All six gains came from image matching. See the [earlier rerun](agent-results.md) for the previous 40 pairs. The original measurements follow.

**Use independent questions when several sources may be relevant.** On 12 held-out topic searches, `clasify` increased mean average precision from **0.603 to 0.893**. To find ten matching sources per topic, the simulated reader inspected 41 fewer records, a 22.8% reduction. The classifier added about 0.85 seconds of computation and 96,675 provider tokens. A small set of exact hits is still a good reason to skip it.

## Held-out comparison

The same 240 records were searched in two pools of 120. Each topic had 20 matches. The reader checked labels in rank order until ten matched. The numbers below measure discovery, not the truth of a final written answer.

| Metric | BM25 without clasify | Independent Noul questions | Reciprocal rank fusion |
|---|---:|---:|---:|
| Correct primary categories | 138/240 (57.5%) | 204/240 (85.0%) | No category prediction |
| Mean average precision | 0.603 | 0.893 | 0.813 |
| Precision at 10 | 73.3% | 90.8% | 93.3% |
| Recall at 20 | 59.6% | 85.0% | 70.4% |
| Records inspected for 120 confirmed hits | 180 | 139 | 133 |
| Excerpt tokens inspected, o200k_base | 2,758 | 2,249 | 2,104 |

Average precision is the mean precision at the ranks where relevant records occur. Each topic contributes equally. Fusion uses both existing rankings, adding reciprocal ranks with constant 60. It led at depth ten on this split. It lost to independent questions on the prespecified metric, so use it as a candidate for a new shallow-reading experiment. See [reciprocal rank fusion](https://cormack.uwaterloo.ca/cormacksigir09-rrf.pdf).

| Corpus | BM25 accuracy | Clasify accuracy | BM25 mean AP | Clasify mean AP | Inspections before → after |
|---|---:|---:|---:|---:|---:|
| GitHub | 75/120 | 107/120 | 0.630 | 0.905 | 79 → 72 |
| arXiv | 63/120 | 97/120 | 0.576 | 0.881 | 101 → 67 |

All 12 held-out topics improved in average precision. GitHub Distributed Systems still needed 17 inspections for ten hits versus 12 with BM25. Keep the exact search results. A classifier can misorder or overlook matches. Across category predictions, both methods got 125 right, only the classifier got 79 right, only BM25 got 13 right and both missed 23. The highest BM25 score tied on 73 records and the highest Noul on four. Giving equal credit across ties yields 57.2% and 85.4% respectively.

### Ratings by research task

These ratings use ten times held-out average precision, rounded to one decimal. They describe the order of the full reading list. They do not measure the quality of a later synthesis, execution or release decision.

| GitHub topic | BM25 | Clasify | arXiv topic | BM25 | Clasify |
|---|---:|---:|---|---:|---:|
| Configuration | 7.9 | 10.0 | Information retrieval | 5.6 | 9.9 |
| Database | 5.4 | 8.3 | Computation and language | 3.6 | 7.7 |
| Distributed systems | 6.0 | 7.2 | Computer vision | 5.7 | 8.6 |
| Logging | 5.1 | 10.0 | Robotics | 6.2 | 9.0 |
| Messaging | 4.4 | 8.8 | Databases | 8.0 | 9.1 |
| Testing | 9.0 | 10.0 | Software engineering | 5.3 | 8.5 |

## Time, tokens and cost

| Held-out run | Local BM25 | Six independent questions | Choice plus fit, exploratory |
|---|---:|---:|---:|
| Provider calls | 0 | 6 | 6 |
| Input tokens | 0 | 68,511 | 78,807 |
| Output tokens | 0 | 28,164 | 20,364 |
| Estimated provider cost | $0 | $0.002877 | $0.003310 |
| Preview, both pools | — | 132 ms | 169 ms |
| Scoring CLI, both pools | 101 ms | 814 ms | 967 ms |

One timing per pool using the local Node CLI, summed sequentially. Model calls include launcher, transport and display-page joining. Independent question queues took another 1.6 ms locally. The baseline timing ends at the score matrix. Preview times count the final input check for each run. Exploratory planning probes, dataset acquisition, manual inspection and drafting are outside the timer. These measurements are workload examples, not latency percentiles.

The model requested was `jev-1.14.0`. The multi-page replies supplied usage but did not echo a separate model ID. We used `each:true`, `view:"details"` and all display pages. All 120 units in each pool returned answers. No paid retries were necessary. [TypeSafe's public standard price](https://typesafe.ai/pricing) was $0.042 per million input tokens with free output. Estimates exclude account-specific rates. No invoice was inspected. We have no counter for host chat tokens or cache reads. Reader tokens count only the inspected descriptions or titles, once per question, using gpt-tokenizer 4.1.2, o200k_base. Do not subtract reader tokens from provider tokens.

The primary comparison, including development, consumed 136,998 input and 56,328 output tokens in 12 calls. The additional exclusive-label experiment consumed 157,590 input and 40,728 output in 12 calls. **Total estimated provider cost was $0.012373 for 24 calls.**

## Which workflow changed?

- **Find evidence.** First narrow by exact terms. When semantic differences matter, use separate [Noul questions](https://docs.typesafe.ai/primitives/noul) for the desired result and the strongest objection. Keep unmatched items in the inventory. The development set favored this method (mean AP 0.836 versus 0.557 for BM25 and 0.760 for fusion) before opening the holdout.
- **Route to one category.** An exploratory [Choice](https://docs.typesafe.ai/primitives/choice) and independent fit question correctly assigned 219/240 forced labels (91.25%). The helper reserved 17 for review because their fit was below 0.7. Of the remaining 223, 205 were correct (91.93%). The fit question asks if any label applies. It cannot guarantee the selected one. Every benchmark example belonged to a known topic, so rejection of out-of-scope inputs remains untested. This follow-up used the same holdout after the primary comparison. Validate it on fresh data before relying on the gain.
- **Check everything.** When the task requires completeness, carry all references and reconcile them. Never turn a low probability into evidence of absence. No benchmark here measured a change in the quality of a final report.

The [worked example](../../../../skills/common/references/rank-sources.md) runs in Get Started, Research, Brainstorming and Workflows. The [shared scout guide](../../../../skills/common/references/scout.md) covers exact fallback and evidence checks.

## Sources and reproduction

The study used 240 repository descriptions from the [pinned Awesome Go list](https://github.com/avelino/awesome-go/blob/058cfa344905945b518e1f9e71750dadc25369da/README.md) and 240 paper titles from the [arXiv API](https://info.arxiv.org/help/api/user-manual.html). The sample spans 12 editorial or author-assigned categories. Overlapping topics, one GitHub ecosystem, a recent slice of 2024 submissions and the balanced label distribution limit generalization. No full papers, repository code, private context, answer labels or source identifiers were sent as candidates. No external judge was used.

From this folder run these offline commands with Node. They require no credentials.

```sh
node score.mjs --topics
node choice.mjs
node score.mjs --repeat --topics --leads
node score-agent.mjs
node score-agent.mjs --followup
node boxes.mjs
```

The `--leads` check walks the [shared helper](../../../../skills/common/scripts/rank-sources.mjs) until no strong suggestion remains. In the repeat, 412 of 480 records scored at least 0.7 on one or more questions. Each appeared once across successive batches. All 480 remained in the rankings. This tests queue behavior. It does not count a suggestion as verified evidence.

Each domain and split JSON stores acquisition-independent run counters and ordered rows of source ID, label, text SHA-256, reader token count, BM25 vector and Noul vector. Vector order follows [topics.json](topics.json). A GitHub ID names the repository linked from the pinned section. An arXiv ID includes its version. The choice files use the same row positions with chosen index, fit and probability vector. The replay keeps no source prose, credentials or provider request IDs.

To rebuild the input, save the pinned README as `go` in a scratch directory. For each arXiv topic XX, save the first 200 Atom entries from `https://export.arxiv.org/api/query` as `XX.xml`. Use `search_query=cat:cs.XX AND submittedDate:[202401010000 TO 202412312359]`, `sortBy=submittedDate`, `sortOrder=descending` and `max_results=200`. Space requests at least three seconds apart. Run `python3 sample.py <scratch-directory>` and compare ordered references and digests before reuse. The live feed can change. New snapshots need a new benchmark.

For each pool use the [shared helper](../../../../skills/common/scripts/rank-sources.mjs) with the frozen texts and six Noul questions named q0 through q5 locally. Keep the generated batch keys intact. The live runner checks the reply against the same plan before extracting scores. The offline replay builds fixtures from saved score vectors using source digests as unique placeholders. The primary live runs allowed nine requests per pool and used three. The exploratory runs used the pair in [choice.mjs](choice.mjs) and capped each pool at three requests. Rerunning a live evaluation requires fresh authorization for cost and data sharing.
