Load to turn the request into a PRD, choose document depth, and check readiness before implementation.

# Requirements and proportional planning

Restate the users, problem, desired outcome and constraints. Separate user requirements, detected facts and assumptions. Give each in-scope feature an `F` ID and example; each acceptance check a `V` ID with Given–When–Then behavior. Rank priorities and exclusions. A starter's features do not expand the request.

Trace critical journeys as entry/preconditions → action → data change → observable outcome → recovery. Check applicable first-run/empty/setup, normal use, persisted return, cancellation/failure and upgrade/exit paths; include invalid input and access conflicts. Map every feature/navigation destination to a journey or supporting purpose. A service also has startup/request/job/shutdown paths; a CLI/TUI has pipe and terminal modes. Ask only about consequential ambiguity; a complete request needs no extra confirmation round.

## Choose document depth

Start with [PRD.md](../assets/prd.md). A small CLI, library or bounded app can keep the full decision and execution record here. Fill relevant sections concisely; omit optional sections that add no decision. The feature/task/check trace, commands, approval and evidence remain required at every size.

| Detail | Compact PRD location | Split when |
|---|---|---|
| Journeys, data/API, layout/tokens/states | Proposed design | Substantial visual/interface detail, multiple surfaces/platforms, or a separate design review warrants [design.md](../assets/design.md). |
| Starter coverage, exact commands, versions, env and task order | Tasks and rollout | Multiple packages/services or a long execution sequence warrants [plan.md](../assets/plan.md). |
| Acceptance, gate applicability and results | Validation and success | Keep acceptance definitions in the PRD; link detailed execution evidence from the plan/context. |

Split only the section that needs it, not automatically both documents. Keep the PRD's summary and links; move detailed content instead of duplicating it. Retain IDs across files. A scope change can expand the documents without restarting completed research or requiring a separate approval just for formatting.

Keep short source findings in Sources. Save attachments, longer research or rendered evidence to `context/` when needed; one source index suffices. Refer to the relevant PRD section as “design” or “plan” in this skill's guides unless a separate file exists.

## Use the RFC skill

When installed, load `octocode-rfc-generator` for framing, alternatives and feature/task/check trace. Use this workflow's `PRD.md` destination; do not create another `RFC.md` for the same decision. Its required sections remain in the PRD even when details move out.

Initially mark it `Proposed`. Product behavior can be concrete while technical choices remain unresolved. A planning-only deliverable may retain labelled assumptions and blockers with their deciding evidence; execution readiness requires resolving them. After starter research, complete `T` tasks, prerequisites, planned paths, dependency order and sources. Run `node <rfc-skill-folder>/scripts/rfc-trace.mjs <generation-folder>/PRD.md` when installed; resolve ID, coverage, ordering and link findings. Inspect whether each check actually observes its feature's outcome.

If unavailable, use the bundled template and manually check F → T → V coverage, dependencies, sources and blockers; record that automated trace was not run. No installation is required. A passing trace proves structure, not user intent or functioning code.

## Ready and complete

All in-scope features have tasks and acceptance checks; the chosen base fits them; product and technical decision blockers are resolved; commands and effects are concrete. Execution details may remain open with owners and resolution triggers. Reuse existing scope approval or review the assembled proposal once; record it and set `Accepted`.

After execution, record each required check as passed, failed or not run with evidence and target/build identity. Required unverified outcomes prevent `Implemented`; report the blocker. Scope changes must preserve the user's Must features or obtain their decision, never silently discard them to fit a starter.
