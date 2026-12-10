# Local code on disk: per-question baselines (`20.4.0` local release build)

Recorded per-question metrics and blind `claude-opus-5-5` quality scores (`first` + `swap`) across all [30 local-core questions](../../questions/local-core/README.md) over pinned clones ([local/README.md](../../local/README.md)). Local `v20.4.0+8cb37349` ran on **Claude Code `2.1.341`** (`2026-12-10`); reused `v19.1.0` baseline ran on **Claude Code `2.1.339`** (`2026-12-08`), both strictly 1-by-1 (`jobs: 1`, `warmup: true`). Full analysis: **[COMPARISON.md](../rounds/20.4.0-2026-12-10/COMPARISON.md)**.

| Question | `v20.4.0` (12) blind score | `v20.4.0` (12) calls (fail) | `v20.4.0` (12) tool / wall | `v20.4.0` (12) chars | `v20.4.0` (12) cost | `v19.1.0` (8) blind score | `v19.1.0` (8) calls (fail) | `v19.1.0` (8) tool / wall | `v19.1.0` (8) chars | `v19.1.0` (8) cost |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| [Tokio's free spawn_blocking function](../../questions/local-core/Q1.md) | **`10/10`** | **`4 (0)`** | **`0.27s / 14.5s`** | `13,419` | `$0.0650` | `10/10` | `4 (1)` | `0.33s / 16.1s` | `6,888` | `$0.0493` |
| [Lodash chunk body](../../questions/local-core/Q2.md) | **`10/10`** | **`4 (0)`** | **`0.47s / 13.4s`** | `3,341` | `$0.0425` | `10/10` | `3 (0)` | `2.35s / 23.2s` | `3,754` | `$0.0361` |
| [Prometheus chunk encoding directory](../../questions/local-core/Q3.md) | **`10/10`** | **`3 (0)`** | **`0.12s / 17.7s`** | `3,096` | `$0.0515` | `10/10` | `3 (1)` | `1.00s / 16.4s` | `2,828` | `$0.0383` |
| [Redis listpack encoding constant](../../questions/local-core/Q4.md) | **`10/10`** | **`2 (0)`** | **`0.07s / 8.6s`** | `709` | `$0.0277` | `10/10` | `4 (2)` | `0.39s / 19.6s` | `3,642` | `$0.0392` |
| [Cats Functor type class](../../questions/local-core/Q5.md) | **`10/10`** | **`3 (0)`** | **`0.40s / 11.9s`** | `9,628` | `$0.0528` | `5/10` | `4 (1)` | `2.73s / 19.4s` | `4,508` | `$0.0434` |
| [Django get_random_string](../../questions/local-core/Q6.md) | **`10/10`** | **`2 (0)`** | **`1.09s / 9.2s`** | `7,310` | `$0.0380` | `10/10` | `4 (2)` | `0.56s / 12.3s` | `5,021` | `$0.0413` |
| [Excalidraw isTextBindableContainer call sites](../../questions/local-core/Q7.md) | **`10/10`** | **`4 (0)`** | **`0.54s / 18.0s`** | `11,926` | `$0.0694` | `10/10` | `4 (2)` | `1.18s / 20.7s` | `11,620` | `$0.0680` |
| [Prometheus NewRangeQuery callers](../../questions/local-core/Q8.md) | **`10/10`** | **`5 (0)`** | **`27.55s / 54.1s`** | `16,948` | `$0.0904` | `6/10` | `7 (3)` | `3.52s / 41.1s` | `24,047` | `$0.1255` |
| [Tokio fs functions that skip asyncify](../../questions/local-core/Q9.md) | **`10/10`** | **`4 (0)`** | **`0.21s / 24.7s`** | `19,837` | `$0.0950` | `9/10` | `6 (3)` | `0.92s / 28.0s` | `28,834` | `$0.1161` |
| [Django SuspiciousOperation subclasses](../../questions/local-core/Q10.md) | **`10/10`** | **`3 (0)`** | **`0.73s / 14.4s`** | `11,897` | `$0.0561` | `10/10` | `4 (3)` | `0.41s / 17.7s` | `4,643` | `$0.0470` |
| [Django query.py outline](../../questions/local-core/Q11.md) | **`10/10`** | **`2 (0)`** | **`0.07s / 12.1s`** | `3,869` | `$0.0382` | `10/10` | `3 (1)` | `0.39s / 13.7s` | `20,207` | `$0.0713` |
| [Excalidraw package dependency sections](../../questions/local-core/Q12.md) | **`10/10`** | **`1 (0)`** | **`0.04s / 7.0s`** | `5,162` | `$0.0337` | `10/10` | `7 (2)` | `1.01s / 19.4s` | `14,017` | `$0.0812` |
| [Tokio backtrace dependency](../../questions/local-core/Q13.md) | **`10/10`** | **`1 (0)`** | **`0.04s / 7.7s`** | `3,824` | `$0.0290` | `10/10` | `4 (0)` | `2.51s / 16.5s` | `10,476` | `$0.0499` |
| [Guava ForwardingCollection subclasses](../../questions/local-core/Q14.md) | **`10/10`** | **`4 (0)`** | **`0.54s / 16.4s`** | `6,266` | `$0.0535` | `10/10` | `4 (3)` | `0.51s / 17.8s` | `8,423` | `$0.0584` |
| [Redis setGenericCommand callers](../../questions/local-core/Q15.md) | **`10/10`** | **`3 (0)`** | **`0.52s / 18.4s`** | `16,622` | `$0.0747` | `10/10` | `5 (1)` | `4.12s / 19.8s` | `9,635` | `$0.0603` |
| [Newtonsoft license headers behind a BOM](../../questions/local-core/Q16.md) | **`10/10`** | **`3 (0)`** | **`0.15s / 13.1s`** | `3,992` | `$0.0431` | `7.5/10` | `6 (2)` | `1.24s / 22.3s` | `10,986` | `$0.0774` |
| [Checker declarations in an 8 MB fixture](../../questions/local-core/Q17.md) | **`10/10`** | **`5 (0)`** | **`6.40s / 26.1s`** | `4,528` | `$0.0601` | `10/10` | `4 (1)` | `11.58s / 22.9s` | `4,370` | `$0.0409` |
| [LangChain v1 langgraph pin and lock](../../questions/local-core/Q18.md) | **`10/10`** | **`1 (0)`** | **`0.16s / 8.1s`** | `723` | `$0.0221` | `4/10` | `4 (1)` | `1.99s / 15.1s` | `6,548` | `$0.0489` |
| [TypeScript assignability diagnostic codes](../../questions/local-core/Q19.md) | **`10/10`** | **`1 (0)`** | **`0.14s / 10.3s`** | `3,443` | `$0.0303` | `10/10` | `7 (3)` | `5.47s / 30.5s` | `9,778` | `$0.0861` |
| [Histogram in Rust versus Go](../../questions/local-core/Q20.md) | **`10/10`** | **`2 (0)`** | **`1.82s / 13.0s`** | `7,782` | `$0.0433` | `10/10` | `3 (1)` | `0.95s / 15.7s` | `7,704` | `$0.0529` |
| [Django non-ASCII static file](../../questions/local-core/Q21.md) | **`10/10`** | **`5 (0)`** | **`0.96s / 16.9s`** | `8,497` | `$0.0568` | `10/10` | `3 (1)` | `0.56s / 13.0s` | `15,674` | `$0.0635` |
| [pkg/errors in Prometheus](../../questions/local-core/Q22.md) | **`10/10`** | **`6 (0)`** | **`0.46s / 30.8s`** | `23,349` | `$0.1151` | `10/10` | `5 (2)` | `0.76s / 19.7s` | `12,306` | `$0.0775` |
| [Prometheus target relabeling function](../../questions/local-core/Q23.md) | **`10/10`** | **`6 (0)`** | **`27.80s / 52.7s`** | `11,200` | `$0.0786` | `9/10` | `5 (2)` | `0.58s / 18.8s` | `14,854` | `$0.0798` |
| [TypeScript compiler pins across three repos](../../questions/local-core/Q24.md) | **`10/10`** | **`1 (0)`** | **`0.06s / 24.7s`** | `3,260` | `$0.0398` | `9/10` | `8 (4)` | `1.09s / 35.2s` | `20,765` | `$0.1260` |
| [Kubelet eviction decisions](../../questions/local-core/Q25.md) | **`10/10`** | **`4 (0)`** | **`0.17s / 20.4s`** | `22,247` | `$0.0940` | `10/10` | `4 (1)` | `3.04s / 17.0s` | `10,520` | `$0.0593` |
| [Sorted-set add option conflicts](../../questions/local-core/Q26.md) | **`10/10`** | **`2 (0)`** | **`0.32s / 12.8s`** | `9,676` | `$0.0494` | `10/10` | `4 (2)` | `1.46s / 14.7s` | `7,167` | `$0.0473` |
| [Tokio work-stealing search](../../questions/local-core/Q27.md) | **`10/10`** | **`6 (0)`** | **`0.34s / 24.9s`** | `29,637` | `$0.1109` | `10/10` | `4 (1)` | `0.48s / 20.0s` | `24,361` | `$0.0877` |
| [Django CSRF checks on HTTPS](../../questions/local-core/Q28.md) | **`10/10`** | **`2 (0)`** | **`0.23s / 13.8s`** | `7,657` | `$0.0444` | `10/10` | `3 (0)` | `1.09s / 14.6s` | `10,865` | `$0.0494` |
| [Guava cache weight eviction](../../questions/local-core/Q29.md) | **`10/10`** | **`4 (0)`** | **`0.23s / 27.4s`** | `33,211` | `$0.1231` | `10/10` | `3 (0)` | `2.90s / 17.5s` | `9,432` | `$0.0530` |
| [JSON lexer surrogate pairs](../../questions/local-core/Q30.md) | **`10/10`** | **`2 (0)`** | **`0.19s / 11.1s`** | `7,446` | `$0.0388` | `10/10` | `6 (2)` | `0.91s / 19.7s` | `12,020` | `$0.0643` |
