# Results index

The version timeline of Octocode's benchmark and the index of recorded rounds for **`@octocodeai/octocode-mcp`**. All prior pre-release rounds were retired and removed so this index tracks only verified published releases against their competitors. Raw session transcripts live outside the repository (`~/octocode-bench-20261208/`, immutable). New rounds follow [METHOD.md](../METHOD.md) and [TESTING_ENV.md](../TESTING_ENV.md).

## Version timeline

Newest first.

| Version | Date | Build & Host | Round | Headline |
|---|---|---|---|---|
| **`@octocodeai/octocode-mcp@20.3.2`** (published) | `2026-12-08` | Release `20.3.2+705cdbab` (native SHA-256 `21da1898…049a6`) vs `octocode-mcp@19.1.0` (`89d8d7b1…5574`) vs read-only `gh` CLI `2.96.0`; Claude Code `2.1.339`, 1-by-1 (`jobs: 1`), warm cached MCP schemas (`0` cold), 306 graded runs (`first` + `swap` blind Opus 5.5) | **[3-Way Comparison & Question Ledger](rounds/20.3.2-2026-12-08/COMPARISON.md)** · **[Release Scorecard](rounds/20.3.2-2026-12-08/SCORECARD.md)** | **E2E:** `36 / 36` cases (`426 / 426` checks, `0` failed) across CLI + MCP. **All 68 questions (`v20.3.2` 12 tools vs `v19.1.0` 8 tools):** blind quality **`9.43` vs `8.77`** (`13W–55T–0L`, **`284` right & `0` wrong facts** vs `265` right & `10` wrong), `0.31x` tool latency (`63/68` faster), `0.41x` reply chars (`63/68` smaller), `2.9%` vs `20.9%` failed calls, and **`0.65x` cost** (`$3.20` vs `$5.04`, `61/68` cheaper). **3-Way GitHub (30 questions):** `v20.3.2` achieves the **most right facts (`242` vs `gh` `234` vs `v19` `220`) and `0` wrong facts**, ties `gh` on blind score (`8.73` vs `8.77`, `+0.78` over `v19`'s `7.95`), finishes fastest (`588 s` wall / `82 s` tool time vs `gh` `614 s` / `117 s` and `v19` `686 s` / `124 s`), cuts failed calls `10x` vs `gh` (`1.1%` vs `11.1%`), shrinks `v19`'s cached MCP schema by `30.3%` despite +4 tools (`21.3k` vs `30.5k` tok; `12.0k` on `github` preset), and adds only `+$0.009`/q over `gh` in a warm session. **Local disk (30 questions):** **`9.97` vs `9.40`** (`29/30` scored `10/10`), **`7.1x` faster tools (`0.14x`)**, `3.0x` smaller replies (`0.33x`), `1.4%` vs `35.6%` failed calls, **`0.55x` cost (`30/30` wins)** + **`10.00 / 10`** on local workflows. |

## Per-question baselines (tracked)

| File | What it holds |
|---|---|
| [baselines/github30.md](baselines/github30.md) | Per-question GitHub metrics across `v20.3.2` (12 tools), `v20.3.2` (`github` 6-tool preset), `v19.1.0` (8 tools), and read-only `gh` CLI `2.96.0` |
| [baselines/local-core30.md](baselines/local-core30.md) | Per-question local-disk metrics comparing `v20.3.2` (12 tools) and `v19.1.0` (8 tools) on pinned clones |
| [baselines/release-notes-v18-v20.md](baselines/release-notes-v18-v20.md) | Tool rename map across major versions (`v18` / `v19` → `v20`) |

## Rounds (tracked)

- **[`20.3.2` — 3-way comparison against `v19.1.0` and `gh` CLI (`2026-12-08`)](rounds/20.3.2-2026-12-08/COMPARISON.md)** and **[Release Scorecard](rounds/20.3.2-2026-12-08/SCORECARD.md)**: published `@octocodeai/octocode-mcp@20.3.2` verified across all 17 tools, configurations, security rules, workflows, and isolated 1-by-1 agent benchmarks with prompt-cached MCP schema accounting.
