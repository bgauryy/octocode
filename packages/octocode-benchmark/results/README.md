# Results index

The version timeline of Octocode's benchmark and the index of recorded rounds for **`@octocodeai/octocode-mcp`**. All prior pre-release rounds were retired and removed so this index tracks only verified published releases against their competitors. Raw session transcripts live outside the repository (`~/octocode-bench-20261208/`, immutable). New rounds follow [METHOD.md](../METHOD.md) and [TESTING_ENV.md](../TESTING_ENV.md).

## Version timeline

Newest first.

| Version | Date | Build & Host | Round | Headline |
|---|---|---|---|---|
| **`@octocodeai/octocode-mcp@20.3.2`** (published) | `2026-12-08` | Release `20.3.2+705cdbab` (native SHA-256 `21da1898…049a6`) vs `octocode-mcp@19.1.0` (`89d8d7b1…5574`) vs read-only `gh` CLI `2.96.0`; Claude Code `2.1.339`, 1-by-1 (`jobs: 1`), warm cached MCP schemas (`0` cold) | **[3-Way Comparison & Question Ledger](rounds/20.3.2-2026-12-08/COMPARISON.md)** · **[Release Scorecard](rounds/20.3.2-2026-12-08/SCORECARD.md)** | **E2E:** `36 / 36` cases (`426 / 426` checks, `0` failed) across CLI + MCP. **GitHub (30 questions, all 3 agents):** `v20.3.2` (12 tools) is fastest (`588 s` wall / `82 s` tool time vs `gh` `614 s` / `117 s` and `v19` `686 s` / `124 s`), most reliable (`1.1%` failed calls vs `gh` `11.1%` and `v19` `2.1%`), lowest output tokens (`51.6k` vs `gh` `56.3k` and `v19` `63.1k`), `30.3%` smaller cached MCP schema than `v19` despite +4 tools (`21.3k` vs `30.5k` tok; `12.0k` on `github` preset), `0.51x` `v19` reply chars (`27/30`), and `0.77x` `v19` cost (`0.71x` warm session, `+$0.009`/q over `gh`). **Workflows:** `v20.3.2` quality **`9.25` vs `gh` `9.13`** (`0%` vs `23.5%` failed calls). **Local disk (12 pairs):** `5.0x` faster tools (`0.20x`), `3.0x` smaller replies (`0.33x`), `0%` vs `36.8%` failed calls, `0.57x` cost (`12/12` wins). |

## Per-question baselines (tracked)

| File | What it holds |
|---|---|
| [baselines/github30.md](baselines/github30.md) | Per-question GitHub metrics across `v20.3.2` (12 tools), `v20.3.2` (`github` 6-tool preset), `v19.1.0` (8 tools), and read-only `gh` CLI `2.96.0` |
| [baselines/local-core30.md](baselines/local-core30.md) | Per-question local-disk metrics comparing `v20.3.2` (12 tools) and `v19.1.0` (8 tools) on pinned clones |
| [baselines/release-notes-v18-v20.md](baselines/release-notes-v18-v20.md) | Tool rename map across major versions (`v18` / `v19` → `v20`) |

## Rounds (tracked)

- **[`20.3.2` — 3-way comparison against `v19.1.0` and `gh` CLI (`2026-12-08`)](rounds/20.3.2-2026-12-08/COMPARISON.md)** and **[Release Scorecard](rounds/20.3.2-2026-12-08/SCORECARD.md)**: published `@octocodeai/octocode-mcp@20.3.2` verified across all 17 tools, configurations, security rules, workflows, and isolated 1-by-1 agent benchmarks with prompt-cached MCP schema accounting.
