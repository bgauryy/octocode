Load when applying the hypothesis protocol to a regression, or checking its methodological sources and limits.

# Hypothesis example and sources

## Latency regression


Observation: p99 latency rose after a deployment. Consider lock contention, allocation/GC behavior, host throttling and a timing artifact; several may coexist. Treat "remove the mutex" as a proposed action, not an explanation already established.

- **H:** lock contention contributes materially to p99 under the specified workload. **Rival:** host throttling explains the change and lock changes will have little effect when host conditions are held comparable.
- **Check:** include the last known-good revision when diagnosing the regression, then compare the current baseline with a semantically equivalent contention-reducing variant. Counterbalance order and verify the lock path changed; measure lock wait and p99 with a second timing method. Record allocation and host-pressure signals to detect confounding. A changed correctness guarantee invalidates the comparison.
- **Decision rule:** define benefit Δ = 1 − p99(variant)/p99(baseline) and choose margin δ from the user's requirement before new runs. If the planned interval lies wholly above δ, the benefit claim is supported; wholly below δ contradicts that benefit target; crossing δ is unresolved. A failed sensitivity control makes the test invalid. None of these outcomes alone identifies the cause: check the predicted lock-wait change and remaining rivals.
- **Next line:** vary contention while holding other conditions comparable, then replicate with an independent measurement or environment. Report what was measured separately from what remains inferred.

## Method sources and limits

These sources motivate the protocol; its engineering adaptation is a prescription to evaluate, not a demonstrated improvement in this skill:

- [Platt, Strong Inference (1964)](https://pages.ucsd.edu/~jjmoore/courses/Platt1964.pdf): alternatives, experiments that exclude candidates, clean results and iterative sub-hypotheses; not a guarantee that a unique explanation exists.
- [Mayo, severe testing](https://errorstatistics.com/2018/12/04/first-look-at-n-p-methods-as-severe-tests-water-plant-accident-exhibit-i-from-excursion-3/): a passing result warrants a claim only insofar as the test could reliably expose relevant errors; neither model agreement nor a nominal significance threshold establishes severity.
- [ASA statement on p-values (2016)](https://www.tandfonline.com/doi/full/10.1080/00031305.2016.1154108): interpret statistics with design, effect sizes, uncertainty and full reporting; a p-value is not a hypothesis's truth probability.
- [Center for Open Science, preregistration](https://www.cos.io/initiatives/prereg): distinguish planned and exploratory analysis and disclose deviations; preregistration and Registered Reports are different processes.
- [Cooke, Smith and Booth, SPIDER (2012)](https://research.manchester.ac.uk/en/publications/beyond-pico-the-spider-tool-for-qualitative-evidence-synthesis/): a qualitative/mixed-methods search framework; it does not itself establish causal identification or validate an engineering experiment.
