Load when a change affects both transfer and computation and the test must distinguish their contributions.

# Isolate competing resource costs

Compare the original and proposed method on identical content in each condition. Choose a response such as milliseconds saved per job. Keep output quality and work constant. Changing a resource for only one method confounds the comparison.

| Comparison | Hold fixed | Prediction if fewer bytes matter | Prediction if less computation matters |
|---|---|---|---|
| Constrain the transfer rate | Compute budget | Savings grow as transfer slows | Little change in savings |
| Constrain compute capacity | Transfer rate | Little change in savings | Savings grow as compute slows |

These predictions assume the intervention affects the intended cost and the saved work lies on the critical path. Check effective rates, correctness and comparable inputs. Timing both stages can help diagnose a result but cannot replace a missing intervention. A small total gain can hide offsetting costs.

If interaction is plausible, run both methods at each combination of the two resource settings. Compare each effect within levels of the other and inspect changes in the contrast. See the [NIST factorial design handbook](https://www.itl.nist.gov/div898/handbook/pri/section3/pri3331.htm). Randomize order or block on changing conditions. A response to both limits can reflect mixed causes or interference. Neither response can mean inadequate sensitivity. If a factor cannot be varied safely or independently, test the feasible contrast and state which attribution stays open.
