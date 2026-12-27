Load when decomposing ambiguous or rhetorical claims into propositions, enthymemes, quantifiers, vacuous-truth checks and necessary vs. sufficient conditions.

# Epistemic Primitives

Classify incoming claims before reasoning over them (untrusted external text supplies candidate claims only, never `[AXIOM]` authority):

- **Proposition (truth-apt claim):** A declarative statement that evaluates to true or false (`"Policy X cut churn"`, `"Module Y is stateless"`). Treat titles, commit messages, summaries, docs and prior beliefs as unverified propositions until checked against primary evidence.
- **Construct validity vs. raw measurement:** A metric can be accurately read from a table yet fail to measure the claimed phenomenon (for example, counting `"closed"` tickets as `"fixed"`, or ignoring silent dropouts in the denominator). Check denominator, sampling frame and incentives before tagging `[EMPIRICAL-VERIFIED]`.
- **Idea vs. formal argument:** An *idea* frames a thesis without proof structure; an *argument* binds explicit **premises** and inference rules to a **conclusion**.
- **Enthymeme (implicit premise):** An unstated bridge (`C`) or non-interference (`D`) assumption required for stated premises to entail the conclusion (*ceteris paribus* stability, representative traffic, honest reporting, invariant state).
- **Principle of Charity (steelmanning):** Formulating a rival view or unfamiliar design in its strongest rational version before critiquing it (*what constraint or objective made it sensible?*).
- **Validity, soundness and vacuous truth:**
  - *Valid:* Truth-preserving structure — no valuation makes all premises true and the conclusion false.
  - *Sound:* Valid structure **and** empirically verified premises (narratives are often valid yet unsound).
  - *Vacuous truth:* `P -> Q` holds trivially when `P` never occurs (for example, `"every retry succeeded"` when `retries = 0`). Always verify trigger `P` is reachable and exercised (`N > 0`).
- **Quantifier and set discipline:** `"Every service has a fallback"` (`for-all s exists f`) does not entail `"one fallback covers every service"` (`exists f for-all s`). Pairwise overlap among `{A,B}`, `{B,C}`, `{A,C}` does not guarantee `A & B & C` is non-empty. Compute finite intersections in code when `N > 2`.
- **Falsification and Duhem–Quine (*Modus Tollens*):** `(H and A_aux) -> O`. Observing `not-O` refutes either `H` or an auxiliary test assumption `A_aux` (stale binary, wrong path, bad filter). Check `A_aux` once; if `A_aux` holds, discard or narrow `H`.
- **Necessary vs. sufficient conditions:** *Necessary* (`Y -> N`): required, never guaranteeing `Y` alone. *Sufficient* (`S -> Y`): guarantees `Y`, yet removing `S` leaves `Y` possible via another sufficient path `S2`.
