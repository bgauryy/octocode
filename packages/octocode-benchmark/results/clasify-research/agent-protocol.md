# Paired agent protocol

Keep the previous retrieval experiment fixed. Repeat the four independent-question pools only after the sampled records match every saved reference, category and text digest. Compare all BM25 and Jev scores. Retain changes and fresh counters. Never pass the expected categories or source IDs to Jev.

For the separate agent study, run a local Gemma 4 12B MLX reader at temperature zero with fresh messages per arm. Give it the same visible candidates, question and read budget twice. Alternate arm order within each group. The assisted arm always previews and runs one capped `clasify` evaluation and receives its scores as optional advice. Both arms must pick an item to open with `localFetch`. A deterministic verifier compares the opened record to the gold target. On a miss, allow one new selection with the failed option eliminated. No model judge. No tools capable of acting on instructions in candidate text.

- **Text** uses the first 12 held-out entries per category in each domain. Make 12 disjoint sets per domain by taking one entry at each offset from every category, in the original mixed order. Rotate the target through the six topics twice. Show the six titles or descriptions. Score the opened reference and its recorded category.
- **Image** uses eight four-bar PNGs with known values. Alternate tallest and shortest. Balance target positions. **Mixed** uses eight more with an explicit exclusion of the extreme. The eligible runner-up wins. Supply that rule as text with the same chart to the agent and as content alongside the image asset to Jev. Check the selected source value. Never expose values before selection.
- Report first-read hits, verified hits within two reads, discordant pairs, total reads, agent prompt and completion tokens, provider usage, estimated cost and elapsed time including preview, inference and reads. Warm the local model before timing. Exclude fixture generation. Retain failures. Do not choose prompts or cases after looking at outcomes.

This tests a forced scouting step for a constrained reader. It does not measure optional tool discovery, long-form synthesis or whether claims in the underlying papers are true. The task budget is an experimental control. Production research should follow the actual evidence and coverage requirements.

## Separate image control

Outside the agent comparison, use four pairs of charts. Change one blue bar to red in each positive case, once per position. For each image ask whether a red bar is visible. Request a box only on a yes (at least 0.7). Count unsettled scores as unresolved. Check the overlap of predicted and rendered rectangles using intersection over union, with 0.5 as the success threshold. Report calls and spend separately.

## Follow-up after reviewing the original pairs

Freeze the original trial. Replay a single change after a failed first read. If a supported choice or highest yes remains unopened, spend the second read on that record. Otherwise keep the original second selection. Score against the stored records. No new inference or timing in this replay.

Test that rule live on eight fresh mixed charts. Keep the reader, questions, eligibility rule, ordering and two-read limit. Change the heights and separate the excluded bar and runner-up by two positions. Count deterministic reads separately from model selections. Keep this small follow-up separate from the 40 original pairs.
