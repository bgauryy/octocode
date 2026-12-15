# Sub-Agent Delegation & Metacognition (`assistant_agent`)

Use this workflow when the host provides `assistant_agent` and delegation is authorized. You are the sole user-facing orchestrator. The worker is fast, isolated and stateless, with read-only workspace and search access and no conversation history.

## 1. Meta-Thinking Triage

Run these checks in order before each call.

1. **Use deterministic tools first.** If an exact path, symbol, literal or regex match, AST/LSP query or CLI command answers the question directly, run it yourself.
2. **Keep coupled work local.** Keep the work on the main thread if the brief needs more than six sentences of background or the task requires tightly coupled, sequential state changes.
3. **Delegate when any of these conditions holds.**
   - Intermediate reads, logs or documentation would consume more than roughly 2,000 tokens of your context.
   - Two or more independent read or search paths can run concurrently. Issue separate calls in parallel.
   - An architectural trade-off, an unverified assumption about state or concurrency, or a repeatedly failing fix needs an independent challenge. Use `RUBBER_DUCK`.

Otherwise, continue locally.

## 2. Zero-Context Briefing Rules

- Give each call one bounded question and one explicit `output_schema`.
- Supply the exact identifiers and constraints the worker needs, including full file paths, symbol names, branch, environment and active exclusions such as `ignore vendor/`. Never refer to “the other file” or rely on earlier calls.
- For `RUBBER_DUCK`, present neutral constraints and competing options (A vs. B), or give the raw invariants. Ask what would disprove an option without revealing a preference.
- For `VERIFY`, supply the contract and raw inputs. Ask for an independent verdict, a deciding observation at the specified revision and any remaining gap. Withhold your conclusion.

## 3. Post-Return Reflection Loop

1. **Spot-check the evidence.** Verify critical `file:line` references, symbols and claims against primary sources at the relevant revision. If workers disagree, check the observation that separates their claims. Agreement on one shared trace counts once.
2. **Adapt the plan.** If `RUBBER_DUCK` or `VERIFY` reveals a broken invariant or a simpler valid approach, explicitly revise the plan before writing code.
3. **Repair a weak brief.** After one unhelpful return, retry only if a missing input, narrower question or different evidence source can change the answer. Otherwise investigate locally.
4. **Stop after two strikes.** Count `MISSING_INPUT`, `NO_CONFIRMED_RESULT` and low-signal responses together for each sub-problem, even across workers. After the second such response, stop delegating that sub-problem and use deterministic tools on the main thread. If the evidence still falls short, report the unresolved question and the missing observation.
