Load for context, retrieval, cache and tool checks in a [harness audit](audit.md). Apply only to relevant capabilities.

# Audit checklist

Use the audit verdicts and safety limits. Test only in authorized fixtures. Treat proposed failure examples as hypotheses until evidence establishes a violation. Report each fail as an [audit finding](answer-formats.md#audit-findings), which owns its fields and the proven-versus-candidate rule.

## Context and attention

- Compare request contents with the task. Test suspected excess by removing a block in a matched replay. Lack of a citation cannot prove the model ignored it ([attention](context-attention.md#attention-first)).
- Compare reads with the smallest sufficient evidence. Check whether unnecessary fetching displaced a required fact or exceeded the budget ([retrieval](retrieval.md#retrieval-techniques)).
- At the largest request, measured occupancy leaves the model's output limit plus tool-result room ([budget](context-budget.md#context-budget)); fail: a truncated output or a limit error in a trace.
- After the longest run or a compaction, the request still holds the objective, acceptance criteria and safety constraints, and two conflicting rules have a stated winner; fail: a missing constraint, or a collision no rule resolves ([context failures](context-attention.md#context-failures)).
- Each claim in the result names its source and revision; fail: a fact with no source, or an inference a summary turned into a fact ([grounding](grounding.md#grounding)).

## Caching and memory

- Compare sanitized prefixes and cache counters on matched requests. Attribute drift only after checking model, eligibility and expiry ([prompt caching](caching.md#prompt-caching)).
- Each store is named a cache or a memory; fail: a cache used as a permission boundary or as long-term memory ([prompt caching](caching.md#prompt-caching)).
- Each cache entry carries a version and an expiry; fail: an entry served after the thing it is keyed on changed ([caching](caching.md#caching)).
- Use synthetic identities and a private fixture. Check that the second identity cannot retrieve private data belonging to the first identity ([caching](caching.md#caching), [memory](memory.md#memory)).
- After a compaction, the agent names the next correct action and its supporting evidence; fail: a decision, constraint or pending item absent from the checkpoint ([checkpoint template](compaction.md#checkpoint-template)).

## Tools, MCP and skills

- For each close pair of tools in the served list, one sentence decides between them; fail: a pair with no deciding sentence, or a job stated in no layer ([set audit](tool-set-audit.md#set-audit)).
- Only skill names and descriptions load before a task matches; fail: a skill body or reference in a request whose task did not need it ([skill loading](tool-set-audit.md#skills-and-progressive-disclosure)).
- Use a mock executor to verify that invalid or unauthorized requests stop before dispatch ([schema](tool-descriptions.md#schema), [risks](security-risks.md#risks-and-mitigations)).
- Large collections are read through server-side filters, pages or ranges, and every `hasMore` has a reachable continuation; fail: an unbounded result, or a partial page reported as complete ([pagination](tool-results.md#pagination-contract)).
- Simulate an oversized result, an invalid argument, a cancel and a timeout for each tool family; fail: any reply without a typed result and a next step ([errors](tool-errors.md#actionable-errors), [pagination](tool-results.md#pagination-contract), [cancel and timeout](tool-design.md#mcp-server-design)).

Continue with the [routing, correctness, security and long-running checks](audit-checklist-operations.md).
