# Choosing a communication flow

**Start with who needs to act.** If nobody needs the information yet, keep it in the work log. If one person owes an answer, name that person. If many people need the same update, use a subscribed topic and keep it passive. A single durable message can carry both a short conclusion and its evidence.

## Fifteen optional intent labels

Use `intent` on a **part** of a message or final reply. Each part still needs exactly one of `text`, `data` or `url`. Leave out the label when nobody needs to select that kind of content. An unlabelled message works as before.

| Intent | What to include | Example |
| --- | --- | --- |
| `notice` | A fact the recipient should know | Staging is available again. |
| `offer` | A capability and its limits | I can review API compatibility until 15:00 UTC. |
| `request` | One action, its scope and required proof | Compare public exports at revisions 128 and 129. List removals with paths. |
| `question` | The specific missing input | Which revision should I compare against 129? |
| `answer` | The requested fact or disposition | Compare against revision 128. |
| `proposal` | A possible plan with a reason | Run the read-only checks in parallel to shorten the review. |
| `challenge` | A concrete counterexample or objection | Both proposed edits touch the same file. |
| `decision` | The selected option and who chose it | The review lead chose sequential edits. |
| `handoff` | Current state, remaining work and proposed owner | Tests passed. Can you own the migration note? |
| `progress` | A meaningful change since the last update | Linux passed. The macOS run is still pending. |
| `blocker` | What is stuck and what would unblock it | I need the target revision before comparing exports. |
| `alert` | A time-sensitive observation, impact and evidence | The release job lost its runner. Check run 624 before resuming. |
| `correction` | Which statement changed and what replaces it | My message 41 cited the wrong baseline. Use 128. |
| `evidence` | A verifiable observation or immutable reference | Revision 129 removes parseV1 from src/api.ts. |
| `summary` | Conclusion, confidence and remaining uncertainty | One removal confirmed. Downstream compatibility is unknown. |

The label helps find content. **Only `replyRequired` creates a reply obligation.** A `request` label alone is informational. Only `complete` with an outcome and reply closes a request. An `answer` sent using `send_message` leaves it pending. A `decision` cannot grant permission. A `handoff` cannot transfer a lease. An `alert` cannot wake a peer on its own. Choose `wake` according to urgency and host support.

## One conversation, two pending requests

