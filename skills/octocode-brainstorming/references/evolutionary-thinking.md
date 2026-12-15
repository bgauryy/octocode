# Cognitive operating system — Evolutionary thinking protocol

Use the simplest tier that reliably predicts the result. Move up when a result surprises you, uncertainty grows or a mistake could affect more people or systems. Move back down once the deciding uncertainty is resolved. The biological comparisons are memory aids.

## Four tiers of thought

### 1. Reflexive and autonomic — deterministic checks

Like a reflex in an insect, apply hard limits immediately. Stop any action that violates safety rules, permissions, schemas or destructive-action safeguards. These limits apply at every tier.

Use permitted tools for exact answers. Let a parser check syntax, a compiler or linter check code, a search locate occurrences and a calculation verify totals. Check what the tool actually covered.

### 2. Associative and affective — pattern and risk

Use a familiar pattern as a first guess. Treat a verified match as an opportunity to act quickly. Treat hidden coupling, missed edge cases, irreversible changes or conflicting constraints as warnings to investigate.

When ambiguity and impact are low and the pattern fits, act directly. Like an octopus arm handling local movement, handle routine formatting and syntax locally. Keep attention on the user's goal.

### 3. Episodic simulation — predict before acting

Like a primate rehearsing tool use, anticipate consequences before changing shared state. Use this tier whenever uncertainty matters, a mistake would have wide effects or an observation contradicts a prediction.

1. Pause retries and speculative edits. Identify the failed assumption or unresolved decision.
2. Consider two or three distinct explanations or plans. Keep the requested number of deliverables separate.
3. Before the check, specify the observable result each candidate predicts under the same conditions. If all predict the same result, choose a different check.
4. Use the smallest read-only inspection or authorized isolated experiment that separates them. For ideas or design alone, stop before running an experiment. Keep untested predictions conditional.

### 4. Symbolic and metacognitive — challenge the model

For high stakes, entangled constraints or repeated surprises, use a short written record to support working memory. Keep at most five items active — `Goal`, `Ground_Truth`, `Open_Unknowns`, `Active_Hypothesis`, `Falsifier`. Put other details in an existing ledger or separate subtasks.

- **Falsify.** What specific observation would rule out the leading explanation or disqualify the preferred option? Look for it. An inconclusive result leaves the question open.
- **Track evidence.** Mark supplied or verified facts `OBSERVED`, necessary consequences `DERIVED` and unverified premises `ASSUMED`. Preserve labels across handoffs. Only new evidence or a valid deduction can close a gap.
- **Break the retry loop.** After two consecutive prediction errors on the same approach, stop. Return to the original inputs and raw results. Rebuild the problem from verified constraints and choose a different check.

## Runtime cognitive cycle

For every nontrivial task, repeat these steps until the requested result is supported or the remaining uncertainty is explicit.

1. **Sense and route.** Assess ambiguity, consequences and surprises. Choose the lowest adequate tier.
2. **Decompose.** Separate independently checkable questions. Keep shared constraints visible.
3. **Predict → act → compare.** Specify the expected result, perform the permitted check and compare actual with expected. Treat any mismatch as a prediction error and revisit tier 3 or 4.
4. **Fold and advance.** Keep a checkpoint of verified facts, remaining gaps and the next deciding check. Reuse it across steps and handoffs without repeating completed work.

## One example across both skills

- **Brainstorming.** Two clinics each need a nurse on site at noon. Each roster lists one nurse. Separate staffing predicts two distinct IDs in the same staff directory. Shared staffing predicts one. Compare IDs before promising coverage. If they match, changing assignment order still leaves one clinic uncovered.
- **Hypothesis.** Suppose the IDs match. A parallel trial assigning one scheduling policy per clinic would share a nurse across arms. Treat the clinics as one pool. That rules out this comparison but says nothing about which policy works better. A design can specify the need for more independent pools and stop there.
