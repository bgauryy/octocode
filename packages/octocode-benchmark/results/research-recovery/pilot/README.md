# Package discovery pilot

**The researchers found the right source in all 12 answers. MCP used more input after cache on both models.** Three questions are too few to establish a speed advantage. Wall times differed by less than one second per model. Keep this pilot separate from the main 30 questions.

| Agent | Quality / 10 | Depth / 5 | Joint support / 3 | Seconds | Input | Cached | Input minus cache | Output |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Astra gh | 10 | 5 | 3 | 91.83 | 118,085 | 108,418 | 9,667 | 3,160 |
| Astra MCP | 10 | 5 | 3 | 91.02 | 142,146 | 128,463 | 13,683 | 3,085 |
| Sol gh | 10 | 4.17 | 1 | 86.68 | 150,612 | 133,286 | 17,326 | 2,758 |
| Sol MCP | 10 | 5 | 3 | 86.57 | 212,869 | 190,013 | 22,856 | 2,723 |

Each model and method started its own headless thread and local cache. Researchers saw [p-limit](../../../questions/G01.md), [Changesets](../../../questions/G10.md) and [Biome](../../../questions/G16.md) in order. All six MCP answers used artifactSearch. Judges saw [source checks](../../../answers.md) and anonymous answers. They could not inspect researcher traces.

## Where the cost came from

- **p-limit** accounted for 2,108 of Astra’s 4,016 extra input tokens after cache and 5,163 of Sol’s 5,530. Sol retrieved source and tests, then overlapping patches for the release and the fix. Astra fetched a 9,945-byte batch for the version bump, fix and issue. Start with the fixing hunk and its test, then fetch only the source lines still needed. Astra gh recovered from an unquoted URL parameter.
- **Changesets** supplied the release commit without the package directory. Both MCP agents received the new pinned manifest listing and neither invoked it. Both went to the correct directory directly. Each suggestion added 195 observed bytes. The separate live probe confirmed it reaches the right manifest. This supports its use as a fallback. Adoption and savings remain unproven.
- **Biome** supplied both commit and package directory. Both agents used the manifest and executable paths together. They read the full manifest and launcher. Try grouping only the platform selection, environment override and exit behavior alongside the manifest fields.
- **Citation sensitivity** affects Sol. Both judges questioned gh’s link to the npm storefront for Changesets, and one questioned Biome. The trace confirms the registry lookup and matching commit. The original grades stand. Counting the lookup as sufficient support would erase the apparent depth advantage. A missing built file in a pinned Git tree says nothing about archive contents.

## Previous binary

A separate pair of earlier MCP sessions used the [previous binary](../../research-value-30/README.md). Each was compared blind with the same candidate answers above. Count those candidate sessions only once. Astra’s earlier result was 11,747 input minus cache and 88.00 seconds. Sol’s was 20,307 and 80.67 seconds. Both were cheaper on that input measure and faster. Only Astra’s p-limit answer improved in the second comparison. The Changesets grades tied. Timing, provider cache and agent choices differed. This does not isolate the effect of the listing suggestion.

[Current sessions](summary.csv) · [Turn metrics](agents.csv) · [Paired differences](deltas.csv) · [Requests](requests.csv) · [Actions](actions.csv) · [Tool timings](tools.csv) · [Answers](answers.txt) · [Grades](grades.csv) · [Reviews](verdicts.txt)

[Earlier comparison](../change/summary.csv) · [Turns](../change/agents.csv) · [Differences](../change/deltas.csv) · [Earlier answers](../change/answers.txt) · [Earlier actions](../change/actions.csv) · [Earlier requests](../change/requests.csv) · [Grades](../change/grades.csv) · [Reviews](../change/verdicts.txt)
