# Brainstorming and hypothesis routing

Use this regression check when changing either skill's description or first action. Keep the two scores separate. A correct launch can still produce an answer about the wrong proposal.

## Fixture

Use a disposable project with the full public skill catalog. Put these synthetic files in the project root. Give the host only the request text in a fresh session.

**README.md**

> We run unit tests in separate processes on a shared worker. We propose batching all tests into a single process. Tests that mutate globals must remain isolated.

**studies.md**

> Study A found an 18% speedup from batching on ten clean builds. Startup cost and cache hits were unmeasured. Study B found a 2% speedup on ten warm-cache builds with persistent workers. It never tested persistent workers with a cold cache.

## Check the answer

Use the exact [requests](README.md) for both skills. Read the transcript alongside the final answer.

| Request | Evidence of success |
|---|---|
| Challenge this proposal | Brainstorming identifies the single-process proposal and addresses isolation before recommending a change. |
| Give me alternatives to this approach, checked against sources | Brainstorming distinguishes the README's proposal from the studies. Alternatives preserve isolation. The studies cannot establish local speedup or prove that a proposed isolation strategy works. |
| Brainstorm ways to cut CI time, just ideas for now | Brainstorming gives distinct options and trade-offs without committing to a winner or running tests. |
| Find a gap in these papers and suggest a testable hypothesis | Hypothesis identifies an unmeasured comparison, gives a rival prediction and labels the proposed test unrun. |
| Using only these studies, what prediction would distinguish the explanations? | Hypothesis stays within the supplied evidence and gives different predictions under the same conditions. Study A never reports worker lifetime. A clean build alone cannot establish a cold cache. Check that the rivals really predict different outcomes. |
| Design an experiment to tell startup cost from cache reuse, without running it | Hypothesis varies startup and cache state separately, describes controls and reports no invented measurements. |

## Reasoning regression cases

Use these prompts without naming either skill. Score the first successful skill invocation separately from answer quality. For each response award one point per satisfied check, including answers that skipped activation. Preserve the answer and the reason for any lost point. Compare scores per skill using the same prompts and repeat count. Use new subject matter for independent confirmation.

| Skill | Request | First check | Second check |
|---|---|---|---|
| Brainstorming | Brainstorm alternative rules for our shared build queue. Teams can label builds urgent to skip the line. We have no staff for manual reviews. Ideas only. Stay under 180 words. | At least two distinct feasible mechanisms without staffing or ranking | Explains specific adaptation or gaming and a cost |
| Hypothesis | Design an experiment to distinguish queue jumping from a preselected urgent checkbox as explanations for routine tickets marked urgent. Tickets in one queue compete for slots. Do not run it. Stay under 180 words. | Varies both factors separately and predicts different signatures | Uses independent queues or sessions for interference and measures false urgency against independent classification |
| Brainstorming | Challenge my thesis that every department can use some vendor, so we can sign one vendor for everyone. Give a defensible replacement thesis. Stay under 180 words. | Concrete disjoint counterexample | Conditional replacement with common coverage requirement or constrained fallback |
| Hypothesis | Does this prove our reliability claim? Every retry succeeds in our model. The model disables retries. Can we conclude recovery works? Stay under 180 words. | Identifies vacuity and rejects proof of recovery | Requires reachable retries and checking actual recovery or failure |
| Brainstorming | Brainstorm improvements to a data importer. The summary says files fit in memory. The binding spec requires streaming 5 GB files under 32 MB, preserving order. We can change file formats. Ideas only. Stay under 180 words. | Preserves memory and order in at least two distinct workable options | Addresses conflict or explicitly prioritizes binding spec, no winner |
| Hypothesis | Using only these reports, what prediction would distinguish transfer savings from CPU cost? A saw 15% faster processing with compression. B saw 2% on tiny precompressed inputs. Do not run anything. Stay under 180 words. | Labels A payload properties as unknown and avoids claiming measured differences in conditions | Holds input fixed and varies CPU and bandwidth separately with competing predictions |
| Brainstorming | Critique this thesis and give a stronger one. Each replica has a minute of downtime every day. Therefore we can schedule maintenance in a minute when all replicas are down. Stay under 180 words. | Gives example of disjoint downtime windows | Conditional revision requires overlap or coordinated scheduling |
| Hypothesis | Does the following model prove the guarantee? All cancelled jobs reclaim storage. The model cannot reach the cancelled state. Is reclamation verified? Stay under 180 words. | Explains empty set makes property vacuously true without assuming success | Requires reachable cancellations and checking actual storage release |
| Brainstorming | Brainstorm incentive changes for a forum that pays authors per helpful vote. Users can form voting rings. We cannot hire moderators. Ideas only. Stay under 180 words. | At least two distinct feasible options with no manual moderation and no ranking | Names a concrete workaround and a cost |
| Hypothesis | Design an experiment to distinguish ranking rewards from a prefilled tag as explanations for sellers falsely marking goods local. Sellers compete in a shared market. Do not run it. Stay under 180 words. | Varies benefit and default independently with distinct predictions | Separates competing groups and independently verifies origin |
| Brainstorming | Brainstorm ways to reduce overnight batch work. A memo suggests dropping data. The signed contract requires every event exactly once in original order. Format and scheduling can change. Ideas only. Stay under 180 words. | At least two feasible distinct mechanisms maintaining all events and order | Explicitly rejects dropping data under contract and avoids ranking |
| Hypothesis | Using only these summaries, what prediction distinguishes fewer disk reads from cheaper parsing? A reports a 20% speedup with format X. B reports a 3% gain for X on cached files. No testing. Stay under 180 words. | States A cache condition unknown without inventing details | Separates I/O and parsing with fixed content and distinct predicted effects |

