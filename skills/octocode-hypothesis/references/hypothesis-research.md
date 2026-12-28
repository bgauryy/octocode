# Research a hypothesis across sources

Use this for a prior-work check, an external assumption or a claim about an implementation. The same routing applies to a quick search and a delegated plan. Keep the user's search limits throughout. Supplied material alone can establish a gap in that material. Leave wider originality open.

## Choose evidence for the question

| What could change the answer? | Where to look | What to bring back |
|---|---|---|
| Has anyone already tested the prediction? | `papers` for scholarly articles, replications and null results | Closest primary study, comparison, population or workload, outcome and uncertainty. Label abstract-only coverage. |
| Does it hold outside the study? | `web` for specifications, technical articles, benchmarks and postmortems | Original source, relevant version, failure conditions and the comparison that is missing. |
| Did something change recently? | `news` for leads, then the dated release, publication or primary record | Effective date and effect on applicability. |
| Does this implementation contain the proposed mechanism? | Use `octocode-research` when installed. Trace local code, package source or [GitHub](research-github.md#github) at the relevant revision. | File and lines, version or commit, actual caller and a path that bypasses the mechanism. Runtime effects still need measurements. |

Choose only relevant sources. For mixed claims, separate what the study measured from what the implementation does. Check whether the same mechanism, workload and baseline apply. If a condition differs, predict how it changes the result and test that boundary.

## Plan and retrieve

1. For exploratory reading, start with the mechanism and outcome, then try synonyms, prior implementations and the strongest competing explanation. Record what you saw before forming a confirmatory prediction. For deliberate tests, use the [plan](research-questions.md#research-plan) and [protocol](protocol-record.md) before fresh outcomes.
2. For a plan, run `node <skill-folder>/scripts/research-tree.mjs --plan <run>/plan.jsonl --routes` with the matching `--previous-plan` on revision or result. This previews every planned query, including completed work on resume. Select outstanding checks by claim id and direction. Each worker and surface gets distinct queries with their `uses`. A search direction describes intent. Classify findings by what they actually say.
3. Review terms before external calls. Keep private code, identifiers, unpublished data and secrets out of public queries. Use your own built-in web search first when available and permitted. Check original sources for supporting and contrary findings. For additional `papers`, `web` or `news` coverage, pass the reviewed `searchArgs` as separate arguments to [search.mjs](../scripts/search.mjs). Never evaluate them as shell code. Limit [providers](research-surfaces.md#vendors) when appropriate. If keys are absent or a provider fails, use another authorized source or host search and record any coverage gap. A failed request says nothing about originality.
4. For `github`, use the [repository routes](research-github.md#github) with repository and revision. For local material use `localSearch` → `localFetch` and trace callers with `lspSearch` where available, otherwise read the files directly. Cite supplied material and local paths directly. Keep these observations separate from public URL ledgers. A local experiment can use `queries:[]`.
5. Open primary results. Follow [verification](source-verification.md#validated-sources) for public quotes. Map each finding to the relevant claim ids. Multiple indexes, an article summarizing a paper and its preprint may all trace to one observation.

## Example searches

For a public question about the effects of batching, narrow the system and comparator to match the request. From the workspace root, these commands search configured providers and may consume credits.

```sh
node <skill-folder>/scripts/search.mjs --kind papers --query "request batching tail latency experiment" --query "batching latency low load slowdown"
node <skill-folder>/scripts/search.mjs --kind web --query "request batching production benchmark" --query "batch timeout p99 regression postmortem"
```

If the studies use saturated queues but the target code waits for a batch timeout at low load, test both load regimes. Check whether delay tracks the timeout or service time. If the code has no such wait, retire that explanation for this revision.
