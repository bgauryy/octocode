# Octocode v20 navigation benchmark

**All 16 tools passed.** The short catalog now tells an agent where to find a symbol and how to resolve a dependency. The installed package served the complete navigation example only when its three tools were available. In the controlled read experiment, opening the two files directly was cheaper than choosing numbered results.

Run on 28 December 2026 from a working tree based on `12abdc422`, using the local sibling core. The host build and the npm-installed binary matched [SHA-256 `ee6ce7e75558`](run.json). Compare with the [previous local run](../local-43a275a0a8c0/run.json) and [published report](../../../../../docs/GH_CLI_VS_OCTOCODE_V20.md). These are tool measurements. The paid answer-quality study, blind reviews and historical 11-workflow transcript in that report were separate experiments.

## What improved

| Check | Earlier | This build |
|---|---|---|
| Short structure summary | Paths only | Paths, syntax and symbols |
| Short package summary | Keyword search | Ecosystem, resolution by name and keyword search |
| Starting from a known path | Start broad | Read directly |
| Caller query | Unclear context control | Help confines `contextLines` to the operations that accept it |
| Offline checks | 1,375 | 1,377 |
| Live checks | 434 | 434 |
| Combined MCP listing size across 14 tools | 35,604 bytes | 35,568 bytes |

[Current tool measurements](tools.csv) and [earlier measurements](../local-43a275a0a8c0/tools.csv) sum each listing separately. Structure and package entries shrank by 44 and 54 bytes. LSP grew by 62 bytes to clarify accepted fields. The other entries were unchanged in size.

The [contract check](contract-checks.json) compared 16 CLI query schemas, 16 output field guides, 101 presented variants and 93 selected schemas with generated data. All matched. The native MCP server listed 14 tools with matching input schemas. LSP adds the available language servers to its description. The graph CLI supplies the other two tools. The separate saved-graph server advertised six commands, which are outside the 16 tool ratings.