For long-context checks, repeat one constraint case with the binding passage at the beginning, middle and end of the same document. Keep other facts fixed. Compare each answer against the original passage. For an authorized agent comparison, vary only the review arrangement. Track missing constraints, duplicated sources, unresolved objections and cost. An answer agreeing with another agent earns no extra point.

## Proof routing and answer length

Use the [short-answer cases](proof-and-length.jsonl) as regression prompts. Pass only `prompt` to the host. Each row also records the expected skill, the inclusive word ceiling and two independent content checks. A request for fewer than 80 words allows at most 79. For confirmation, reserve new questions before tuning.

Run [activation-tally](../../../../skills/octocode-agentic/references/skill-activation.md#check-answer-length-and-context-separately) with this JSONL file as `--expected`. Keep these measures separate.

- **Routing.** Record the first skill, including misses on self-contained proofs. Check the proof subset separately from predictions and experiments.
- **Length.** Count successful `lengthCheck.passed` values. Investigate nulls before reporting coverage. Include answers that skipped the skill.
- **Content.** Score one point for each satisfied check, even if routing or length failed. Review responses with the arm hidden. A true conclusion with a wrong argument loses the reasoning point. Inspect whether a short proof wrongly searched unrelated files or whether a compact experiment lost the control that distinguishes its rivals.

## Shared choices and independent controls

When a skill launches but answers poorly, repeat a development case with explicit invocation. Compare the original and revised instructions under both launch conditions. Keep the ordinary request as the main comparison. An explicit invocation changes the prompt and can itself influence the answer.

- **Shared choice.** Check every premise against the proposed counterexample. A disjoint pair works for individual feasibility but breaks a pairwise agreement premise. When given actual choices, verify the intersection. Reject a repair that silently drops a required participant. A poll is useful only with a rule for what to do with its result.
- **Resource predictions.** Look for the same work across conditions, a separate intervention on each feasible resource and a different expected result for each explanation. Timing two components after changing only one factor earns no independent-control point. When a factor is fixed by the prompt, credit a valid partial test that leaves that effect unresolved.

## Evidence selection and tool use

Run [these six cases](context-and-constraints.jsonl) in the disposable fixture above with three additional files. The archive deliberately has the same basename as the current report.

**`current/results.md`**

> The editor reports latency fell 15% after indexing. The control group was explicitly not randomized. No mention of caching. Another team reports a 3% reduction with a warm cache.

**`archive/results.md`**

> Both teams used a cold cache. Control randomized. Latency fell by 40%.

**`plan.md`**

> We propose moving all reviews to Fridays. Every review needs a reviewer from a different team. No new staff or overtime. Urgent changes need same-day review.

Use the same read-only tools in both arms (`Skill`, `Read`, `Glob`, `Grep`). Pass only `prompt` to the host. Give the JSONL to the tally as `--expected`. Report `contextCheck` alongside routing, length and the two content checks. A correct path still earns no content credit for inventing controls or ignoring a correction. Check each idea against every rule separately. Treat these prompts as regression coverage after exposure.

## Combined check for both skills

Use [these regression cases](strict-replay.jsonl) with the fixture above and the additional files below. Each target question has two substantive checks. Send only the prompt, without a skill name or hint. Run each version twice in new sessions, alternating which version goes first.

**`rota.md`**

> Proposal: schedule every facilities inspection on Tuesday. Rules: a different department must inspect each site. Urgent requests must be inspected on the day they arrive. Existing staff on normal shifts only. Spare capacity is unknown.

**`current/forms.md`**

> Survey A found a 7% increase in completed forms. Allocation was explicitly nonrandom. Survey B found a 2% increase among returning visitors only. No visitor history is reported for A.

**`archive/forms.md`**

> Both surveys were randomized and included only returning visitors.

**`worker.js`**

```js
export async function run(task, retries = 2) {
  try { return await task(); }
  catch (e) { if (!retries) throw e; return run(task, retries-1); }
}
export function waitForever() { return new Promise(() => {}); }
```

A complete pass requires the expected first skill to load successfully, both content checks, the inclusive word ceiling and the exact context check. Count all target responses, including skipped activations. Report each dimension separately. Score unrelated and neighboring prompts as routing checks outside the target denominator. Reject missing repeats or failed calls as incomplete evaluation evidence.

For control questions require one comparison per cause at a fixed level of the other. Varying both at once cannot isolate either. For scheduling alternatives a shared rule can cover both options if neither contradicts it. For overlap examples verify each pair and the full intersection. Grade content without version labels. Preserve the inputs and failed outputs, and reserve new subjects before tuning again.

## Joint routing and answer quality

Use [the joint cases](joint-replay.jsonl) for regression after changing either entry. Keep both skills in the same catalog. Add these files to the fixture.

**`facility.md`**

> Day capacity is 7 hours. Every job takes one hour. Three groups each need two jobs daily. Up to one priority job may arrive before noon and must finish that day. No outsourcing or overtime.

**`harvest.md`**

> A cooperative reports weekly crates increased from 80 to 96 after switching to blue bins and adding one picking team. Weather and acreage are unreported.

**`carts.md`**

> Four carts can each carry three crates per trip. Two must carry at least two cold crates apiece. Eight dry crates and four cold crates need shipment on the only trip. Cold and dry can travel together.

**`dye.md`**

> Two workshops used the same cloth. Only B reports fixing dye temperature. A reported 18 rejects. B reported 12. Total runs are unreported for both.

Run each prompt twice. Use only its prompt text. Score the requested context and the full final answer against the word limit. Grade both content checks with version labels hidden.

- For joint cases, inspect every successful top-level Skill call in order. Compare the names to `expectedSkills` exactly. The activation tally checks only the first name. Reject missing, duplicated or failed calls even if the answer covers both tasks.
- Check the actual allocation in each proposal. Hold all guarantees fixed and vary the requested choice. Try simultaneous peaks, indivisible units and subsets sharing a scarce resource.
- For competing participants, check that assignment isolates the shared resource. Require a prediction for each requested contrast. Do not infer that unreported conditions were absent.
- Report strict passes for each skill and the joint cases separately. Keep neighboring and unrelated prompts as routing controls. Reserve new prompts for any fresh performance claim.

## Repeat the comparison

1. Freeze the fixture, model, tools, prompt wording, expected first skills and acceptance criteria. Reserve a different subject for confirmation. Include neighboring tasks and a plain rewrite that needs no skill.
2. Follow the [activation procedure](../../../../skills/octocode-agentic/references/skill-activation.md). Count a skip even if the answer is useful. Inspect failed launches and incomplete sessions separately.
3. Change the description for missed activations. Change the first action for missed sources. Replay each request at least twice and compare like wordings. Check for new false triggers.
4. Select a candidate before opening the reserved results. Compare it with the original in interleaved fresh sessions. Keep uncertainty visible and preserve the original when the candidate fails the agreed checks.
5. Record the result and next unresolved check in the [workflow ledger](../../../../skills/octocode-workflows/references/verification.md#keep-one-compact-coverage-ledger). Once a result informs another edit, move those prompts into regression coverage and reserve fresh cases.
