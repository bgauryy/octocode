# Check an argument

Use for a thesis, proof request or disputed inference. Start with the strongest precise reading the evidence permits. Show a short argument, example or counterexample the reader can check.

## What is being defended?

- **Thesis.** State a contestable position, its scope and the reason the evidence supports it. For a recommendation, name the value or trade-off that justifies the choice. Give the strongest objection and a condition that would narrow or reverse the position.
- **Hypothesis.** Isolate a factual claim that matters to the thesis. Name the mechanism or relationship, conditions, baseline, predicted observation and assumptions. Give a rival under the same test, a weakening result and a result that leaves both open. Revisit the thesis after testing. A thesis can itself be empirical.
- **Theorem.** Fix the domain, definitions, axioms and permitted inference rules. Derive the conclusion, find a counterexample or identify the missing step. An axiom is a stipulated starting point in this system. Check its applicability to the real case separately.

Example thesis — reward verified resolution because users value lasting fixes. The empirical premise is that incentives improve resolution. A competing explanation is earlier closure without a fix. Compare independently confirmed resolution and same-window reopen rates. If closure alone rises, withhold the recommendation. Defining “resolved” as “closed” makes that metric incapable of settling the dispute.

## Stress the inference

1. Mark definitions, stipulated premises, observations, provisional assumptions and values. Identify what connects the premises to the conclusion. Restating the conclusion as a premise gives circular support.
2. **Deduction.** Try to make all premises true and the conclusion false. One such case defeats validity. Soundness also requires true premises. Check for inconsistent premises and impossible triggers before accepting a proof.
3. **Scope.** “Every team has some vendor” allows team A to use only X and team B only Y. It fails to establish a single vendor for both. Check universal versus existential claims, quantifier order, time and population.
4. **Conditionals.** If P implies Q, P suffices for Q and Q is necessary for P. Q alone cannot establish P. “Every retry succeeds” holds vacuously if retries are disabled. Require a reachable retry and a separate recovery check. A classical tautology such as P or ¬P holds on every valuation.
5. **Abduction** proposes explanations that fit. **Induction** generalizes from observations under sampling assumptions. Derive a risky prediction from each explanation. A failed prediction challenges the explanation together with its auxiliary assumptions and test setup. Use the [evidence standard](proof-protocols.md) for noisy outcomes.

## Check a shared choice

For each participant, list the options that satisfy their binding constraints. Keep unknowns open. If one choice must work for everyone, intersect **all** the lists. Verify any candidate against each list and against shared limits such as capacity. A poll can reveal constraints. Voting cannot make an infeasible choice work.

- **Individual feasibility.** A accepts only red and B accepts only blue. Each has a choice, but there is no shared color.
- **Pairwise feasibility.** Suppose three lists are {red, blue}, {blue, gold} and {gold, red}. Each pair shares a color. No color appears in all three. A disjoint pair would violate the premise here. See the [Washington University examples on intersections](https://www.math.wustl.edu/~sk/math310.10-05-2020.pdf#page=12).
- **A genuine common choice.** If all three accept blue and capacity suffices, blue works. A critique can confirm a sound conclusion. Respect special structure such as a single closed time interval per person, where the latest start and earliest end determine overlap. Allow for the required duration.

When the sets are unspecified, label the example hypothetical. It disproves a guarantee without establishing that the real participants disagree. A repair must keep every required participant covered. If splitting is forbidden, name the condition that must change instead.

## Optional finite check

For propositional formulas only, run `node <skill-folder>/scripts/check-model.mjs --logic <file.json>` on a file such as

```json
{"premises":[["implies","hit","fast"],"fast"],"claim":"hit"}
```

The counterexample has `fast` true and `hit` false. Use identifier strings for atoms, unary `not` and binary `and`, `or`, `implies`, `iff` arrays. Limit the input to 12 atoms and 128 total nodes. Check the translation with the reader's actual definitions. Quantifiers and temporal claims require a separate argument.

`tautology` and `contradiction` concern the claim alone. Zero premise models means inconsistent premises. Classical entailment then holds trivially, so the checker returns `entailed: null` to withhold a substantive verdict. For a top-level implication, `antecedentReachable` asks whether its trigger is possible under the premises. Real-world reachability still needs evidence.

See [Harvard on thesis statements](https://writingcenter.fas.harvard.edu/thesis), [Stanford on logical consequence](https://plato.stanford.edu/entries/logical-consequence/) and [forall x on truth tables](https://forallx.openlogicproject.org/html/Ch12.html).