The [worked example](../../../../../skills/octocode-research/references/tool-flow.md#follow-one-use-with-localsearch-lspsearch-and-localfetch) found the call at `query-api.ts:365`, resolved `query-replay.ts:46` and traced the caller back to the same site. It then opened the index callback and the stale-cursor test together. The actual definition already contained its body. Reviewers confirmed the example disappears from GitHub History sessions and both npm operations succeed in preview.

### Cost of the guidance

[Static counts](discovery.json) compare the authored and generated sources at `12abdc422` with the working tree. Each pair is UTF-8 bytes followed by tokens, measured with `gpt-tokenizer@4.1.2` and `o200k_base`. Strings were measured directly. Arrays were serialized as compact JSON. Each row is an independent sample.

| Sample | Earlier tokens | Current tokens |
|---|---:|---:|
| 14 CLI summary strings | 278 | 277 |
| MCP discovery template | 128 | 133 |
| Opening of full instructions | 138 | 142 |
| 14 generated MCP definitions | 10,850 | 10,833 |
| Deferred routing text | 140 | 150 |
| Optional tool-flow guide | 642 | 1,150 |

The worked example costs 508 extra tokens when the entire guide is loaded. These figures cannot establish how often a model opens the guide or how many turns it saves.

### Should readers accept numbered locations?

The [navigation experiment](navigation.json) counted compact request and response bytes, including search, origin ID and labels. CLI and MCP agreed. The two target declarations each fill one file, allowing a path-only control that returns identical source. The selector is simulated and uses the same ordinary reader response once the resolved batch matches exactly.

| Layout | Search only, ordinary → labeled | One by path → simulated | Two by ranges | Two by path → simulated |
|---|---:|---:|---:|---:|
| Short | 417 → 481 | 562 → 678 | 806 | 728 → 826 |
| Nested | 534 → 598 | 718 → 795 | 1,001 | 923 → 943 |

The nested pair saved 58 bytes against explicit ranges but spent 20 extra bytes against the simpler path-only batch. Keep numbered selection experimental. Test declarations embedded in larger files before drawing broader conclusions. For reproducible steps see the [harness](../../../HARNESS.md#compare-navigation-requests).

### Warm navigation check

The [warm run](warm.json) used the same frozen binary as the [memory-only control](navigation.json). Each row started with an isolated home, workspace and executable. One search and five reads ran twice in the same worker. All 24 repeated requests and replies matched the first pass, including the unselected search hit. Each of the four workers then returned the new source after a same-size edit.

| Paths | Transport | First pass ms | Warm repeat ms | Request bytes per pass | Reply bytes per pass |
|---|---|---:|---:|---:|---:|
| Short | CLI | 3,153.58 | 102.81 | 394 | 1,235 |
| Short | MCP | 63.73 | 11.83 | 394 | 1,235 |
| Nested | CLI | 3,282.61 | 95.14 | 667 | 1,352 |
| Nested | MCP | 64.25 | 12.95 | 667 | 1,352 |

These are single observations for the complete six-call experiment, including the control reads. CLI timing includes launching the private executable. MCP timing starts after initialization. Compare each row with its own repeat. The worker PID stayed the same. That alone cannot establish a cache hit. Separate memory-only CLI calls reported zero provider requests and zero reused provider responses. See the [warm run instructions](../../../HARNESS.md#compare-navigation-requests).

#### Rebuilt binary

The [independent replay on `414f7baa5efd`](recheck.json) passed all 62 offline scenarios with 1,440 checks in 682 calls, including 163 cursor calls. All 328 provider answers came from disk. The live results below belong to the original build. The shared tree changed between builds, so these observations cannot isolate the effect of the navigation changes.

All 24 warm repeats preserved the evidence and byte counts. Each of the four workers picked up the same-size edit. Timings follow the same six-call procedure as above.

| Paths | Transport | First pass ms | Warm repeat ms |
|---|---|---:|---:|
| Short | CLI | 6,283.92 | 99.27 |
| Short | MCP | 63.49 | 12.58 |
| Nested | CLI | 5,752.34 | 170.10 |
| Nested | MCP | 64.08 | 12.72 |

### Measured payload tokens

[Payload replay](payloads.csv) used the same tokenizer with actual MCP discovery and the text returned by the installed tools. Against the [earlier local sample](../local-43a275a0a8c0/payloads.csv), GitHub discovery went from 4,221 to 4,212 tokens. Local discovery went from 6,866 to 6,854. The first and repeated v20 replies were unchanged at 299 tokens for GitHub, 1,579 for a local read and 138 for local search. The search request grew from 38 to 39 tokens. These fixtures show a small discovery saving and stable reply costs.

## Verified run

All 61 offline scenarios passed with 1,377 checks in 652 calls. The live subset passed all 32 scenarios with 434 checks in 207 calls. The classifier used controlled replies. All 48 additional invalid requests were rejected. See [ratings](tools.csv) and [verified totals](run.json).

### Timing

The [12-round comparison](performance.csv) used the [same pinned content](performance.json) on macOS arm64 with Node 26.4.0. The table shows medians. Two reads include startup once. The separate GitHub CLI cache control used a fresh cache per pair. All 72 main reads, 24 cached reads and 96 local calls matched their fixtures.

| Setup | Startup ms | Two GitHub reads ms | CPU ms | Peak MB |
|---|---:|---:|---:|---:|
| v19.1.0 | 280.83 | 1,173.71 | 652.73 | 102.17 |
| Local v20.4.0 | 66.18 | 448.72 | 149.51 | 31.86 |
| GitHub CLI 2.96.0 | Included | 654.28 | 135.09 | 20.55 |
| GitHub CLI with cache | Included | 333.99 | 103.44 | 20.80 |

Startup met the 80 ms target. CPU exceeded 90 ms and peak memory exceeded 25 MB. The [previous local run](../local-43a275a0a8c0/performance.json) took 477.94 ms, 139.41 ms CPU and 34.78 MB peak. The current median elapsed time fell 6.1%, while CPU rose 7.2%. The runs used a shared host at different times. They cannot isolate the effect of the wording changes.

The [grouped-read exercise](reads.json) returned the same nine outstanding lines in one call instead of five. CLI input fell from 889 to 341 bytes and output from 941 to 744. MCP input also fell from 889 to 341 and output from 1,323 to 875. The [previous build](../local-43a275a0a8c0/reads.json) already had these savings.

### Local tools

Medians in milliseconds exclude startup. The first two tasks use the 100,000-line fixture. The additional [tree and reference samples](local-tools.csv) use the same installed binaries with [TypeScript language server 6.1.0](local-tools.json).

| Task | First call, v19 → v20 | Repeat, v19 → v20 | First CPU, v19 → v20 |
|---|---:|---:|---:|
| Read 120 lines | 95.37 → 28.23 | 19.12 → 2.02 | 98.21 → 63.88 |
| Search 100 files | 254.97 → 98.82 | 16.91 → 6.01 | 285.88 → 701.53 |
| Directory tree | 237.73 → 57.89 | 3.53 → 3.00 | 239.05 → 108.67 |
| TypeScript references | 341.06 → 600.97 | 21.65 → 10.28 | 414.11 → 383.53 |

The first reference lookup took longer on v20. Repeat lookups were faster. Local search used more CPU despite its lower elapsed time.

### Tool ratings

[All 16 tools](tools.csv) passed their group checks and rejected three invalid inputs each. The graph tools share a group. Cross-tool checks count once in the suite totals.

| Tool | Rating | Calls | Group checks passed | Invalid requests rejected |
|---|---|---:|---:|---:|
| localSearch | Pass | 56 | 41/41 | 3/3 |
| localFetch | Pass | 124 | 172/172 | 3/3 |
| structureSearch | Pass | 109 | 72/72 | 3/3 |
| lspSearch | Pass | 72 | 97/97 | 3/3 |
| clasify | Pass | 29 | 29/29 | 3/3 |
| graphBuild | Pass | 8 | 85/85 | 3/3 |
| graphQuery | Pass | 38 | 85/85 | 3/3 |
| ghSearchRepo | Pass | 12 | 33/33 | 3/3 |
| artifactSearch | Pass | 26 | 36/36 | 3/3 |
| ghSearchCode | Pass | 19 | 36/36 | 3/3 |
| ghStructure | Pass | 15 | 21/21 | 3/3 |
| ghGetHistoryItem | Pass | 39 | 70/70 | 3/3 |
| ghGetFileContent | Pass | 55 | 88/88 | 3/3 |
| ghSearchHistory | Pass | 25 | 50/50 | 3/3 |
| securityCheck | Pass | 21 | 44/44 | 3/3 |
| ghCloneRepo | Pass | 4 | 15/15 | 3/3 |

## Paired comparison with packaged v20

The [packaged build](../latest/run.json) and local development build alternated order for 12 rounds per workload. Each total includes startup and two calls. The last column counts rounds where the local value was lower. These comparisons include different compiler profiles, revisions and other workspace changes. They measure the installed builds as a whole. They cannot establish that the guidance caused a runtime change.

The local build was slower on all three workloads in both runs. Median total time rose 2.9–11.1% for GitHub reads, 33.1–33.5% for local reads and 88.6–90.6% for local search. Search used about 26% less peak memory but more than four times the CPU. A previous [local comparison](../local-43a275a0a8c0/paired.csv) also had slower local read and search times than packaged v20. The next performance check should compare two builds with the same compiler profile on the same source revision, varying only the contract.

### First run

[Raw rows](paired.csv) · [Build and fixture checksums](paired.json)

| Task | Metric | Packaged | Local | Change | Local lower |
|---|---|---:|---:|---:|---:|
| github | Startup ms | 58.51 | 71.36 | +22.0% | 1/12 |
| github | Total ms | 428.62 | 440.94 | +2.9% | 3/12 |
| github | CPU ms | 105.29 | 149.41 | +41.9% | 0/12 |
| github | Peak MB | 23.03 | 32.11 | +39.5% | 1/12 |
| read | Startup ms | 78.84 | 90.76 | +15.1% | 1/12 |
| read | Total ms | 90.79 | 121.17 | +33.5% | 0/12 |
| read | CPU ms | 93.36 | 152.72 | +63.6% | 0/12 |
| read | Peak MB | 24.58 | 39.56 | +61.0% | 0/12 |
| search | Startup ms | 78.59 | 90.96 | +15.7% | 0/12 |
| search | Total ms | 104.68 | 199.46 | +90.6% | 0/12 |
| search | CPU ms | 175.49 | 815.61 | +364.7% | 0/12 |
| search | Peak MB | 46.59 | 34.18 | -26.6% | 12/12 |

| Run | Packaged startup footprint MB | Local startup footprint MB | Local lower |
|---|---:|---:|---:|
| navigation-ee6ce7e75558 | 7.062 | 8.913 | 0/36 |

### Confirmation

[Raw rows](confirmation/paired.csv) · [Build and fixture checksums](confirmation/paired.json)

| Task | Metric | Packaged | Local | Change | Local lower |
|---|---|---:|---:|---:|---:|
| github | Startup ms | 57.00 | 69.83 | +22.5% | 0/12 |
| github | Total ms | 394.42 | 438.05 | +11.1% | 2/12 |
| github | CPU ms | 102.18 | 154.81 | +51.5% | 0/12 |
| github | Peak MB | 30.67 | 31.61 | +3.1% | 4/12 |
| read | Startup ms | 78.60 | 90.70 | +15.4% | 0/12 |
| read | Total ms | 91.02 | 121.11 | +33.1% | 0/12 |
| read | CPU ms | 93.72 | 152.83 | +63.1% | 0/12 |
| read | Peak MB | 24.45 | 39.82 | +62.8% | 0/12 |
| search | Startup ms | 80.29 | 90.11 | +12.2% | 1/12 |
| search | Total ms | 104.91 | 197.83 | +88.6% | 0/12 |
| search | CPU ms | 175.86 | 812.73 | +362.2% | 0/12 |
| search | Peak MB | 46.25 | 34.17 | -26.1% | 12/12 |

| Run | Packaged startup footprint MB | Local startup footprint MB | Local lower |
|---|---:|---:|---:|
| confirmation | 7.062 | 8.897 | 0/36 |

## Reproduce

Use the [local build instructions](../../../HARNESS.md#measure-a-local-development-build) and the [paired schedule](../../../HARNESS.md#compare-two-v20-builds) against packaged v20 `906bf451b25a`. Keep older results intact. The runner validated the offline and live ledgers, all ratings, read reconstruction, timing rows and file checksums. The initial timing launch hit the macOS socket path limit before the first sample. The full schedule was restarted with the same installed packages from the normal checkout path. All timed rounds in each table come from one uninterrupted schedule.

The navigation pilot is a separate [deterministic fixture](../../../scripts/navigation.mjs). No paid model accounts were used in this run.
