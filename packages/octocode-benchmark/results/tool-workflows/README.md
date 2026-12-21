# Tool inputs and research workflows

The host build passed 61 offline cases with 1,220 checks across 16 tools. The suite observed 385 paired CLI and MCP calls and 46 graph CLI calls. The suite used local fixtures, recorded provider answers and a loopback classification provider. No live GitHub or paid model call was required.

## Same cases on both builds

| Observation | Baseline | Updated |
| --- | --- | --- |
| Cases passing | 59 of 61 | 61 of 61 |
| Mixed clone request | One missing repository rejected the entire request | The failed row stays at index 0 and the existing checkout stays at index 1 |
| Structured classification preview | 14,108 UTF-16 units without an oversized flag | 14,149 UTF-16 units, content intact, `oversized: true` |

The two frozen builds ran the same 61 cases and logged 617 calls each. The baseline stopped two assertions early when the clone request failed. Repeated runs of the updated engine passed all 1,220 checks. Provider read counts differed across runs, so they do not establish a performance improvement.

## Why replay matters

Ordinary schema validation accepted two graph replies with undeclared evidence. A stricter check caught the map’s resolved file IDs (`around`) and the incoming edge fields on a path hop. The source contract now declares both. The graph workflow checks the reported source line against the preceding file’s import or re-export and checks that the ranking actually names its seed.

The replay used 414 result envelopes from all 16 tools. It included every paired call or graph CLI call with a results array. The optimized and reference validators agreed on all 5,604 originals and mutations after the correction. The mutation pass replaced each top-level data value in turn with a boolean, an object and an array. Agreement checks the two implementations against each other. Source-based workflow checks test whether the answers are right.

## What each tool proved

A form is a first-call variant in the generated contract. Fields count distinct top-level query keys within one tool. Operations and views count distinct selectors that returned a successful row for that tool. A dash means there is no selector of that kind. These counts measure different things. For example, one graph query form can allow multiple operations.

| Tool | Forms | Fields | Operations | Views | Evidence checked |
| --- | ---: | ---: | ---: | ---: | --- |
| localSearch | 1 | 2 | — | — | A literal search excludes a regex decoy. A scoped miss can be followed without widening the case or syntax. |
| localFetch | 10 | 9 | — | 4 | Exact, compact and automatic pages preserve hit locations and string literals. A related read reconstructs a long Unicode line. |
| structureSearch | 7 | 33 | 5 | 4 | Directory walks return 240 paths once each. A syntax match identifies the call site behind an imported alias. |
| lspSearch | 10 | 14 | 12 | 2 | References reach all 240 uses. The alias resolves through re-exports to its numbered source definition. |
| graphBuild | 1 | 8 | — | — | Indexing the known fixture produces expected import edges. A new snapshot can be distinguished from a stale one. |
| graphQuery | 21 | 23 | 22 | 4 | Graph paths and witnesses identify calls. Stale recovery preserves a valid sibling. Map pages retain all 96 generated files. |
| clasify | 5 | 15 | 3 | 2 | Preview scope agrees with captured files. Scalar content pages without loss. An indivisible JSON value stays intact and reports its size exception. |
| ghSearchRepo | 3 | 9 | 3 | — | Repository discovery leads to release references and a commit. Later provider pages and a missing owner are handled separately. |
| ghSearchCode | 1 | 15 | — | — | A projected path and the search revision lead to exact numbered source citations. |
| ghStructure | 3 | 13 | 3 | — | Trees, references, languages, pinned pages and relative glob recovery are checked against provider data. |
| ghGetFileContent | 10 | 11 | — | 4 | Literal and regex requests remain distinct. Disjoint compact selections reconstruct identically under different budgets. |
| ghSearchHistory | 8 | 13 | 7 | — | Invalid time windows stay isolated. Commit, issue, pull request, diff, run and alert queries have separate checks. |
| ghGetHistoryItem | 9 | 18 | 5 | — | The walk reconstructs 43 patches over 11 commit and compare pages. A path with spaces and a repeated path remain visible to the checker. |
| ghCloneRepo | 1 | 4 | — | — | A missing repo fails its own row. The valid sibling retains its index, commit and checkout. A sparse checkout leads to a literal read. |
| artifactSearch | 6 | 9 | 2 | 2 | Registry metadata leads to the repository and source at the published revision. Batched versions retain their own provenance. |
| securityCheck | 5 | 12 | 5 | 2 | Recorded advisory identifiers and Scorecard data agree with provider answers. Missing scores remain unscored. |

## Reading the evidence

- Native admission starts with a valid example for every form, then substitutes null in each of 798 field placements. The batch test exercises the declared maximum, one above it and an invalid sibling where batching is supported. This covers 208 tool-specific top-level fields. Nested values, combinations of optional fields and provider responses have selected cases.
- Discovery checks compare all 14 MCP row schemas with CLI schemas, including nested definitions and shared scope. The two graph tools use their own CLI. The full coverage check includes selectors of tools enabled outside the initial session.
- The workflow tests compare facts against source files, recorded replies or explicit fixture expectations. An invalid request alone cannot earn selector coverage. For a huge match, the full-line read is a separate action. For a structured preview with no safe split, check both the returned value and the oversized disclosure.
- The measurements concern tool behavior. Research answer grades, model tokens, cache savings and live latency require a separate [agent comparison](../../SKILL.md).

## Reproduce

Follow the [local development setup](../../../../AGENTS.md#work-locally) and [regression loop](../../CHECKS.md#quick-regression-loop-for-pagination-and-recovery). Set `PIN` to the absolute path of a frozen binary and use it for both clients in a run. Run the complete tier to include the selector coverage check.

```sh
dev test:dev --crate runtime-base --lib -- canonical_tests response::pager
dev test:scripts
dev e2e --tier all --offline --bin "$PIN"
```

Review the per-tool selectors in the ledger’s `accepted` section. Compare all pages, including failed rows and the source revision, before treating a smaller reply as an improvement.
