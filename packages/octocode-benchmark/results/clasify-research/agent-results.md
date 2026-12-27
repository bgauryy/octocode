# When does clasify help an agent?

27 December 2026 · [Paired protocol](agent-protocol.md) · [Original retrieval study and sources](README.md) · [Tool routing guide](../../../../docs/OCTOCODE_CLASIFY.md#scout-by-tool)

**Scout large pools when the order of reading matters. Read short lists and simple charts directly.** On the repeated search benchmark, scouting saved 42 of 180 simulated reads. On 40 short tasks, a local reader verified one fewer result and took 32.7 seconds longer with forced scouting. Only three pairs differed on the final outcome. This small study cannot establish a general accuracy difference.

## Fresh retrieval run

All 480 GitHub descriptions and arXiv titles matched the stored IDs, labels and text hashes. We recomputed BM25 and repeated the six independent questions per pool with Jev 1.14.0. All BM25 vectors matched. The repeated classifier changed at least one score on 466 records. The table covers only the 240 held-out records, split across two pools. Average precision rose on all 12 topic searches.

| Held-out metric | BM25 | Original scout | Repeated scout |
|---|---:|---:|---:|
| Correct primary category | 138/240 | 204/240 | 207/240 |
| Mean average precision | 0.603 | 0.893 | 0.893 |
| Precision at 10 | 73.3% | 90.8% | 90.8% |
| Reads to find ten matches per topic | 180 | 139 | 138 |
| Estimated tokens in records opened | 2,758 | 2,249 | 2,236 |

On the repeat, GitHub category accuracy rose from 75/120 to 109/120 and arXiv from 63/120 to 98/120. BM25 took 0.154 s. The scout took 0.451 s to preview, 3.710 s live and 0.002 s to join. Six requests used 68,511 input and 28,164 output tokens, about $0.00288. The conventional ranking used no provider. These times exclude acquisition and reading. The two scout runs varied even with the same requested model, inputs and questions. Presentation edits alone cannot explain the difference.

## What the agent opened

Gemma 4 12B MLX ran locally through Ollama at temperature zero. Each arm started with fresh messages. Both saw the same candidates and could select up to two records through a constrained `localFetch` action. Only the assisted arm received live `clasify` advice. We alternated which arm ran first. A verifier checked the record actually opened against the source category or underlying chart value.

| Input | Pairs | First hit unaided | First hit assisted | Verified unaided | Verified assisted |
|---|---:|---:|---:|---:|---:|
| GitHub descriptions | 12 | 10 | 11 | 11 | 11 |
| arXiv titles | 12 | 9 | 9 | 10 | 11 |
| Chart only | 8 | 8 | 6 | 8 | 8 |
| Chart with a text exclusion | 8 | 7 | 6 | 8 | 6 |
| **Total** | **40** | **34** | **32** | **37** | **36** |

| Across 40 tasks | Unaided | Assisted |
|---|---:|---:|
| Verified only by this arm | 2 | 1 |
| Files opened | 46 | 48 |
| Local prompt tokens, including cached prefix | 8,233 | 10,571 |
| Cached prefix tokens | 4,772 | 5,384 |
| Local output tokens | 340 | 367 |
| Provider input / output tokens | 0 / 0 | 31,017 / 3,744 |
| Provider requests and estimated cost | 0 · $0 | 40 · $0.00130 |
| Wall time | 64.54 s | 97.22 s |

The assisted total includes 3.92 s of preview and 14.26 s of live classification. Timing reflects one shared development machine with prefix caching and varying load. Ollama used local hardware. Electricity and hardware costs were not measured. The two tokenizers have different units.

### Recovery after a failed read

Jev picked the right bar on all 16 original charts. In two mixed tasks the reader skipped the correct suggestion twice. The revised workflow checks the strongest eligible unopened suggestion after the first verified miss. In an **exploratory replay**, that changed two second reads and would have verified 38/40. The original 36/40 remains the observed assisted score.

On **eight fresh mixed charts** both arms verified 8/8. The assisted workflow opened the recommended record on all three first-read misses. It used 11 reads and 16.27 s versus 9 reads and 14.58 s unaided. Local prompt/output totals were 1,829/64 assisted and 1,890/70 unaided. Eight fresh calls added 6,568/528 provider tokens and about $0.00028. This follow-up tests recovery on synthetic charts. It gives no reason to require scouting on simple images.

### Presence and localization

Four chart pairs differed only in the color of one bar. Presence was correct on 8/8. The four absent cases triggered zero box calls. Of four returned boxes, **three** met the 0.5 intersection-over-union threshold. Overlaps were 0.792, 0.348, 0.898 and 0.810. The second box included part of the neighboring bar despite a presence score of 0.98. Verify the edges on the original image. This control took 5.91 s and 12 calls with 8,568/240 provider tokens, about $0.00036.

## Limits and reproduction

The reader selected among six texts or four bars. Those text sets contain 144 distinct references from the held-out pool. Each opened file contains a benchmark record. This measures source selection and verification against recorded labels. It does not test autonomous tool discovery, paper comprehension, free-form answers, OCR, photographs or complex screenshots.

The full repeat, agent pairs, follow-up, image controls and two initial image probes used 74 provider calls and 184,754 input tokens. Estimated spend was **$0.00776** at the [TypeSafe list price](https://typesafe.ai/pricing) of $0.042 per million input tokens with free output. The estimate excludes account-specific terms.

For offline scoring, see the [replay commands](README.md#sources-and-reproduction). The repeat files contain changed score vectors by original row index. The JSONL files contain selections, advice, known targets and measured counters. The replay reconstructs the task order, targets, permitted reads and retry choices.

For an authorized live repeat, start at the repository root with a built CLI and a scratch directory under `.octocode/tmp/`. Reconstruct the four input files using the [original sampling instructions](README.md#sources-and-reproduction). Set `D=packages/octocode-benchmark/results/clasify-research` and `T` to that scratch directory. The agent arms also need local Ollama serving `gemma4:12b-mlx`. Each command below sends public text or generated charts and the benchmark questions to TypeSafe. Approve data and cost first.

```sh
node "$D/run.mjs" --live-pools "$T"
node "$D/run.mjs" --live-agent "$T"
node "$D/run.mjs" --live-followup "$T"
node "$D/run.mjs" --live-boxes "$T"
```

Each run writes to a new directory printed on startup. Use `node "$D/score.mjs" --repeat="$RUN"` for a fresh pools directory. Pass a new `pairs.jsonl` to `score-agent.mjs` and add `--followup` for the fresh chart set. Pass a new `boxes.jsonl` to `boxes.mjs`. Keep the original observations for comparison.
