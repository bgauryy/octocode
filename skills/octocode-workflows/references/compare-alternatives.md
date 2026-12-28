# Compare alternatives

Use when the deliverable is a choice or a test of competing proposals. For an existing failure with rival causes, use [hypothesis checking](mental-models.md#issue-hunting-loop).

## Generate feasible options

1. State the decision, baseline, outcome, constraints and unacceptable regressions. Separate hard requirements from preferences. Keep unknown limits explicit.
2. If installed, use `octocode-brainstorming` to generate materially different options. Include keeping the current approach when feasible. Apply the same requirements to each. Reject an option with a concrete counterexample, or state the condition under which it would work.
3. Stop for ideas alone. If only one option survives, identify the binding constraint. Do not invent a second viable option.

## Decide what evidence would change the choice

1. Pass the surviving options, constraints and unresolved question to `octocode-hypothesis` when installed. For each option predict an observable result and what would rule it out. If the predictions agree, choose a different test.
2. Fix inputs, acceptance checks, baseline and units. Trace shared workers, caches, queues and data. Compare independent groups or verify a reset between runs. If both treatment and environment change together, leave attribution open.
3. Specify the deciding observation, what would count as a tie and when evidence would be inconclusive. For a design request, return those predictions with the plan and stop. Run only authorized checks.
4. Report which criteria each option met, what failed and what remains unknown. Select only on supported differences. If a missing observation could reverse the choice, give the next deciding check.

## Example

One build splits work and another runs sequentially. If splitting helps, its time advantage should persist with matched cache states. If a warm cache explains the gain, the advantage should follow the warm cache when run order changes. Compare both strategies with cold and warm caches on identical inputs. Check artifacts and resource limits before recommending either.
