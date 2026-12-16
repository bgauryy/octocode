# When people can change the outcome

Use game theory when each actor's best choice depends on what others do. Skip it for a fixed process with no strategic choice. A policy can change behavior as well as costs.

1. Identify the decision makers, available actions, timing, private information, constraints and what each values. Keep social goals separate from each actor's incentives. Use qualitative comparisons when payoffs are unknown.
2. Hold others' actions fixed. Can anyone do better by changing their action alone? A pure Nash equilibrium has no profitable unilateral deviation. It can waste resources, coexist with other equilibria or fail to predict observed behavior.
3. For sequential moves, work backward. Would an enforcer actually follow through? Can someone cheaply imitate a signal? For repeated interaction check reputation, retaliation, learning and noisy feedback. Test a simpler explanation such as a default or inattention.
4. Change one assumption about costs, visibility or information. Name the response that would overturn the recommendation or separate rival mechanisms.

## Brainstorm rules

Suppose every team labels builds urgent to jump a queue. Compare options under the same capacity and urgent-service constraint.

- Give teams limited priority credits. Spending now costs a future slot. Check for end-of-period bursts, account splitting and exhausted credits during a real emergency.
- Rotate guaranteed slots across teams. False urgency loses its advantage. Check for idle slots and urgent work trapped behind a long job. Consider releasing unused slots automatically.
- A threat to review every request is weak if no reviewer has time. Ask which design still works with the actual enforcement budget.

## Test the explanation

In simulated queues, independently switch the priority benefit and preselected urgent default on and off. Fix workload, severity and capacity. Classify urgency independently before observing labels. Randomize isolated queues or sessions and analyze at the assignment level. Tickets competing in one queue can change one another's outcomes. Check carryover between sessions and compare initial with learned responses.

Measure the share of routine tickets marked urgent. Strategic gain predicts more false claims with the benefit at fixed default. Inattention predicts more with the default at fixed benefit. Both effects or an interaction can occur. Monitor missed genuine emergencies and wait times. Check that participants understood the rules. Weak precision leaves the comparison open. Aggregate labels alone cannot establish intent.

## Optional payoff check

For a simultaneous two-player game with supplied or explicitly hypothetical utilities, run `node <skill-folder>/scripts/check-model.mjs --game <file.json>` using a matrix such as

```json
{"rows":["wait","claim"],"columns":["wait","claim"],"payoffs":[[[3,3],[0,4]],[[4,0],[1,1]]]}
```

Each cell gives row then column utility, higher is better. Both claim in the unique pure equilibrium although both would prefer mutual waiting. The checker enumerates mutual best responses including exact ties, up to 64 actions each. An empty list leaves mixed strategies open. Use representable numbers and check sensitivity to rounding. Never supply invented payoffs as data.

See Yale on [Nash equilibria](https://oyc.yale.edu/economics/econ-159/lecture-5), [credibility](https://oyc.yale.edu/economics/econ-159/lecture-15) and [repeated play](https://oyc.yale.edu/economics/econ-159/lecture-22), and [Holtz et al. on interference](https://doi.org/10.1287/mnsc.2020.01157).
