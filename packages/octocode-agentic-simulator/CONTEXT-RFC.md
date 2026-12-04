# RFC for context layer and cache policy experiments

Status: Proposed  
Owner: Simulator maintainers

## Summary

Test prefix layout, warming, and context retention under equal work. The current engine represents system instructions and tool definitions as one cache block. That representation cannot test whether a schema edit preserves system-prefix reuse or whether a system edit preserves tool-prefix reuse. Add an opt-in split layout and compare it with the legacy layout.

## Features

| Feature | Consumer            | Observable change                                                     | Example                                              | Accepted by |
| ------- | ------------------- | --------------------------------------------------------------------- | ---------------------------------------------------- | ----------- |
| F1      | Harness author      | Independent system and tool cache identities and configurable order   | Mutate one layer without changing token counts       | V1          |
| F2      | Experiment operator | Equal-work measurements for first-token warming and context reduction | Compare latency, input cost and evidence retention   | V2          |
| F3      | Reviewer            | Scope, freshness and accounting coverage for every modeled layer      | Compare provider cache, memo, memory and checkpoints | V3          |

## Proposed design

Preserve the combined layout for existing flows. Select tools-first or system-first for controlled prefix tests. Assign stable layer identities independently from token counts. Compare cold traffic with protected warm traffic. Treat masking, offload and paid summaries as competing policies and require the same verified evidence before comparing cost.

Anthropic documents tools, system and message order for cache matching. OpenAI documents exact prefix compatibility and request-specific ordering. SGLang proposes longest-prefix scheduling over a radix cache. Its capacity and routing assumptions differ from the simulator's exact-prefix and TTL model, so test the admission heuristic in an expiring-prefix scenario. LLMLingua-2 evaluates learned prompt compression on downstream tasks, and Lost in the Middle shows that evidence position changes retrieval quality. The simulator can check declared evidence and cost, while a live grader is required for semantic quality.

## Tasks and rollout

| Task | What                                                      | Where                       | Serves     | Depends on | Done when                                             |
| ---- | --------------------------------------------------------- | --------------------------- | ---------- | ---------- | ----------------------------------------------------- |
| T1   | Audit layer identities and implement split prefix fixture | Simulator engine and schema | F1         | None       | Prefix boundary and scope checks pass                 |
| T2   | Run repeatable policy and layer cases                     | Simulator context campaign  | F1, F2, F3 | T1         | Results include negative controls and evidence counts |
| T3   | Record outcomes and limits                                | This RFC                    | F1, F2, F3 | T2         | Reproduction and decision are documented              |

The alternate layouts are opt-in. Roll back a trial by restoring the original flow layout and policy.

## Validation and success

- V1 (F1). Given equal-size system and schema edits, a second request reuses only the unchanged leading layer. A change in authorization scope or model prevents reuse.
- V2 (F2). Given identical workload and proof obligations, compare cache reuse, total cost and virtual duration for warming. Compare model admission and retained evidence for offload, masking and summaries.
- V3 (F3). Given working context, provider cache, tool memo, memory, artifacts and a checkpoint, independently check the window, fee and freshness rules. Fail the campaign if an invariant diverges.

## Open questions

Non-blocking (Q1): Provider serialization, real tokenizer counts and semantic compaction quality require provider captures and held-out runtime grading. Simulator maintainers own those calibration decisions.

## Layer audit and results

Reproduce with `node tools/context-campaign.mjs`. The campaign reports virtual time, modeled costs and structural evidence. It runs negative controls for cache identity, TTL and truncated evidence.

| Layer                                                                               | Check and observation                                                                                                                                                                                                                                             |
| ----------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| System instructions and tool schemas                                                | Tools-first retained 800 cached tokens after a system edit. System-first retained 1,000 after a tool edit. Editing the leading layer, editing both, or evicting the cache produced no hit.                                                                        |
| User instructions, steering, loaded material, handoffs, assistant output and errors | These enter the agent's ordered working blocks. Appends preserve any unchanged prefix. The window counts included input plus the declared output reserve. Retained reasoning blocks consume later context separately from billed reasoning.                       |
| Tool bodies, artifact previews, redaction and handles                               | The 5,000-token case blocked with raw tools. Complete offload and masking each retained one verifiable fact. A truncated artifact lost the middle fact even though the final model request fit.                                                                   |
| Summary and verification blocks                                                     | A late paid summary overflowed. At earlier pressure, a paid summary and masking both retained the fixture fact. Masking cost $0.00774, and the summary cost $0.02982 including its extra request. Verification adds context only when report tokens are declared. |
| Provider prompt cache                                                               | Hits reduced modeled cost without shrinking input. Scope, model, effort and changed leading schema blocked shared reuse. Request-start TTL yielded zero hits in the long-generation case, while completion TTL yielded 1,500.                                     |
| Tool-result memo and stored memory                                                  | The memo skipped one read execution. Memory recall was billed separately and inserted a working block. Provider eviction left both stores untouched. Source drift cleared the memo and left the stored memory stale.                                              |
| Artifacts and checkpoints                                                           | Provider eviction preserved artifact captures and the checkpoint. Source drift removed artifact evidence and left the checkpoint at an older revision.                                                                                                            |

| Equal-work fan-out  | Cached tokens | Virtual seconds | Modeled cost |
| ------------------- | ------------: | --------------: | -----------: |
| Cold                |             0 |            23.2 |    $0.145980 |
| Shared              |        15,470 |            23.2 |    $0.104211 |
| Completion barrier  |        18,870 |            25.8 |    $0.095031 |
| First-token barrier |        18,870 |            23.3 |    $0.095031 |

All four fan-out runs verified six facts. In a separate one-slot TTL case, cache affinity started a reusable request before a cold request, saved 1,500 input tokens from recomputation and lowered modeled cost from $0.02250 to $0.01845. Both schedules completed three requests in 6.6 virtual seconds. At a 2.5× cache write multiplier, the two-call warm example cost $0.01920 versus $0.01560 cold, despite a 1,500-token hit.

The best tested default for this workload is a stable prefix with complete artifact offload or masking, and optional first-token warming when compatible fan-out can reuse the prefix. Apply cache affinity within a priority class and measure waiting time under mixed load. Use semantic grading before adopting learned compression or native compaction. Test provider serialization, breakpoints and routing with real request captures before applying these cost estimates to an API.

## Sources

- [Claude prompt caching](https://platform.claude.com/docs/en/build-with-claude/prompt-caching)
- [OpenAI prefix stability](https://developers.openai.com/api/docs/guides/keep-prefix-unchanged)
- [OpenAI cache diagnostics](https://developers.openai.com/api/docs/guides/prompt-caching/diagnostics)
- [SGLang](https://arxiv.org/abs/2312.07104)
- [LLMLingua-2](https://aclanthology.org/2024.findings-acl.57/)
- [Lost in the Middle](https://aclanthology.org/2024.tacl-1.9/)
