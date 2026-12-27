# Greek philosopher council retest

**The council covered more of one engineering brief. The objective tests found no repeatable advantage over ordinary English.** The names remain optional.

| Prompt | Ten tasks in order | Same tasks reversed | Engineering checklist |
|---|---:|---:|---:|
| Ordinary English | 10 | 10 | 5/10 |
| Previous skill | 10 | 10 | 6/10 |
| Names alone | 10 | 10 | Unrun |
| New methods without names | 9 | 10 | Unrun |
| New methods with names | 10 | 10 | 8/10 |

## What changed

Three agents proposed procedures and challenged each other on the inference “both counters agree, so we can retire one.” Socrates questioned whether equal counts imply identical events. Archimedes constructed a shared omission and duplicate. Aristotle required independent expected contributions per event and bucket. That exchange became the [council exercise](../../../../../skills/octocode-reasoning/references/council.md).

The trials evaluated **one agent applying the procedures per answer**. The design discussion used three agents. The trials do not estimate the effect of running three agents together, biological activity, internal language, cost or latency.

## Exact-answer comparison

Each fresh agent read one packet with one [prefix](prefixes.json), a blank line and [the same exercises](tasks.txt). The named version uses the new skill body and council procedures without the worked example. The unnamed version removes the three role labels. The previous version uses the prior entry body. No additional references or computation tools were available after packet delivery. All agents used the same session defaults.

The first five assignments were shuffled. The second pass reversed both the assignments and exercise order while keeping the common output instruction first. No feedback or retries. Each exact JSON value earned one point. The prespecified threshold was at least one additional correct task over **both** ordinary English and the previous entry on **each** pass. The tie is inconclusive.

Run these commands from this directory to verify the [answer key](key.json), score the [responses](answers.json) and reveal the [assignments](mapping.json).

```sh
python3 key.py | diff - key.json
node score.mjs
node score.mjs --reveal
```

[Key construction](key.py) enumerates feasible states or candidate choices where needed. E and F use fixed logical answers. In E a successful lost run must have a receipt and cannot be audited because that would imply archival. In F the reported means give the sample ordering while the two changes always travel together. The scorer checks that the key earns ten and an empty answer earns zero.

Only G differed. Both BDEF and EFGHI cost 11 and cover every fault at least twice. EFGHI missed the specified lexicographic tie-break. The two orders repeat ten items, so the 20 answers per prompt cannot establish precision across 20 independent tasks.

## Engineering comparison

Three more agents received the same [planning brief](judge.txt) as the [first pilot](../followup.md) with the indicated prefixes, without the rubric. A fresh judge received the rubric and [anonymous answers](plans.md) before assignments were revealed. Each explicit check earned one point. The prespecified success criterion was a unique lead over both controls.

| Answer | Prompt | Checks earned |
|---|---|---|
| X | Council | 1, 2, 3, 4, 7, 8, 9, 10 |
| Y | Ordinary | 2, 4, 5, 6, 7 |
| Z | Previous | 1, 2, 3, 4, 5, 7 |

X alone explicitly checked the retry successor, reconstructed evidence against an independent fixture and tested a one-byte boundary. It omitted the UTF-8 encoding and proposed retrying an oversized row at the same position. That protects a strict cap but requires a higher budget to advance. The rubric rewards disclosing an oversized singleton and making progress.

This is one known brief, one answer per prompt and one blind judge. The score measures coverage of the chosen checklist. Different assumptions about the hard cap could change the scoring. The engineering comparison cannot separate the effect of method names from the procedures. It should stay separate from the original unblinded scores.
