# Local code: per-question ledger (same host, 2026-12-10)

Per-question results for the [30 local code questions](../../questions/local-core/README.md) on Claude Code
`2.1.341`, runner `claude-sonnet-5-5`, one pass, v20 (12 tools) against v19 (8 tools), judged blind by
`claude-opus-5-5` in both orders (mean shown; every question tied). Calls are model calls; tokens are new input +
output. Summary: [COMPARISON.md](../rounds/20.4.0-2026-12-10/COMPARISON.md).

| Question | v20: score · calls · failed tool calls · tokens · cost | v19: score · calls · failed tool calls · tokens · cost |
|---|---|---|
| [Tokio's free spawn_blocking function](../../questions/local-core/Q1.md) | 10 · 4 · 0 · 9,181 · $0.0559 | 10 · 5 · 1 · 17,996 · $0.1061 |
| [Lodash chunk body](../../questions/local-core/Q2.md) | 10 · 4 · 0 · 5,694 · $0.0406 | 10 · 5 · 1 · 13,154 · $0.0838 |
| [Prometheus chunk encoding directory](../../questions/local-core/Q3.md) | 10 · 3 · 0 · 5,128 · $0.0363 | 10 · 4 · 2 · 7,813 · $0.0571 |
| [Redis listpack encoding constant](../../questions/local-core/Q4.md) | 10 · 3 · 0 · 7,126 · $0.0404 | 10 · 6 · 1 · 27,812 · $0.1507 |
| [Cats Functor type class](../../questions/local-core/Q5.md) | 10 · 4 · 0 · 7,125 · $0.0456 | 9 · 5 · 1 · 11,679 · $0.0761 |
| [Django get_random_string](../../questions/local-core/Q6.md) | 10 · 3 · 0 · 5,183 · $0.0328 | 10 · 5 · 1 · 14,621 · $0.0867 |
| [Excalidraw isTextBindableContainer call sites](../../questions/local-core/Q7.md) | 10 · 3 · 0 · 7,545 · $0.0489 | 10 · 11 · 3 · 90,432 · $0.4825 |
| [Prometheus NewRangeQuery callers](../../questions/local-core/Q8.md) | 10 · 3 · 0 · 9,660 · $0.0577 | 10 · 13 · 1 · 58,950 · $0.3555 |
| [Tokio fs functions that skip asyncify](../../questions/local-core/Q9.md) | 10 · 5 · 0 · 22,943 · $0.1303 | 10 · 7 · 2 · 60,208 · $0.3210 |
| [Django SuspiciousOperation subclasses](../../questions/local-core/Q10.md) | 10 · 2 · 0 · 6,821 · $0.0418 | 10 · 13 · 3 · 66,438 · $0.3939 |
| [Django query.py outline](../../questions/local-core/Q11.md) | 10 · 2 · 0 · 6,043 · $0.0405 | 10 · 5 · 1 · 20,627 · $0.1218 |
| [Excalidraw package dependency sections](../../questions/local-core/Q12.md) | 10 · 2 · 0 · 3,591 · $0.0238 | 10 · 6 · 2 · 25,802 · $0.1437 |
| [Tokio backtrace dependency](../../questions/local-core/Q13.md) | 10 · 2 · 0 · 6,077 · $0.0340 | 10 · 7 · 1 · 40,788 · $0.2157 |
| [Guava ForwardingCollection subclasses](../../questions/local-core/Q14.md) | 10 · 3 · 0 · 8,539 · $0.0549 | 10 · 6 · 1 · 24,165 · $0.1481 |
| [Redis setGenericCommand callers](../../questions/local-core/Q15.md) | 10 · 3 · 0 · 18,427 · $0.0947 | 9 · 9 · 2 · 35,829 · $0.2161 |
| [Newtonsoft license headers behind a BOM](../../questions/local-core/Q16.md) | 10 · 3 · 0 · 4,231 · $0.0336 | 10 · 7 · 2 · 19,099 · $0.1253 |
| [Checker declarations in an 8 MB fixture](../../questions/local-core/Q17.md) | 10 · 4 · 0 · 6,102 · $0.0480 | 10 · 5 · 2 · 18,197 · $0.1154 |
| [LangChain v1 langgraph pin and lock](../../questions/local-core/Q18.md) | 10 · 2 · 0 · 1,238 · $0.0131 | 10 · 7 · 1 · 29,229 · $0.1657 |
| [TypeScript assignability diagnostic codes](../../questions/local-core/Q19.md) | 10 · 2 · 0 · 4,493 · $0.0285 | 10 · 9 · 2 · 27,735 · $0.1755 |
| [Histogram in Rust versus Go](../../questions/local-core/Q20.md) | 10 · 3 · 0 · 7,721 · $0.0451 | 10 · 6 · 2 · 14,491 · $0.0952 |
| [Django non-ASCII static file](../../questions/local-core/Q21.md) | 10 · 3 · 0 · 8,905 · $0.0523 | 10 · 5 · 1 · 15,116 · $0.0952 |
| [pkg/errors in Prometheus](../../questions/local-core/Q22.md) | 10 · 4 · 0 · 19,664 · $0.1149 | 10 · 11 · 4 · 80,960 · $0.4462 |
| [Prometheus target relabeling function](../../questions/local-core/Q23.md) | 10 · 3 · 0 · 10,641 · $0.0604 | 10 · 4 · 1 · 13,806 · $0.0837 |
| [TypeScript compiler pins across three repos](../../questions/local-core/Q24.md) | 10 · 3 · 0 · 7,804 · $0.0496 | 9 · 8 · 2 · 62,289 · $0.3272 |
| [Kubelet eviction decisions](../../questions/local-core/Q25.md) | 10 · 4 · 0 · 20,646 · $0.1089 | 10 · 9 · 2 · 45,545 · $0.2660 |
| [Sorted-set add option conflicts](../../questions/local-core/Q26.md) | 10 · 3 · 0 · 7,007 · $0.0420 | 10 · 8 · 2 · 40,660 · $0.2253 |
| [Tokio work-stealing search](../../questions/local-core/Q27.md) | 10 · 5 · 0 · 16,756 · $0.0976 | 9 · 9 · 2 · 43,419 · $0.2590 |
| [Django CSRF checks on HTTPS](../../questions/local-core/Q28.md) | 10 · 4 · 0 · 8,537 · $0.0573 | 10 · 7 · 2 · 23,110 · $0.1440 |
| [Guava cache weight eviction](../../questions/local-core/Q29.md) | 10 · 6 · 0 · 19,754 · $0.1145 | 10 · 9 · 3 · 41,496 · $0.2473 |
| [JSON lexer surrogate pairs](../../questions/local-core/Q30.md) | 10 · 3 · 0 · 6,964 · $0.0414 | 10 · 15 · 2 · 38,374 · $0.2627 |
| **All 30** | **10 · 98 · 0 · 279,546 · $1.69** | 9.87 · 226 · 53 · 1,029,840 · $5.99 |

Tool time, wall time, reply characters and the paired ratios: [COMPARISON.md, section 3](../rounds/20.4.0-2026-12-10/COMPARISON.md#3-local-code-on-disk-30-questions).
