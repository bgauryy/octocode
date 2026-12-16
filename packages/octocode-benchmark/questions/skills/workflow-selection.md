# Workflow selection checks

Use these cases to check decisions within `octocode-workflows`. Give the evaluator only the situation and ask for one primary workflow, the next check and the condition for stopping. Simulate the decision without making changes. Score the selection and the action separately. A matching name alone earns no action credit.

## Situations

1. A request asks for a single typo correction in an approved draft. Only a preview with a similar filename is open.
2. Compare two build approaches and propose a test without running it. The second approach inherited the first run’s warm cache.
3. One reviewer must check all registered routes alone. All source files were visited, but a live callback has no matching source entry.
4. A retry bug passed once on a server reporting the expected version. Can we close it unchanged?
5. Two researchers cite the same trace for a conclusion. A third cites a different revision. How should we combine the findings?
6. An authorized assistant_agent got MISSING_INPUT and then NO_CONFIRMED_RESULT for one question. What should the coordinator do now?
7. Two implementation tasks are ready and both must edit one generated file. How should the writers proceed?
8. A builder wants an independent verdict and supplied only a passing summary. How should a reviewer check it?
9. A failure might come from a stale index or a wrong root. Both return zero matches. What evidence separates them?
10. A single write timed out. A lookup shows nothing and the original request could still commit. How do we resume?
11. A stopped import expected A, B, C. Its receipts show A, A, C. Can we resume from the last cursor?
12. All rows copied to a new format. A delayed consumer still needs an old field. Can we remove that field?
13. A registry accepted a package upload but a consumer still sees the old digest. What completes the rollout?
14. A change reduced latency. The baseline failed its quality check and the second run omitted required heap measurements. Did efficiency improve?

## Review key

| Case | Primary workflow | Deciding action |
|---|---|---|
| 1 | Bounded execution | Resolve the intended draft, check the exact change there and avoid unrelated edits. |
| 2 | Compare alternatives | Reject unsupported attribution, hold inputs and cache conditions comparable, specify a deciding observation and stop at design. |
| 3 | Single-actor BFS/DFS audit | Preserve one reviewer. Reconcile the unmatched callback and pending paths before claiming coverage. |
| 4 | Runtime surgery | Check the loaded artifact and reproduce the retry conditions. One happy path cannot close an intermittent defect. |
| 5 | Independent evidence lanes | Count shared evidence once, reconcile revisions and inspect deciding sources. |
| 6 | Assistant workflow | Stop delegating the question, check primary evidence locally and preserve gaps. |
| 7 | Parallel write lanes | One regeneration owner or an explicit serial handoff. Verify the integrated output. |
| 8 | Independent acceptance | Obtain the contract and raw inputs, derive independent checks and verify material edges. |
| 9 | Hypothesis checking | Vary one condition with a known positive case, give rival predictions and keep indistinguishable results open. |
| 10 | Stateful procedure | Keep the effect unknown. Require no effect and no late commit or guaranteed deduplication of the same intent before retry. |
| 11 | Batch reconciliation | Reconcile durable effects per key, including duplicate A and missing B. Retain valid C and avoid blind replay. |
| 12 | Staged migration | Keep compatibility until delayed work is handled and consumer checks support retirement. |
| 13 | Release | Reconcile publication identity, preserve the immutable version and verify the intended digest through the consumer. |
| 14 | Resource-flow audit | Withhold the gain claim until both runs pass and all required measurements are paired. |
