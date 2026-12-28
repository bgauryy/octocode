# Graph startup, delivery and refresh

**All protected answers survived. The full performance target remains open.** Warm searches used 13.1% fewer tokens through the last page. Native snapshots shared 3.40 MB of retained blocks on the FastAPI edit sequence. The clean-build median was 0.59 s lower but its p95 was 18.62 s higher. Fresh CLI queries also took longer. These are measurements of development builds on a shared macOS arm64 host. [Installation](release.md) succeeded with local archives. Public installation was blocked by the missing MCP version. No release was made.

## Four-round comparison

Timing cells are median / p95. The last column is the Graphify arm alternating with the candidate. The original package also had its own [paired Graphify trials](before/builds.csv). The [repaired candidate](verification/README.md) was measured separately after fixing a missed cache reuse when file timestamps settled. None of its timings replace this table.

| Check | Before | Candidate | Graphify 0.9.137 |
|---|---:|---:|---:|
| [Directed calls](after/calls.csv), 1,228 | 1,228 | 1,228 | 1,217 |
| Call-site lines, 1,771 | 1,771 | 1,771 | 1,642 |
| Cross-file calls / lines, 537 / 867 | 537 / 867 | 537 / 867 | 531 / 859 |
| [Controlled links](after/controls.csv), 16 and extras | 16 + 0 | 16 + 0 | 16 + 2 |
| [CLI answers](after/queries.csv), 54 distinct × 2 | 108/108 | 108/108 | 92/108 |
| [Clean builds](after/builds.csv), 9 inputs × 4, seconds | 12.67 / 49.78 | 12.07 / 68.40 | 4.89 / 27.56 |
| Fresh CLI queries, 108, ms | 150.58 / 1,326.69 | 152.84 / 1,628.67 | 140.47 / 1,357.83 |
| [Warm default MCP search](query.md), 5 prompts × 10, ms | 36.49 / 163.82 | 20.65 / 115.74 | 19.74 / 114.48 |
| All five search walks, result tokens | 337,539 | 293,417 | 200,503 |
| [Exact names first / prose at ten](ranking.csv), 15 each | 15 / 15 | 15 / 15 | 15 / 14 |
| [FastAPI edits](history/README.md), 9 states × 3, ms | 2,706 / 23,786 | 2,244 / 23,143 | 2,501 / 28,060 |
| Final repository output, median MB | 14.458 | 14.455 | 4.157 |
| Final allocation including home and executable, median MB | 338.71 | 335.37 | 4.35 |

All 358 supplied files were represented in each round. The independent [source manifests](after/metadata.json) match the [original inputs](../rfc/after/metadata.json). [Before](before/calls.csv) and [candidate](after/calls.csv) counts are stable across rounds. The [Python binding controls](binding.csv) verified all 12 positive line witnesses and one shadowed negative for each engine. The oracles cover selected tasks. The tools expose different amounts of evidence and different retry protocols.

## Acceptance and remaining work

