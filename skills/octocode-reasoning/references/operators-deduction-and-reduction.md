# Deduction and reduction

## Pin the claim

Fix the domain and quantifier order. “Each job has an available worker” can count one worker twice. Concurrent jobs may need distinct workers.

## Prove or refute

- **Implication.** In `P → Q`, P suffices for Q and Q is necessary for P. Observing Q leaves P open. Chain to `Q → R` only if Q keeps its meaning and scope.
- **Counterexample.** Exhibit a reachable P with false Q. If P never occurs, a passing check gives no evidence about that branch.
- **Contradiction.** In classical logic, add the negated goal to consistent premises. Derive an explicit contradiction that depends on that negation.
- **Failed prediction.** If `H ∧ setup → observation`, a missing observation rules out the conjunction. Verify setup before rejecting H. Account for uncertainty in noisy measurements.

## Simplify without losing the constraint

- **Invariant.** Start with the smallest relevant case, including empty input or competing operations. Prove the property initially and across every allowed transition.
- **Reduction.** For `A ≤p B`, give a polynomial-time map with `x ∈ A ⇔ f(x) ∈ B`. A solver for B then solves A. To prove A hard, reduce a known hard problem **to A**.
- **Scope.** Restore the omitted constraint most likely to reverse the answer. If the mapping loses it, treat the simplified model as an analogy and check the original.
