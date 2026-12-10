# Results index

The version timeline of Octocode's benchmark and the index of recorded rounds for **`@octocodeai/octocode-mcp`**. Prior `v20` measurements were removed and replaced by the latest local release build (`20.4.0+8cb37349`) evaluated against the reused `v19.1.0` and read-only `gh` CLI `2.96.0` baselines. Raw session transcripts live outside the repository (`~/octocode-bench-20261210/`). New rounds follow [METHOD.md](../METHOD.md) and [TESTING_ENV.md](../TESTING_ENV.md).

## Version timeline

Newest first.

| Version | Date | Build & Host | Round | Headline |
|---|---|---|---|---|
| **`@octocodeai/octocode-mcp` `20.4.0`** (local release build) | `2026-12-10` | Local release `20.4.0+8cb37349` (native SHA-256 `e88722bb…b203a`, Claude Code `2.1.341`) vs reused `octocode-mcp@19.1.0` (`89d8d7b1…5574`) and read-only `gh` CLI `2.96.0` (Claude Code `2.1.339`); 1-by-1 (`jobs: 1`), warm cached MCP schemas (`0` cold), fresh blind Opus 5.5 (`first` + `swap`) | **[3-Way Comparison & Question Ledger](rounds/20.4.0-2026-12-10/COMPARISON.md)** · **[Release Scorecard](rounds/20.4.0-2026-12-10/SCORECARD.md)** | **E2E:** `36 / 36` cases (`426 / 426` checks, `0` failed, `0` unverified) across CLI + MCP; `27 / 27` skills `OK` (`0` errors, `0` warnings). **All 68 questions (`v20.4.0` 12 tools vs `v19.1.0` 8 tools):** blind quality **`9.76` vs `8.55`** (`60/68` tens, `23W–44T–1L`; **`310` right, `0` wrong, `0` unsupported** vs `256` right, `11` wrong; `33/43` vs `16/43` all-right answers, `$0.146` vs `$0.178`/all-right), `1.4%` vs `20.9%` failed calls. **Local disk (30 questions):** **perfect `10.00 / 10` (`30/30` tens, `0` wrong)** vs `9.32`, **`0.0%` (`0/95`) vs `35.6%` (`48/135`) failed calls**, `3.5x` faster median tool latency (`0.30s` vs `1.05s`), faster wall time (`554s` vs `598s`), and lower cost (`$1.77` vs `$1.94`, `0.88x`). **3-Way GitHub (30 questions):** **`9.85` vs `gh` `8.58` vs `v19` `7.68`** (`12W–16T–0L` vs `gh`, `19W–10T–0L` vs `v19`, `0` losses; **`267` right & `0` wrong** vs `gh` `237`/`3` and `v19` `220`/`5`); `github` 6-tool preset scored **`9.90 / 10`** across all 34 GitHub + workflow questions with **`0.5%` (`1/204`)** failed calls vs `gh`'s `12.8%`. *(Cost/turn ratios across `2.1.341` vs `2.1.339` are not directly comparable.)* |

## Per-question baselines (tracked)

| File | What it holds |
|---|---|
| [baselines/github30.md](baselines/github30.md) | Per-question GitHub metrics across local `v20.4.0` (12 tools), `v20.4.0` (`github` 6-tool preset), reused `v19.1.0` (8 tools), and read-only `gh` CLI `2.96.0` |
| [baselines/local-core30.md](baselines/local-core30.md) | Per-question local-disk metrics comparing local `v20.4.0` (12 tools) and reused `v19.1.0` (8 tools) on pinned clones |
| [baselines/engine-v19-vs-v20.md](baselines/engine-v19-vs-v20.md) | Per-tool engine cost, published `v19.1.0` vs local `v20.4.0+49f2e3c1` (release binary `56037cda…`): retired instructions, peak memory, wall time and reply size for a first call and a repeat call of every shared tool, plus MCP startup (`483 → 32 ms`) |
| [baselines/release-notes-v18-v20.md](baselines/release-notes-v18-v20.md) | Tool rename map across major versions (`v18` / `v19` → `v20`) |

## Rounds (tracked)

- **[`20.4.0` (local release) — 3-way comparison against `v19.1.0` and `gh` CLI (`2026-12-10`)](rounds/20.4.0-2026-12-10/COMPARISON.md)** and **[Release Scorecard](rounds/20.4.0-2026-12-10/SCORECARD.md)**: local release build `20.4.0+8cb37349` verified across all 17 tools, configurations, security rules, workflows, and isolated 1-by-1 agent benchmarks with prompt-cached MCP schema accounting.
