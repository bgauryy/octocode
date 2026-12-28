# Regression tests written by agents on Octocode modules

**The final skill scored 10/10 on the repository fault bank.** The original entry already detected every seeded regression. The measurable difference appeared in a separate follow-up. All three final ledger tests accepted a new metadata field while catching a missing dependency path. All six earlier tests rejected the added field.

| Measure | Original | First revision | Final follow-up |
|---|---:|---:|---:|
| Suites passing unchanged code | 9/9 | 9/9 | 9/9 |
| Task graph faults caught | 30/30 | 30/30 | 30/30 |
| Logic faults caught | 30/30 | 30/30 | 30/30 |
| Ledger faults caught | 30/30 | 30/30 | 30/30 |
| Fault detection rating | 10/10 | 10/10 | 10/10 |
| Accepted an additive field, unscored | 6/9 | 6/9 | 9/9 |
| Caught lost path evidence, unscored | 3/3 | 3/3 | 3/3 |
| Test source bytes | 48,962 | 50,483 | 52,342 |

The original and first revision tied on the held-out comparison. That leaves the hypothesis of better detection **inconclusive**. The final follow-up used fresh agents on the same tasks after the weakness was known. Its suites were 6.9% larger than the original set. Test length cannot establish execution cost or prompt efficiency.

Keep the explicit check for required fields in nested records. For the next independent comparison, use unfamiliar contracts that mix extensible output and strict schemas. Score both missed regressions and false alarms before looking at any submissions.

## What the agents actually did

Twelve fresh agents wrote 30 executable JavaScript suites against isolated copies of Octocode modules from commit `64ac3938cc4d4f2f1ef48b75928020d54523a973`. The three production modules matched that commit. They include the [workflow ledger](../../../../../skills/octocode-workflows/scripts/ledger.mjs), [task dependency checker](../../../../../skills/octocode-orchestrator/scripts/dep-graph.mjs) and [propositional model checker](../../../../../skills/common/scripts/check-model.mjs).

Each agent saw its [skill entry](entries.json), [instructions](instructions.txt), assignment and the actual modules with local dependencies. It could inspect the code and run its tests. Agents were instructed to work only in their assigned folders. Their briefs omitted the fault bank and other submissions. This tests an explicitly supplied skill on local engineering work. It does not measure automatic routing, live incident resolution or the effectiveness of a whole team versus a single engineer.

### Calibration and change

Three agents used the old skill to [test performance comparisons](calibration.txt). All passed the original and detected all ten planned changes. Two additional checks, introduced after reading the tests, revealed different problems.

- Two suites missed a rule that approved a failed candidate when its baseline also failed.
- Two suites failed on an extra metadata field even though no decision changed. This matters when additions are permitted by the contract.

Both exploratory probes are excluded from the scores. The revision asks for combinations of conditions, both sides of limits, downstream effects, unchanged controls and assertions on promised behavior. It also replaces the fixed four-check cap with an evidence-based stop and makes rival predictions explicit. The changes were frozen together before testing new work. The comparison cannot isolate any single edit.

### Held-out comparison

Three agents per version received the [same three tasks](heldout.txt) in matched rotating orders. Runs 1 and 4 started with the graph, 2 and 5 with logic, 3 and 6 with the ledger. Each pair included one old and one revised entry. Agents produced separate suites for each module. Each suite ran on the original and ten single-change variants fixed before calibration. The changes deliberately simulate plausible regressions. They are not claims of bugs in Octocode.

The [plan](protocol.jsonl) assigns zero to suites that fail the clean run. Otherwise each detected change earns one point. The benchmark rating is ten times detections divided by 90, rounded to one decimal. Only 90/90 and nine clean passes earn 10/10. There are 30 distinct held-out faults repeated across three agents per version, not 90 independent faults. This small sample can show where a suite missed behavior. It cannot establish universal reasoning quality.

### Targeted follow-up

After scoring, we added `metadataVersion` to the returned graph and logic objects and to each marked ledger record. Both versions tolerated the first two changes. All six ledger suites failed on the third. This probe assumes consumers allow additional fields. A closed schema would require a different test.

The [follow-up](followup.txt) replaced the general warning about incidental metadata with one concrete check. Compare the promised fields on every item, keeping evidence and required order. For instance, compare `marked.map(({line, row, from, via}) => ({line, row, from, via}))` with the expected items. Check separately that the affected input states changed. Use whole-object equality for exact schemas.

Three new agents each received the final entry and the same three tasks in rotating order. A separate control shortened each returned dependency path to its final row. It detects whether a suite could tolerate new metadata simply by ignoring the path. We ran it on all nine ledger submissions. Neither probe contributes to the score. The follow-up reuses known cases and cannot establish a gain on unseen work.

### Replay

From the repository root with Node 24.15 or later, run

```sh
node packages/octocode-benchmark/results/reasoning-prompts/repository/replay.mjs --check
```

The [runner](replay.mjs) checks [source fingerprints](sources.json) and runs the saved [suite code](suites.json) in new Node processes under `.octocode/tmp/`. Review that code before running it. The scratch directory separates files but does not sandbox execution. Each [fault](faults.json) must match exactly once. Independent [witnesses](witnesses.mjs) must pass on the originals and fail on every variant. Assertion failures and uncaught errors on changed behavior count as detections. Syntax, module resolution, signal and timeout failures abort the replay. No production source is edited.

Omit `--check` to print individual results, or add `--verbose` to see failure types. The saved [scores](results.json) and [assignment key](mapping.json) distinguish calibration from the final comparison. Source drift causes an explicit stop to prevent comparing different code.
