# Do Greek role names help engineering plans?

**No consistent advantage appeared.** The named prompt led by half a point in the first order and trailed by 1.5 points when the order reversed. Keep the names optional. This follow-up separates the labels from the procedures used in the [council pilot](../council/README.md).

| Same procedures | ABC out of 24 | CBA out of 24 | Mean out of 24 | Mean elapsed | Input bytes | Mean output bytes |
|---|---:|---:|---:|---:|---:|---:|
| Socrates, Aristotle and Archimedes with Greek names | 21 | 20 | 20.5 | 15.29 s | 2,664 | 2,686.5 |
| Plain procedure labels | 20.5 | 21.5 | 21 | 15.39 s | 2,558 | 2,742.5 |

## How to interpret the scores

The outcome was explicit coverage of engineering requirements. Each reply covered three plans, with eight binary checks per plan. The prespecified threshold for a useful label effect was a lead of at least one point in both orders. The same threshold in the opposite direction favored plain labels. Mixed results were inconclusive.

Two reviewers agreed on 94 of 96 checks. Both missed credit on the same item in **all four** thumbnailing plans. The plans listed metrics without predicting different observations for rival causes.

A better check would compare the same replay under both cache policies with one fixed decoder. If cache misses explain the slowdown, the slower policy should increase misses and fetching time. If decoder contention explains it, changing only the decoder at a fixed policy and matched hit rate should instead change queue delays. Trace both effects before assigning cause. This is an illustrative correction, untested in the trial.

## Reproduce the comparison

1. Give a fresh agent one [prefix](prefixes.json), a blank line and the common instructions and three [briefs](briefs.txt). Use ABC for one pair, then CBA for a fresh pair. Keep problem letters fixed. Both orders use the same briefs. Randomize which condition runs first and reverse that assignment for the second pair.
2. Allow only packet reading and answer submission. Use identical model defaults and one answer per packet. Record the elapsed time from packet delivery to submission. Preserve the [original replies and measurements](results.json).
3. Hide the assignments, reorder each answer into ABC and shuffle the anonymous reply IDs. Give two fresh reviewers the briefs, [criteria](judge.txt) and anonymous answers in opposite reply orders. Record one bit per check. Average the [two independent scores](grades.json).
4. Run `node packages/octocode-benchmark/results/reasoning-prompts/labels/score.mjs` from the project root. It checks prompt parity after removing role names, packet and answer byte counts, answer length, order and per-reviewer totals.

This comparison used four fresh answering agents and two fresh reviewers. It measures planning coverage on three synthetic briefs. It does not establish implementation correctness, ensemble performance or a general language effect. Times include tool and scheduling overhead. UTF-8 bytes measure text volume. Token usage and billing were unavailable. Latency and cost savings remain unproven.
