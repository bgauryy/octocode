Load when a claim needs execution evidence, a source round stalls, or `deepen` reports a local validation action. Use the [protocol record](protocol-record.md) for fields and the [POC guidance](poc.md) for execution scope and cleanup.

# Choose and run the next validation

Choose a POC when the deciding claim is executable, a concrete result could change the decision, and existing execution evidence does not settle it. Use the smallest representative fixture or reproducer. A documented expectation or more quotations cannot settle a local runtime gap. For source-only facts or an unavailable executable, continue targeted research or name the missing prerequisite instead.

| Evidence state | Next action |
|---|---|
| Missing fact, baseline or required design input | Research or resolve that prerequisite; do not invent it. |
| Local test can distinguish the rivals; no result | Validate/preserve the protocol, then execute its authorized command. |
| Invalid POC or failed control | Repair the setup; revise and revalidate the protocol if its design changes. |
| Inconclusive POC | Inspect precision and rival predictions; change the design or measurement when useful. Follow the planned sampling rule; never repeat until favorable. |
| Both source directions found, verdict unresolved/conflicting | Assess applicability and run the discriminating check; source balance is not resolution. |
| Round adds no deciding evidence | Change query, instrument, design or evidence surface when that can resolve the gap; otherwise report the blocker and unresolved verdict. |
| Evidence meets the claim's standard and changes no remaining deciding uncertainty | Stop this claim within its tested scope; deliver the argument and limits. |

Before execution, identify the exact fixture/command, baseline, expected rival outcomes, controls, raw-result location and decision rule. Reuse authorized reversible local access. Ask only for a missing scope, spend or authority decision; an experiment needing unavailable production access remains unrun.

1. Validate the [structured plan](protocol-record.md), preserve its pre-run snapshot and keep the printed digest. The checker does not execute the command for you.
2. Run the smallest authorized check under `<run>/poc/<name>/`; preserve actual commands, versions, machine, raw outcomes and control results. Compare against the baseline under matching conditions.
3. Record the POC result against that digest and validate with `--previous-plan` pointing to the matching snapshot. An error means repair the record/design, not silently drop an inconvenient result.
4. Read `deepen` as a queue of unresolved decisions: `runPOC`, `repairPOC`, `refinePOC`, `research` or `assessEvidence`. Review the artifact and update all relevant rivals; a valid run may still leave the mechanism unresolved.
5. Return to the next discriminating check only while it can change the decision within available resources. Otherwise report supported findings, surviving rivals, the blocker and the exact next test. Never translate a stalled loop into a supported claim.
