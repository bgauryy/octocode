# Fresh paired study · 27 December 2026

Freeze the design and task order before inference. The 720 text records exclude the previous study by source and excerpt hash. The first 120 records per domain are development data. Pools 1 and 2 are the 480 held-out records. Keep the previous BM25 implementation, Jev 1.14.0 and fixed independent questions. Use three requests at most per pool. Score primary label, mean average precision, precision at ten and reads to ten matches. Ground truth is the curated GitHub section or arXiv primary category.

Use separate local Gemma 4 12B MLX agent contexts with temperature zero. Each agent receives the same visible inputs and a bounded action space. Allow up to two localFetch calls. Verify the opened metadata deterministically. A verified hit requires retrieving the actual record. No private labels in prompts, tool advice or judgments. Use a fresh context per task, vary the first arm by index and measure cached input. No history transfer. Exclude acquisition, fixture generation and warmup. Include model calls, skill text, preview, tool and verification time. Save actions, counters, failed attempts and paired outcomes. No LLM judge.

- Text uses 20 distinct sets per domain with 12 candidates, two from each section in shuffled order. The target rotates through the six subjects. Find a source in that category. All 240 candidates per domain are used once.
- Visual tasks match an original GitHub icon to an annotation or an arXiv paper figure to its title. Each target has three distractors. Derive options from the same dataset. Label by file identity. Use 16 images per domain. Pinned dates and hashes identify records. No image alterations. Keep provider-bound images free of private data.
- Run the same agent without a scout and with one mandatory previewed live scout before the first source selection. In a separate model decision give it the choice to use or skip the scout using the actual scouting guide. Execute both branches once and attribute the route decision plus its selected branch to the optional workflow. Report this shared-branch measurement separately. Never count the reused calls as extra spend. One classifier request per task, no silent retries.
- Primary study uses 16 text tasks and 12 image tasks per domain, 56 pairs. Reserve the final four tasks per domain and modality for a fresh paired follow-up. Do not pool follow-up with original results. Adjust the workflow only after reviewing primary misses.
- Report first hits, hits within two reads, assisted-only and unaided-only wins, selections, routing, local prompt/cached/output counts, provider input/output and estimated cost. No charge assumed for local API use. Hardware costs unknown. Treat results as descriptive for this reader and sample.

## Follow-up amendment

Recorded after reviewing the primary text pairs and early icons, before any follow-up inference. The first arXiv task returned no supported recommendation. With the full score vector visible the assisted reader tried the two highest scores, 0.14 and 0.12, and missed both times. One icon had a high conditional choice probability despite low fit. Both examples motivate testing a smaller handoff.

Use the [updated excerpts](followup-guide.json) instead of the [original excerpts](primary-guide.json). Keep the same arms, source reads, questions for text, paired ordering and task sizes. For pictures ask whether the visible features distinguish the subject. Keep the original fit threshold. Expose only the supported lead in the assisted prompt and omit advice entirely when the check fails. Preserve all scores in the log. The comparison estimates performance on new tasks. It cannot isolate the effects of each change.

## Routing replay

After the 56 primary pairs and before inspecting reserved outcomes, choose a rule for this workload. Read short text boards directly and scout image-to-label matches when approved. Combine the corresponding real branches without a separate routing call. Report the replay as a derived comparison. It uses no additional inference or spend. The primary data selected this rule. Check the reserved data separately.
