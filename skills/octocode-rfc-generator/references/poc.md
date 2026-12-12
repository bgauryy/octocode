# Proof of concept (POC)

A POC is a short, throwaway run that shows whether a technical claim holds on a real machine: it works, how long it
takes and how good its output is. Sources say what should happen; a POC shows what does.

## When to run one

Choose a POC when an executable deciding claim remains unresolved, a concrete result could change the decision, and existing execution evidence does not settle it: behavior, performance, output quality or integration. Sources can describe expectations while leaving a local execution gap. For source-only facts, research instead. When execution needs unavailable production access, data or credentials, report the missing prerequisite and keep the claim unrun.

## Establish authorization

Reuse existing authorization for an in-scope, reversible check. Ask only when scope, spend, access or effects remain unresolved; describe the concrete proposed run with:

| Field | What to state |
|---|---|
| Claim | The one deciding claim it tests and the result that would refute it |
| Run | What it installs, calls or executes, and where |
| Cost | Expected time; money, quota or paid API calls; network access; anything it installs |
| Measures | Works or fails, timing, and the quality check (sample output, error rate, a comparison) |

When a decision is required, offer "run it", "skip it" and "change scope". Without that answer, continue independent work and record the claim as unverified by execution.

## Run it

- Run the smallest representative fixture or reproducer that can settle the claim within the authorized scope and resource limits.
- Before outcomes, record the claim, rivals' predictions, assumptions, controls, outcome rules and stopping rule. Use the owning skill's hypothesis protocol when supplied; a feasibility smoke test cannot establish a workload-wide performance benefit.
- Work in a `poc/<name>/` folder inside the skill's scratch folder, never the user's project files; pin versions; record the exact commands, versions and machine.
- Measure what was promised: success or failure with the real error, the planned timing estimator and uncertainty when timing decides, and a quality check on real output, not only an exit code.
- Follow the declared stopping rule, not the first favorable run. A deterministic counterexample may settle a universal claim immediately; noisy estimates need the planned sampling. Never extend a POC into the implementation.
- For an inconclusive or invalid run, choose the next discriminating check or repair the setup; preserve old results and explain protocol amendments. A stalled loop leaves the claim unresolved, never supported by exhaustion.
- Release everything it started (processes, servers, containers) and delete installed scratch dependencies when done.

## Report it

A POC result is execution evidence for that environment only. Report the claim, the commands, the versions, what
worked, the measured timing and quality, controls, uncertainty and what it does not cover (scale, other platforms, edge cases). Apply the owning skill's claim statuses; distinguish supported outcomes from an established mechanism. Keep source evidence beside execution evidence and label unrun, invalid or inconclusive tests explicitly. Empirical survival is bounded corroboration; reserve proof for completed formal arguments under stated premises.
