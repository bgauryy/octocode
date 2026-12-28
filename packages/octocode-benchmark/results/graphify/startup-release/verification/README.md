# Verification after the snapshot repair

The [second packed candidate](../packed-final.json) fixes reuse when the optional file stamp section changes length. Its native SHA-256 is `3cb6f58d61a8880a33e1f55a7848422c81a5c8acad7f36a74085b4882f090d10` (322,608,608 bytes, +37,440 against the original). Its Graph and MCP archives match the first candidate byte for byte. The all-grammar catalog also matches. This retest is independent of the [original four rounds](../README.md). It does not replace or pool any of them.

## Accuracy

| Check | Repaired Octocode | Graphify 0.9.137 |
|---|---:|---:|
| [Source pairs and lines](calls.csv) | 1,228/1,228 and 1,771/1,771 | 1,217/1,228 and 1,642/1,771 |
| Cross-file pairs and lines | 537/537 and 867/867 | 531/537 and 859/867 |
| [Control links and extras](controls.csv) | 16/16 and 0 | 16/16 and 2 |
| [Distinct CLI answers](queries.csv), two rounds | 54/54 | 46/54 |
| [Names first and prose at ten](ranking.csv) | 15/15 and 15/15 | 15/15 and 14/15 |

The [15 language probes](language-battery.csv) match the first candidate in files, sites, linked counts, unresolved reasons, caller recall, precision, missed files and extra files. Each completed pagination, smoke queries and the repeat build. [All 33 selectors](../selectors-final.json), [all 99 eligible hits](../cache-final.csv), the 101 extension and import rows and [all 14 history operations](../history/final.csv) passed. See [snapshot checks](../history/README.md) for the independent clean references.

## Latency and costs

Each startup cell gives wall median / p95 in ms. One input, eight home pairs and the same script as the integrated run. [Full observations](startup.csv) include cold process queries, unchanged refresh and first and warm MCP requests. [Stage clocks](spans.csv) overlap. The [regression table](comparison/increases.csv) includes every median, p95 or mean increase, including CPU, RSS, token counts, bytes and prompt-specific cases. [Individual deltas](comparison/observations.csv) flag increases even when the aggregate fell.

| Operation | Before | Repaired | Graphify |
|---|---:|---:|---:|
| Fresh installed build | 1,541 / 3,265 | 2,025 / 3,044 | 1,059 / 6,097 |
| Reused installed build | 937 / 2,219 | 972 / 1,842 | 952 / 1,317 |
| Fresh override build | 8,713 / 37,230 | 6,766 / 22,962 | 1,059 / 6,097 |
| Reused override build | 831 / 2,255 | 994 / 2,788 | 952 / 1,317 |
| Warm default MCP search | 21.25 / 126.72 | 11.76 / 34.72 | 13.32 / 74.74 |
| Five complete searches, tokens | 337,928 | 294,239 | 200,503 |

The installed cold median rose by 484 ms, with a paired 95% interval from −63 to +804 ms. Reused medians rose in both paths and override p95 rose 534 ms. No build speed claim follows. First-use schema calls fell from five to one. All 16 reused candidate builds skipped schema calls and executable copies. All 64 Octocode builds reported identical limits. The [two additional full-corpus rounds](builds.csv) paired only the repaired binary and Graphify. Median / p95 wall time was 11.02 / 49.85 s versus 5.50 / 10.58 s for 18 clean builds and 210.55 / 432.81 ms versus 178.38 / 399.89 ms for 108 CLI queries.

The [MCP replay](mcp.csv) again preserved the 627 prose rows and 229 name rows in order. Warm default p95 fell by 92 ms (paired 95% interval −126.33 to −12.62 ms) on this repeat. The [initial estimate](../query.md) was inconclusive. Mean first tokens fell from 2,399.6 to 2,216.2 but the median rose 95 tokens and 1,201 bytes. Warm about p95 rose 33.08 ms and callers and name medians rose 0.63 and 2.24 ms. [Process peak RSS](mcp-metadata.json) rose from 167.85 to 180.16 MB, with discovery and its follow-ups on the candidate only. Tokens can vary with paths and cursor digests. Each sample uses the same workload across the paired arms.

Run the [study commands](../README.md#reproduction) with the repaired pin and fresh output directories. Use `compare.py "$W/final" --cli "$NEW" --rounds 2` with the repaired receipt in `$W/final/pin.json`. Run `paired.py` with `--startup`, `--mcp` and `--files` for the independent startup and MCP trials. The [file counter summary](comparison/footprint-increases.csv) and [individual increases](comparison/footprint-trials.csv) compare these new home pairs only. This retest keeps the original question count, ten warm MCP trials and eight startup pairs.
