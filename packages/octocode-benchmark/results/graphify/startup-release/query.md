# Saved query delivery

In [50 alternating warm searches per engine](mcp.csv), the median decreased by 15.85 ms (paired 95% interval −25.22 to −2.07). The observed p95 decreased by 48.08 ms (−163.79 to +30.62). **The tail improvement is inconclusive.** Complete result tokens fell by 44,122 (13.1%) over the five questions. The candidate still used 92,914 more tokens than Graphify, whose text responses and budget retries carry different evidence.

| FastAPI search | Before | Candidate | Graphify 0.9.137 |
|---|---:|---:|---:|
| Warm median / p95 in ms | 36.49 / 163.82 | 20.65 / 115.74 | 19.74 / 114.48 |
| Mean first result tokens | 2,395.2 | 2,208.6 | 1,545.4 |
| Mean first text tokens | 545.6 | 404.4 | 1,467.6 |
| All responses, including retries | 120 | 117 | 9 |
| Complete result tokens | 337,539 | 293,417 | 200,503 |
| Oversized pages marked | 46 | 44 | Different budget protocol |
| Exact name search, complete tokens | 118,082 | 104,175 | 100 |
| Verified caller sites, extras | 5/5, 0 | 5/5, 0 | 5/5, 0 |

Graphify returned seven caller rows with five unique direct-name sites. Both Octocode walks returned five rows. The name probe uses a depth-one question on Graphify. Its short answer does not establish equivalent name coverage.

| [Prompt](mcp-metadata.json) | Ordered Octocode rows in both walks | Before tokens | Candidate tokens | Graphify tokens |
|---|---:|---:|---:|---:|
| q1 | 26 | 8,911 | 7,820 | 10,628 |
| q2 | 16 | 29,753 | 25,823 | 64,042 |
| q3 | 132 | 113,997 | 98,818 | 32,403 |
| q4 | 444 | 183,008 | 159,086 | 92,861 |
| q5 | 9 | 1,870 | 1,870 | 569 |

Both walks preserved all 627 prose rows and 229 name rows, including order and repeated locations. Discovery remained optional. Its five prose leads used 3,730 tokens and their five detail calls used 3,149 more, for 6,879 total. These are five selected rows. Discovery’s full follow-ups reproduced all 627 rows in 72 responses (277,409 additional tokens). The two name details also matched. Warm discovery median / p95 was 4.99 / 28.23 ms.

## Tradeoffs

- The median first response grew from 2,243 to 2,324 tokens and 7,689 to 8,890 bytes. The first prompt fit more evidence with a shorter cursor. The median first about reply grew from 10,600 to 10,810 bytes. Total about tokens fell from 4,151 to 3,772.
- The median time summed across a question's continuation calls rose from 362.92 to 567.01 ms. The five sums together rose from 2,553.39 to 2,898.10 ms. The first callers request rose from 3.75 to 12.47 ms and its warm median from 7.09 to 7.91 ms. See [all measured increases](comparison/increases.csv), including individual prompts and rounds.
- [MCP process measurements](mcp-metadata.json) include one startup per arm (239.40 → 255.32 ms, Graphify 12,557.57 ms). Octocode user/system CPU rose from 2.52/0.42 to 2.60/0.52 seconds and peak RSS from 159.91 to 187.89 MB. The candidate server also handled the extra discovery, detail and full walks. Process totals cannot isolate the default path.
- In [independent stack sampling](profile.csv), paging and replay together accounted for 3,783 of 4,715 baseline samples and 2,855 of 3,989 candidate samples. Index samples rose from 189 to 566 and serialization from two to three. Attribution is approximate. No sort samples were attributed on the candidate.

## Compatibility

A v2 cursor carries the offset and a digest binding the offset, query, graph, answer and token budget. The reader still validates saved v1 pages. Sizing probes share immutable values until the winning page is detached. Disk replay checks the saved content digest before skipping a replacement. Search and diff reuse track device, inode, size, modification time and change time. Tests cover a same-size sidecar rewrite with restored modification time, a corrupt receipt, old cursors, oversized evidence and caller mutation of nested continuation fields. A changed snapshot must force a fresh query.
