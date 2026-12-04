Load with the generation flow, for every project. Use these questions to make decisions at each step; record concise decisions, assumptions and evidence in the existing documents. They are not additional user question rounds.

# Follow the user journey through every step

| Step | Decide before moving on | Observable output / Exit check |
|---|---|---|
| 1. Understand | What outcome completes the user's task, under which constraints? Which answers already exist? | Brief, context, target and missing product decisions; ask only consequential questions. |
| 2. Validate PRD | Is the interpretation faithful to the request? Which features are Must, and what observable checks accept them? | [PRD](requirements.md) with feature/check IDs, scope, assumptions and blockers, using the RFC workflow. Technical choices remain provisional until researched. |
| 3. Choose starter | Which inspected base meets those features with the least risky adaptation? What unwanted services or missing gates does it bring? | Candidate comparison, pinned source, capability/gap map and compatibility evidence from [Octocode](octocode-quality.md). |
| 4. Design | Can someone enter, navigate, act, see the outcome and recover? What happens on refresh, Back, lost access or slow responses? | `design.md` links PRD features to journeys, states and data; apply [web quality](web-quality.md) and [state/caching](state-and-caching.md) where relevant. |
| 5. Plan | Which usable slice comes first? Does every Must feature have a task and an acceptance check? What does each gate actually cover? | `plan.md` names commands, dependency order and [build/artifact checks](build-quality.md); PRD tasks and sources trace, blockers resolved. |
| 6. Approve | Are product scope, starter adaptations, design and commands concrete and reviewable? Does recorded approval already cover them? | One review of the three artifacts. Reopen only affected decisions; do not repeat satisfied approval. |
| 7. Build | Does the scaffold baseline work? Are routes, imports, APIs and data changes connected through a real journey? | Baseline evidence, then first complete usable path and focused tests before expanding; source/caller evidence from Octocode. |
| 8. Prove | Do source checks cover the intended files, and does the delivered artifact satisfy PRD outcomes under success and failure? | Lint/types/tests/build, bundle/package/consumer checks, production runtime and relevant UI checks; evidence per target, failures and gaps named. |
| 9. Hand over | Can the user run it and complete the promised task? Which outcomes remain unverified? | Checked README/AGENTS commands and PRD acceptance evidence; completion status reflects required checks, not just compilation. |

## Critical journeys

Identify journeys by user outcome and consequence of failure, not by page count. For each, record entry/preconditions → action → system/data change → visible result → recovery, including navigation or resumption. A booking journey includes a capacity conflict and cancellation; a CLI journey includes invalid input, exit status and output consumers. Choose the cases the product actually needs.

Map every in-scope feature and navigation destination to a journey or an explicit supporting purpose. Detect orphan screens, placeholder links, duplicate state owners and actions without an observable result. Keep public, signed-in and privileged paths separate where their access differs.

## Handoffs and rework

`context/` owns source evidence; `PRD.md` owns product scope and acceptance; `design.md` owns design/interface decisions; `plan.md` owns commands, dependencies and verification evidence; the project owns implementation. Reuse feature/task/check IDs across handoffs instead of redefining requirements.

When a check fails, identify the earliest broken decision or boundary. A stale result after saving may require cache invalidation rather than a visual patch; a missing deep route may require server routing rather than another client link. Fix the owner, update affected callers and replay the failed journey plus affected checks. If evidence stops changing, report the blocker using the main flow's recovery rule.

On resume, read the documents, approval and actual files before replaying commands. Reconcile completed effects; do not rerun a scaffolder into a populated folder. A change of scope revises affected decisions and checks, not unrelated completed work.