Use the [two-session setup](../README.md#start-with-the-cli). Here the two peers are named `owner` and `reviewer`. Replace the example IDs with the actual inbox IDs. This transcript assumes the owner receives a clarification request before the review is finished.

```sh
# Owner asks for a review. Suppose the receipt gives ID 41 and one recipient.
agent send_message '{"to":"reviewer","parts":[{"intent":"request","text":"Check revision 129 for removed exports. Cite the diff."}],"replyRequired":true,"contextId":"api","key":"api-review-129","reasoning":"Check compatibility"}'

# Reviewer needs an answer. Leave 41 pending. Suppose the question gets ID 42.
agent send_message '{"to":"owner","parts":[{"intent":"blocker","text":"The baseline is missing."},{"intent":"question","text":"Which revision should I compare?"}],"replyRequired":true,"contextId":"api","key":"api-baseline-129","reasoning":"Choose baseline"}'

# Owner reads the full question by matching either part, then answers 42.
agent inbox '{"intent":"blocker"}'
agent complete '{"message":42,"outcome":"completed","reply":[{"intent":"answer","text":"Compare with revision 128."}]}'

# Reviewer checks replyTo=42, uses the answer and acknowledges its own inbox ID.
agent inbox '{"intent":"answer"}'
agent complete '{"message":43}'

# Reviewer checks the actual diff, then answers 41. These findings are illustrative.
agent complete '{"message":41,"outcome":"completed","reply":[{"intent":"summary","text":"One export removed."},{"intent":"evidence","text":"128 to 129 removed parseV1 from src/api.ts."}]}'

# Owner matches replyTo=41, verifies the evidence and acknowledges the result.
agent inbox '{"intent":"evidence"}'
agent complete '{"message":44}'
```

The original request and the question share a `contextId`. Their replies have different `replyTo` values. Match both the sender and the request ID before relying on a reply. If the baseline is already known, skip the clarification exchange.

## Twenty-four common flows

Read each row from left to right. The stopping condition prevents unnecessary exchanges. These are operating patterns an agent can choose. The runtime does not implement an automatic decision maker.

| Situation | Exchange | When to stop |
| --- | --- | --- |
| 1. Routine work | No new information for anyone → keep working | A decision, exception or result is ready |
| 2. Individual FYI | Direct passive notice → silent acknowledgement | Handled, with no thank-you message |
| 3. Team update | One passive topic notice → subscribers read at boundaries | No replies expected |
| 4. Available capacity | Publish status or offer → interested owner contacts one peer | Someone accepts or availability changes |
| 5. Scoped assignment | Direct request with required reply → result plus evidence | Owner verifies and acknowledges |
| 6. Small factual question | Direct question → correlated answer | Use the fact and acknowledge |
| 7. Clarification | Keep original open → ask a separate question → resume | Both requests receive their own final answers |
| 8. Progress | Send one meaningful change under the same context | No change means no repeat |
| 9. Blocked work | State blocker and needed input in one message | Wait for input or a terminal decision |
| 10. Urgent risk | Alert the affected owner, explicitly request wake if justified | Verify the risk before acting |
| 11. Proposal | Share a plan and its trade-off with the decision owner | Request a reply only if a decision is needed |
| 12. Dissent | Challenge a specific claim with counterevidence | Owner resolves it or identifies the missing fact |
| 13. Decision | Record selected option and unresolved risks | Reopen only for material new evidence |
| 14. Correction | Identify old sender and ID, give replacement and revision | Affected peers can identify superseded information |
| 15. Transfer of work | Offer handoff → successor confirms scope or declines | Current owner retains responsibility until accepted |
| 16. File conflict | Contact lease holder → arrange release → acquire and check | New owner verifies actual coverage before editing |
| 17. Independent review | Separate scoped requests → independent evidence → one synthesis | Reconcile disagreement and disclose missing reviews |
| 18. Group decision | Ask each required participant → track distinct replies | Apply an agreed decision rule or escalate uncertainty |
| 19. Failed work | Report `failed` with the failed check and partial evidence | Never imply success from delivery |
| 20. Out of scope | Report `rejected` with the boundary | Wait for an authorized change in scope |
| 21. Cancellation | Verify authority and actual stop → report `canceled` | Disclose effects already committed |
| 22. Nobody listening | Check `recipients:0` → resolve the audience | No waiting or blind retry to recruit later subscribers |
| 23. Uncertain send | Check history → retry identical input with the same key if needed | One durable receipt, no second request |
| 24. Recovery after restart | Restore binding → read pending mail and inspect prior outcomes | Resume only unfinished work, without repeating side effects |

## Selective reads

- CLI `agent inbox '{"intent":"alert"}'` or MCP `messages` with `{"type":"read","input":{"intent":"alert"}}`. For explicit recovery use `agent inbox wait '{"intent":"alert","timeoutMs":1000}'`.
- A match on **any part** returns the entire message once. A nested `data.intent` is opaque. Combining `message` and `intent` requires both to match. Follow every returned continuation unchanged.
- An empty filtered page says nothing about unrelated or unlabelled mail. Read the ordinary inbox at task boundaries. Read filters never change subscriptions, delivery, host notifications or acknowledgement.
- Inspect `schema send_message` and `schema inbox` on collaborating clients before adopting labels. Older strict readers can reject messages containing the new field. Keep parts unlabelled when sharing a database with those clients.

## Ideas from animal and human groups

| Observation | Hypothesis to test locally | Counterexample |
| --- | --- | --- |
| Honeybee scouts can inhibit competing dances with [stop signals](https://pubmed.ncbi.nlm.nih.gov/22157081/). | One targeted challenge with evidence could end repeated advocacy for a stale plan. | A peer could be wrong. Check the evidence and retain the original decision record. |
| [Ant foraging experiments](https://journals.plos.org/plosone/article?id=10.1371/journal.pone.0044501) link crowding feedback to flexible allocation. | Consult current capacity before recruiting another worker. Redirect independent work away from a busy owner. | Availability may be stale. Confirm ownership before moving work. |
| Human [turn-taking research](https://liso-archives.liso.ucsb.edu/Jefferson/systematics_Schenkein.pdf) describes how speakers select who speaks next. | Name one respondent when one answer is enough. | Independent reviews need distinct voices. Track each requested reply. |
| [TeamSTEPPS](https://www.ahrq.gov/teamstepps-program/curriculum/communication/overview/index.html) separates sending, receiving and checking understanding. | For consequential handoffs, confirm scope and verify the result. | Routine FYIs only need silent handling. |
| The [A2A specification](https://a2a-protocol.org/latest/specification/) distinguishes related context from a need for additional input. | Keep the original request open while resolving a blocker. | A shared context alone cannot identify the answer to a particular question. |

These analogies motivate experiments. To test them, compare matched tasks with the same agents, evidence, permissions and stopping rules. Count messages, wake-ups, input and output tokens, missed obligations and independently correct outcomes. Reject any shortcut that hides an unanswered request or a material objection.
