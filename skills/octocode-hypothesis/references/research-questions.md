Load when writing a research question for yourself or a worker, or a plan row for `research-tree.mjs`.

# Research questions and the research plan

## Research question

A research question is useful when its answer can change the recommendation and the searcher can tell when it is answered. Fill every slot, whether you search yourself or brief a worker; a worker sees nothing else of the conversation.

Select a framing that fits the design; use its useful slots rather than forcing an acronym onto every question:

| Framework | Use | Slots |
|---|---|---|
| PICO(T) | Intervention, A/B comparison or system benchmark | Population/system, intervention, comparison, outcome, relevant timeframe |
| PECO | Observational exposure or condition | Population/system, exposure, comparison, outcome |
| SPIDER | Qualitative or mixed-methods inquiry | Sample, phenomenon of interest, design, evaluation, research type |

Use **FINER** as a proportional quality gate: feasible with available data, access and precision; interesting to the decision maker; novel in the sense of addressing a real knowledge gap; ethical/authorized; relevant enough to change a decision. Routine engineering validation need not be scientifically original. Record unmet prerequisites as gaps, not invented assumptions. SPIDER is a search framing, not an experimental validation standard ([original study](https://research.manchester.ac.uk/en/publications/beyond-pico-the-spider-tool-for-qualitative-evidence-synthesis/)).

Match wording to design: use descriptive or associative verbs for observations; reserve causal claims for designs with a justified identification strategy and explicit confounding assumptions. A before/after measurement alone does not establish an improvement caused by the change.

| Slot | Content | Example |
|---|---|---|
| Decision | The choice this answer feeds | Queue for a 5k msg/s job pipeline |
| Claim under test | One falsifiable sentence | Redis Streams keeps p99 under 50 ms at 5k msg/s |
| Supports / refutes | Observations bearing on this exact claim in matching conditions, including an inconclusive outcome | Matched workload measurements with uncertainty relative to the latency target; message loss is a separate claim |
| Context | Constraints, versions, scale, date window, out of scope | Redis 7.2+, one region, since 2024-01-01; managed services out of scope |
| Already known | Sources read and options ruled out; do not repeat them | Redis docs on consumer groups; Kafka ruled out for ops cost |
| Sources wanted | Primary types to prefer | Official docs, benchmarks that state their method, incident reports |
| Queries | At least one supporting and one disconfirming query ([wording](research-surfaces.md#write-queries)) | `redis streams p99 latency benchmark`; `redis streams message loss postmortem` |
| Output | What to return | Ledger path, or findings with exact URL and verbatim quote |

- One claim per question: split "is X fast and cheap" into two.
- Ask for an observation ("what p99 did X measure at 5k msg/s?"), not an opinion ("is X good?").
- Merge questions one source settles; drop a question whose answer would leave the recommendation unchanged.

## Research plan

The plan is the research tree as rows: each row is one claim, with the slots above. `node <skill-folder>/scripts/research-tree.mjs --help` lists the fields; this illustrative source-check claim remains unverified until researched:

```text
{"id":"C1","kind":"fact","question":"Do Redis Streams consumers acknowledge messages explicitly?","claim":"Consumers explicitly acknowledge processed messages using XACK","rival":"Delivery alone acknowledges each message","refutedBy":"The current primary documentation specifies automatic acknowledgement on delivery for this mode","worker":"W1","queries":[{"direction":"supports","surface":"web","text":"redis streams XACK consumer acknowledgment"},{"direction":"refutes","surface":"github","text":"redis streams consumer acknowledgment exceptions"}]}
```

Send each worker its original plan rows by the claim ids in `workers[]`. Add `--routes` to preview [paper, web, news and GitHub queries](hypothesis-research.md#plan-and-retrieve) by worker. Keep background reading separate from the evidence chosen to test a fresh prediction.

Classify every row as `fact` or `hypothesis`. A hypothesis requires the [protocol record](protocol-record.md); send that plan row to its worker. The checker enforces structure and recording consistency, while scientific adequacy still needs review. `deepen` follows missing, conflicting or unresolved verdicts and POC status; having both source directions never settles the claim by itself.
