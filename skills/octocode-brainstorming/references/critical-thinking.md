Load when thinking a question through with the user, decomposing it or picking lenses for options. The proof bar and confidence are in [proof and confidence](proof-bar.md); independence, bias checks, critic checks and the debate gate in [judging](judging.md).

# Critical thinking

## Thinking with the user

For [thinking together](../output.md#think-together):

- The user's view first, including what they already ruled out.
- Refine each user idea before adding yours: its strongest form, riskiest assumption, cheapest test.
- Generate your options through [separate perspectives](phases.md#understand-and-diverge) before targeted search and label their origin. Only fresh contexts can isolate first responses from earlier outputs; successive passes in one context are not independent reasoning.
- To challenge a view, the user's or yours, name one or two specific ways it could be wrong. Demanding many reasons that are hard to find entrenches the first view ([evidence](method-evidence-challenge.md#consider-the-opposite)).
- Diverge, then converge: options without judging, then merge, cut, and rank against the user's criteria.
- Say what is still unknown.

## Decompose, then recompose

- Split into sub-questions that together decide it, each answerable alone and naming its settling evidence; mark each known, assumed, or to research.
- Right sub-answers can compose wrongly: in step 6, check that each part's conditions (scale, version, workload) hold together before recommending the whole.

## Challenge the ranking

Identify the assumption that favors the leading option most. Look for a case where it fails. If competing explanations fit the evidence, leave the cause open. A subjective consistency score cannot resolve it ([evidence](method-evidence-challenge.md#competing-hypotheses)).

Discard options that break hard constraints. Combine complementary mechanisms only when their assumptions fit together. Check whether another option is at least as good on every relevant criterion and better on one. When estimates are uncertain, try plausible scenarios and identify where the choice switches. Use minimax regret only with comparable payoffs and a reason to prioritize the worst missed opportunity. Never invent weights.

## Thinking lenses

Pick lenses that can change the decision; each becomes an option, a direction or a question inside one.

| Lens | Question | Typical evidence |
|---|---|---|
| Incentives | Who gains or loses, and how would each respond? | Pricing, licensing, governance, adoption stories |
| Base rates | How often do similar attempts succeed, across reference classes? | Surveys, postmortems, benchmarks, issue history |
| Mechanism | Why would it work; what must be true? | Specs, primary studies, source code |
| Failure cases | Where did it fail, under which conditions? | Incident reports, critiques, negative results |
| Adjacent fields | Who solved the same structure elsewhere? | Other-domain work, labeled analogy |
| Boundary condition | Where should this effect disappear or reverse? | Subgroup results, workload changes, version differences |
| Interaction | Which factors moved together, and what would separate them? | Factorial comparisons, ablations, stratified measurements |
| Inversion | What would guarantee failure, and does any option do it? | Postmortems, migration-away stories |
