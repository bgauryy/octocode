# Local code on disk: per-question baselines (`20.3.2`)

Recorded per-question metrics on the [local-core questions](../../questions/local-core/README.md) over pinned clones ([local/README.md](../../local/README.md)) on **Claude Code `2.1.339`** (`claude-sonnet-5-5` 1-by-1 isolated runners, `jobs: 1`, `warmup: true`, `2026-12-08`). Full analysis: **[COMPARISON.md](../rounds/20.3.2-2026-12-08/COMPARISON.md)**.

| Question | `v20.3.2` (12) calls (fail) | `v20.3.2` (12) tool / wall | `v20.3.2` (12) chars | `v20.3.2` (12) cost | `v19.1.0` (8) calls (fail) | `v19.1.0` (8) tool / wall | `v19.1.0` (8) chars | `v19.1.0` (8) cost |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| [Tokio's free spawn_blocking function](../../questions/local-core/Q1.md) | **`2 (0)`** | **`0.12s / 10.8s`** | **`2,003`** | **`$0.0274`** | `4 (1)` | `0.33s / 16.1s` | `6,888` | `$0.0493` |
| [Lodash chunk body](../../questions/local-core/Q2.md) | **`2 (0)`** | **`0.17s / 12.6s`** | **`1,598`** | **`$0.0273`** | `3 (0)` | `2.35s / 23.2s` | `3,754` | `$0.0361` |
| [Prometheus chunk encoding directory](../../questions/local-core/Q3.md) | **`2 (0)`** | **`0.09s / 7.6s`** | **`1,060`** | **`$0.0246`** | `3 (1)` | `1.00s / 16.4s` | `2,828` | `$0.0383` |
| [Redis listpack encoding constant](../../questions/local-core/Q4.md) | **`2 (0)`** | **`0.23s / 14.7s`** | **`1,599`** | **`$0.0261`** | `4 (2)` | `0.39s / 19.6s` | `3,642` | `$0.0392` |
| [Cats Functor type class](../../questions/local-core/Q5.md) | **`4 (0)`** | **`0.18s / 15.0s`** | **`2,030`** | **`$0.0340`** | `4 (1)` | `2.73s / 19.4s` | `4,508` | `$0.0434` |
| [Django get_random_string](../../questions/local-core/Q6.md) | **`2 (0)`** | **`0.43s / 9.7s`** | **`3,970`** | **`$0.0297`** | `4 (2)` | `0.56s / 12.3s` | `5,021` | `$0.0413` |
| [Excalidraw isTextBindableContainer call sites](../../questions/local-core/Q7.md) | **`1 (0)`** | **`0.18s / 9.1s`** | **`1,586`** | **`$0.0260`** | `4 (2)` | `1.18s / 20.7s` | `11,620` | `$0.0680` |
| [Prometheus NewRangeQuery callers](../../questions/local-core/Q8.md) | **`1 (0)`** | **`0.14s / 12.5s`** | **`1,493`** | **`$0.0257`** | `7 (3)` | `3.52s / 41.1s` | `24,047` | `$0.1255` |
| [Tokio fs functions that skip asyncify](../../questions/local-core/Q9.md) | **`6 (0)`** | **`0.30s / 29.8s`** | **`20,931`** | **`$0.1013`** | `6 (3)` | `0.92s / 28.0s` | `28,834` | `$0.1161` |
| [Django SuspiciousOperation subclasses](../../questions/local-core/Q10.md) | **`2 (0)`** | **`0.47s / 11.8s`** | **`6,133`** | **`$0.0378`** | `4 (3)` | `0.41s / 17.7s` | `4,643` | `$0.0470` |
| [Django query.py outline](../../questions/local-core/Q11.md) | **`2 (0)`** | **`0.13s / 12.0s`** | **`3,869`** | **`$0.0355`** | `3 (1)` | `0.39s / 13.7s` | `20,207` | `$0.0713` |
| [Excalidraw package dependency sections](../../questions/local-core/Q12.md) | **`5 (0)`** | **`0.07s / 9.0s`** | **`2,333`** | **`$0.0319`** | `7 (2)` | `1.01s / 19.4s` | `14,017` | `$0.0812` |
