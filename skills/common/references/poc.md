# Proof of concept (POC)

## When to run one

Run a small reproducible test when behavior, integration, timing or output quality could change the decision and existing evidence falls short. Use source evidence for source-only questions. Honor design-only requests.

## Establish authorization

Reuse authorization for in-scope reversible tests. If access, spending, installation, external effects or scope need a decision, explain the proposed command, location, cost, claim and deciding result. Ask only for that decision. Continue independent work and label blocked tests unrun.

## Run it

- Choose the smallest representative case. Record the expected result and what would refute it. For competing explanations or noisy measures, define rival predictions, assumptions, controls, sampling and stopping rules before observing results. Follow the owning skill’s experiment protocol when applicable.
- Use `poc/<name>/` inside the skill’s scratch folder. Keep project files untouched. Pin versions and record environment and commands.
- Inspect actual output or failure. Measure timing and uncertainty when speed matters. Check quality against the promised outcome. A smoke test establishes feasibility only.
- Stop on decisive evidence or the agreed limit. A deterministic counterexample may suffice. For invalid or inconclusive runs, preserve results, explain amendments and identify the next distinguishing check. Implementation needs its own scope.
- Release processes, servers and containers and remove temporary dependencies.

## Report it

Give the claim, observed result, deciding evidence, reproduction details and limits. Separate source evidence from execution. Explain whether missing evidence reflects an unrun test, invalid setup or inconclusive result. Use the skill’s verdicts. State which causes or other environments remain untested.