| Check | Verdict and decision | Owner and next check |
|---|---|---|
| V1 startup | Correct results and less repeated work. Cold timing remains inconclusive. The installed p95 rose. Hold the speed claim. | Graph runtime should repeat [startup.py](../startup.py) on a quiet host and isolate first execution of the private image. Keep installed trust and identity checks intact. |
| V2 delivery | Ordered evidence and complete tokens pass. The first p95 interval spans zero. The [independent retest](verification/README.md) lowered p95 with an interval below zero. Keep the compact cursor and replay changes. | Graph query should repeat [mcp_compare.py](../mcp_compare.py) under controlled load and check both first-page size and total walk time. |
| V3 refresh | All 84 paired and 14 follow-up states equal clean evidence. Retained native allocation fell. Edit timing remains inconclusive and total allocation p95 rose. | Graph storage should rerun [history.py](history/README.md#reproduction), separating the executable image from retained graph blocks. |
| V4 language accuracy | Passed the pinned checks. [Scala](language-review.md) gained 30 verified calls and one caller file with no losses. Defer another grammar pending a verified local cross-file task. | Native syntax owner reviews [new witnesses](scala-casts.csv) and reruns the battery before promotion. |
| V5 selectors | [Standard](selectors-standard.json) and [all](selectors-all.json) passed 33 checks each. Four optional parsers remain custom-server-only. | Core and config owners must pin a compatible published Core and repeat [selector verification](startup-notes.md#explicit-parser-verification). |
| V6 installation | [Packed installation](packed.json) passed on Darwin arm64. The public range failed with ETARGET. Hold release. | Publishing owner follows [the checklist](release.md), including clean registry checks and remaining platforms. |

## Startup evidence

The [one-file experiment](startup.csv) used eight paired homes per mode. All 64 Octocode builds had the same limits digest, empty graph cache, disabled LSP and verified line-2 caller. First-use schema launches fell from five to one. Each fresh override copied its image once. The installed path and every reused candidate build copied zero times. Reused builds made zero schema requests. [File counters](files.csv) include the first previous export and home caches.

| Build mode, ms | Before median / p95 | Candidate median / p95 | Graphify median / p95 | Median change, 95% interval |
|---|---:|---:|---:|---:|
| Fresh installed | 2,507 / 12,051 | 1,349 / 15,249 | 916 / 18,120 | −1,158 [−5,443, +318] |
| Reused installed | 816 / 7,524 | 644 / 4,319 | 1,155 / 5,087 | −172 [−593, +202] |
| Fresh override | 12,157 / 25,538 | 11,385 / 22,804 | 916 / 18,120 | −772 [−8,594, +8,753] |
| Reused override | 680 / 4,994 | 580 / 6,249 | 1,155 / 5,087 | −99 [−375, +1,103] |

Graphify has one path and is shown twice for comparison. In [fresh candidate spans](spans.csv), installed digesting took 674 ms median and the schema child's first byte 165 ms. With the override, copying plus digesting took 920 ms and the schema child's first byte 7,897 ms. This distinguishes the first launch from copying. It cannot identify which OS checks or scheduling delays occurred before the first byte. [Isolated controls](startup-notes.md) found a smaller cost for one native schema call even after the image had started. The older-engine fallback pays one failed probe when cold.

## Regressions and uncertainty

The one-minute host load ranged from 27.9 to 228.3 in [clean builds](before/builds.csv). Other builds, tests and benchmark jobs ran concurrently. No observations were dropped for high load. There is no general speed or Graphify parity claim.

- The clean-build median change had a 95% interval of −3.55 to +3.42 s and p95 of −10.80 to +41.69 s. Graphify's paired median was 7.19 s lower. The [first list event](phases.csv) moved from 7.58 to 7.31 s median but the remaining wall time rose from 3.08 to 3.88 s. Median builds worsened on Go, Flask and Java. Build p95 rose on C++, FastAPI, Python, Requests and Rust. Fresh CLI query median rose 2.26 ms (−4.07 to +20.80) and p95 rose 302 ms. Median queries worsened on Java, Python and Rust. Query p95 also rose on C++.
- The one-file installed and override unchanged-refresh p95 rose by 4.95 s and 4.40 s. Cold-process caller query p95 rose by 1.67 s and 1.54 s. The [post-fix run](verification/README.md) showed a higher installed cold median and higher reused medians on both paths. [Isolated startup regressions](t3-metrics.csv) include CPU, RSS and schema framing.
- [Query tradeoffs](query.md) include higher median first-page tokens and bytes, more process memory, slower complete walks and slower callers. No exact-name or prose anchor rank worsened. All 627 prose and 229 name rows survived with order and multiplicity. Page boundaries can change with budget and path length. Ordered full results also matched across the two runs.
- [Refresh tradeoffs](history/README.md) include higher cold and unchanged tails, some slower edit steps, 38,887 more logical bytes across all roots and 7,241,728 more allocated bytes at p95 in the final state. Native allocated bytes fell from 12,689,408 to 9,293,824 median. All three [numeric-scope](cache-before.csv) [replays](cache-after.csv) had [99/99 eligible hits](cache-final.csv), following two required misses. Negative scope tests rejected different roots.
- The [15-language comparison](language-battery.csv) had complete caller pages, successful smoke checks and reuse on both pins. [Per-language deltas](language-deltas.csv) show every timing increase and the sole recall change. Three dirty tracked clones were rejected and measured from verified source archives at the pinned commits. [Remaining disagreements](disagreements.csv) concern Go build variants, JavaScript external and dynamic loads, one inferred Scala receiver and a genuine C++ call outside the C-only lexical oracle.

### Regression records

[All paired estimates](comparison/paired.csv) include both Graphify controls and report missing pairs. [Every higher median, p95 or mean](comparison/increases.csv) is listed for each comparable group, project, round and case, including overlapping subsets. [Trial deltas](comparison/observations.csv) mark 918 increases among 2,852 internal comparisons. These count observations across metrics, including small increases and repeated measurements. They are not counts of independent defects. [Additional counters](comparison/footprint-increases.csv) cover file categories and cache timings. The [individual counter increases](comparison/footprint-trials.csv) identify each history round, startup home and root, or numeric-scope step and target. [History details](history/inventory-increases.csv) include all positive operation-level changes, including cleanup. [Retest increases](verification/comparison/increases.csv) and [individual retest deltas](verification/comparison/observations.csv) stay separate. A larger counter, including more files removed, can be benign.

## Verification

- The second integrated `dev gates` run passed 17 of 18 groups. The host build, Core typecheck and 2,031 tests, contract checks, config tests (286), MCP tests (74), Graph tests (96 contract and 635 Node), developer scripts (322), native scripts (135), lint, Rust docs, dependency checks, Windows and Linux type checks, docs and skills passed. [Local CLI and MCP](e2e-local.json) passed all 949 checks across 29 cases, including 85 graph checks, on the [same executable](packed-gated.json) as the clean packed test. Cross checks do not exercise those platforms at runtime. The benchmark harness passed 22 tests.
- The first run exposed an undocumented benchmark trace flag, parser assumptions in PHP, Bash and custom-server tests, and missing Vue and Svelte importer coverage. The fixes preserve the LSP coverage requirement and exercise the actual grammar where available. Two Graph tests lost the generated config entry point during a concurrent rebuild, and a linked LSP document was missing. Both groups passed on rerun. Core presentation size checks passed after shortening the selector wording.
- The second run passed 11,883 Rust tests and failed two. All 632 isolated process tests passed. The directory trigram reuse test passed on repeat. The graph lease test again recorded a write after the debounce period. A concurrent change in the shared checkout separated the query and lease tests, using a fixed clock for the lease assertions. It also coalesces writers per snapshot. This change postdates the measured executables. The first standalone rerun also saw a C extraction timing ratio of 38.4 against a bound of 32.
- **Final standalone Rust run passed.** `yarn test:rust` passed 11,886 tests across 24 binaries and all 632 isolated process tests. Both lease checks, the directory trigram test and the unchanged C timing assertion passed. This was a separate run in the shared checkout. There was no single run with all 18 gates passing. The two sets of comparison tables regenerated byte for byte from the retained CSVs.

## Artifact identity

| Artifact | Before | Candidate |
|---|---|---|
| Native build | `20.4.0+9b50d904` | `20.4.0+7b217d33` |
| SHA-256 | `59457c54af74e1e431cf320c52a7cd3d6ef90e838f3453161232abc2b2a079f5` | `68fea367e3812cea20ae1aadcaee569fc744de6c9301ca1999566c50e4f8c431` |
| Debug executable bytes | 322,571,168 | 322,613,264 (+42,096) |
| Facts / analysis / format | 51 / 60 / 27 | 52 / 60 / 27 |

Both all-grammar catalogs have 19 entries and 45 extensions. Their SHA-256 over Python’s sorted-key JSON serialization was `2434f7457190b64fc447d98f293ceb2626205256bfc02bd5f65cf6e01816fcb7`. The 67-extension fixture includes unsupported inputs. The [startup package hashes](startup-metadata.json) and [MCP replay hashes](mcp-metadata.json) cover the installed runtime code. [Packed artifacts](packed.json) cover the full candidate installation. The baseline uses the previously built local runtime, including the four optional grammars. The host had shared work in progress, including LSP changes. Interpret integrated deltas as package comparisons. Use [startup isolation](startup-notes.md) and [query isolation](isolated-query/mcp.csv) for narrower attribution.

The [follow-up hash and checks](verification/README.md) cover the corrected snapshot bytes. A subsequent change restores Vue and Svelte to the LSP importer scan, without changing the graph provider. The [gate build](packed-gated.json) used the same Graph and MCP archives and grammar catalog and received its own clean installation and selector checks. The timed runs used LSP off and preceded that LSP-only correction. The working tree resolves Core from the sibling checkout via the root package resolution and lockfile.

## Measurement design

This study uses the working tree based on `79f2146db9bb5099ad27c18d39443a0c8116756d` and the sibling Core checkout based on `6a0de0899b57d73822c705e3ed84ab5dec1c5b5f`. Both contain local changes. Identify an arm by its executable SHA-256 and the digest of the graph package manifest, launcher and JavaScript files. A displayed version can identify multiple builds.

- The [same-pin control](control.csv) rotated the original one-file harness on the same executable and graph package in both Octocode arms. On this shared Mac the two fresh-home medians differed by 27.5% with only two fresh homes per arm. The integrated design uses eight independent home pairs, four rounds across nine build inputs and ten warm rounds across five FastAPI questions. Sample counts were fixed before the integrated run. Per-trial load, CPU and RSS are recorded where available. Host load varied and power conditions were not independently controlled.
- The [original study](../rfc/README.md) defines the source oracles. The nine source manifests must match its later arm. Each project and round alternates the two Octocode packages and pairs each with Graphify 0.9.137. Each CLI question starts a process. Two trials of 54 distinct questions give 108 observations per package and tool. A hit requires the correct location or directed path. LSP is off.
- Startup uses empty graph roots and separate fresh and reused homes for a mutable override and an installed platform package. A child-process observer checks which image actually launched. The parent clock includes process startup. Internal spans use a process-relative clock and overlap. Adding their durations would overcount. Query-only CLI and first and warm MCP probes use the same saved graph.
- The FastAPI MCP comparison rotates first replies. Trial zero walks every continuation or Graphify budget retry. Result tokens measure compact JSON for the complete MCP result using o200k_base. Text and structured counts are separate diagnostics. They overlap with the complete result. The discovery, detail and full follow-ups are separate from the default path. A full replay must preserve row order, content and multiplicity. The profiler runs in a separate process. It assigns a V8 sample to its innermost recognized stack frame. Inlining and anonymous functions can hide work, so zero samples cannot establish zero cost.
- [Isolated query replay](isolated-query/mcp.csv) used the same [native pin](isolated-query/mcp-metadata.json) and the first delivery changes. [Stack samples](isolated-query/profile.csv) pointed to paging and replay. The final candidate also copies only the selected page, counts evidence once while page metadata settles and checks the sidecar change time.
- A logical byte counts once per path. Allocated blocks count once per device and inode within a measurement. Block sharing across different inodes can remain invisible. Write estimates count newly retained files and growth. Temporary peaks are sampled lower bounds. Filesystem snapshots and executable caches have different retention rules.
- Paired intervals use 10,000 seeded resamples of project and round clusters. A home is the startup cluster. Each resample retains both arms and all observations in the cluster. A negative difference favors the candidate for costs. An interval crossing zero is inconclusive. The p95 is the nearest rank. Timings for one input or a single cluster cannot establish broad performance.

## Reproduction

Use the [pinned environments and inputs](../rfc/README.md#reproduce), [package verification](release.md) and a fresh directory under `.octocode/tmp`. Use matching copies of each package and native executable. Set `B` to the parent of this report, `P` to the Python 3.12 environment with the MCP extras, and `OLD` and `NEW` to the installed graph launchers. The override arms run these same packages with the explicitly pinned native binary. Keep the two pin receipts under `W`. The four optional grammars require the all-grammar host build.

```sh
mkdir "$W/before" "$W/after"
cp "$W/before.json" "$W/before/pin.json"
cp "$W/after.json" "$W/after/pin.json"
both=(--before-cli "$OLD" --after-cli "$NEW" --before-pin "$W/before.json" --after-pin "$W/after.json")
"$P" -B -m unittest discover -s "$B"
"$P" -B "$B/compare.py" "$W/before" --cli "$OLD" --candidate "$W/after" "$NEW" --rounds 4
"$P" -B "$B/phases.py" "$W"
"$P" -B "$B/startup.py" "$W/startup" "${both[@]}" --before-installed-cli "$OLD" --after-installed-cli "$NEW" --pairs 8
"$P" -B "$B/mcp_compare.py" "$W/mcp" "${both[@]}" --repeats 10
"$P" -B "$B/query_profile.py" "$W/mcp" "${both[@]}"
"$P" -B "$B/ranking.py" "$W/ranking" "${both[@]}"
"$P" -B "$B/binding_cases.py" "$W" "$OLD" "$NEW"
"$P" -B "$B/cache_replay.py" "$W/retain" "$W/before.json" "$W/cache-before.csv" "$OLD"
mv "$W/retain" "$W/retain-before"
"$P" -B "$B/cache_replay.py" "$W/retain" "$W/after.json" "$W/cache-after.csv" "$NEW"
```

Run the [language battery](../../../../../skills-dev/octocode-graph-dev/references/battery.md) on both native pins and compare with `--before`. Use a verified archive at the pinned commit when a tracked checkout is dirty. Only workflow smoke checks stop at the first response. Their optional remaining pages are outside this measurement. Callers and find results require complete walks.

```sh
"$P" -B "$B/paired.py" "$W/comparison" --before "$W/before/results" --after "$W/after/results" \
  --mcp "$W/mcp/mcp.csv" --startup "$W/startup/startup.csv" --phases "$W/phases.csv" \
  --files "$W/startup/files.csv" --cache "$W/cache-before.csv" "$W/cache-after.csv" \
  --history "$W"/paired/{before,after,graphify}/history.csv
```

See the [history and grammar commands](history/README.md#reproduction), [selector checks](startup-notes.md) and [installation commands](release.md#reproduce-locally). Use separate output directories on each repetition. The [prior comparison](../rfc/README.md) remains separate.

## Rollback

Keep the last verified bundle and its matching engine. On stale evidence, an invalid image, a wrong destination, an incomplete walk, broken diff or failed validation, stop writes from that candidate. Isolate the failing change, compare reader and contract compatibility and rebuild incompatible state from pinned input in a separate home. Verify artifact hashes, callers, all continuations and the previous-export diff before resuming. Never lower a cache version in place. The owner controls publication and any tag recovery.
