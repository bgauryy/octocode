# Scorecard: Octocode `20.4.0` (local release build), `2026-12-10`

| Round | Value |
|---|---|
| Version | `octocode-mcp 20.4.0+8cb37349` (local release build from this workspace, `profile: release`) |
| Binary | `.octocode/octocode-dev/pins/20.4.0+8cb37349-e88722bbbc7e/octocode-mcp` (isolated copy under `~/octocode-bench-20261210/v20/`) · SHA-256 `e88722bbbc7e70fafd0348b2eac9b665473a9b8ce15d1e66b16a19c57d9b203a` |
| Source | Local release build (`dev build` + `dev pin`), verified outside the repository in `~/octocode-bench-20261210/` |
| Previous baselines reused | `octocode-mcp@19.1.0` (published npm release, SHA-256 `89d8d7b1a9e5533affa65ea0a722883586ff92ae33dd2b9f27440854c8fd5574`) and read-only `gh` CLI `2.96.0` (both recorded `2026-12-08` on Claude Code `2.1.339`) |
| Surfaces | Both CLI (`octocode-mcp <command>`) and bare stdio MCP server (`octocode-mcp` / `octocode-mcp mcp`) |
| Agents and models | Local `v20.4.0` on Claude Code `2.1.341`, reused `v19.1.0` & `gh` on Claude Code `2.1.339`; `claude-sonnet-5-5` isolated 1-by-1 runners (`jobs: 1`, `warmup: true`); fresh blind `claude-opus-5-5` judges (`first` + `swap`) |
| Full comparison ledger | [COMPARISON.md](COMPARISON.md) |

> **Host-version note (`mixedHosts: true`):** Local `v20.4.0` ran on Claude Code `2.1.341` (`2026-12-10`), while the reused `v19.1.0` and `gh` CLI baselines ran on Claude Code `2.1.339` (`2026-12-08`). `bench analyze` explicitly flags that cost/turn/token ratios across different Claude Code host versions are not directly comparable; blind quality, factual accuracy, reliability, and E2E/surface checks are directly measured.

## Verdict

| Area | Verdict | Blocking items |
|---|---|---|
| Core tools (all 17 tools, CLI = MCP parity, pagination) | **Ready** | None (`36 / 36` end-to-end cases, `426 / 426` checks passed, `0` failed, `0` unverified) |
| Configuration, presets & MCP surface | **Ready** | None (`10 / 10` surface configurations verified, `0` disabled-tool instruction leaks, `18` output-schema resources readable) |
| Security (redaction, credential denylist, path policy) | **Ready** | None (`190 / 190` end-to-end security checks passed across CLI and MCP) |
| Skills (20 bundled in `octocode-mcp` + `octocode-graph`) | **Ready** | None (`27 / 27` skills `OK`, `0` errors, `0` warnings, `74 / 74` script tests, `79` self-test cases) |
| Benchmark (`v20.4.0` local release vs reused `v19.1.0` & `gh` CLI) | **Dominant blind quality & accuracy (`9.76` across 68q, `10.00 / 10` on all 30 local questions, `9.85–9.90` on GitHub, `0` wrong facts across all 102 `v20` runs)** | None ([COMPARISON.md](COMPARISON.md)); note `2.1.341` vs `2.1.339` host shift for cost/turn ratios and `1` `end_turn` `noAnswer` on `wf-W10` |
| **Overall** | **Ready** | **None** |

## End-to-end tool & surface verification (`dev e2e --tier all`)

Executed directly against the pinned local `20.4.0+8cb37349` release binary (`sha256 e88722bbbc7e`) across both CLI and one persistent MCP stdio session, walking every top-level `next` cursor to completion and comparing against external oracles (`gh api`, npm registry, OSV, `api.deps.dev`, and ground-truth fixtures):

| Tool / Surface | Cases | Calls | Checks | Failed | Verified scope |
|---|---:|---:|---:|---:|---|
| `localSearch` | `3` | `26` | `22` | **`0`** | Text, counts, views, `view: "relevance"` BM25 ranking, pages, empty answers, near-miss repair, >4 KB lines, freshness |
| `localFetch` | `2` | `45` | `14` | **`0`** | Exact default, `compact`, `symbols`, ranges, `matchString + block`, multi-page reconstruction, >4 KB lines, freshness |
| `structureSearch` | `2` | `12` | `11` | **`0`** | `tree`, `files`, metric sorts (`bytes`, `totalLines`, `modifiedAt`), `nameRegex`, pagination, freshness |
| `astSearch` | `2` | `13` | `13` | **`0`** | Pattern match, structural `rule`, `symbols`, `syntaxTree`, receiver-call repair leads, pagination, freshness |
| `lspSearch` | `4` | `40` | `36` | **`0`** | TypeScript (`tsgo`), Rust (`rust-analyzer`), member name paths (`Class/method`), shadowing, roles, pagination, freshness |
| `graphBuild` & `graphQuery` | `3` | `0`\* | `21` | **`0`** | CLI snapshot build, edge-binding confidence floors, PageRank `map` within `responseChars` budget and paging |
| `clasify` | `1` | `0`\* | `3` | **`0`** | `missingConfiguration` without key; zero-billing `preview` preflight |
| `ghSearchRepo` | `1` | `3` | `3` | **`0`** | `get`, `search`, `list` parity against `gh api` |
| `ghStructure` | `1` | `3` | `3` | **`0`** | `tree`, `refs` (tags/branches), `languages` |
| `ghGetFileContent` | `2` | `15` | `8` | **`0`** | Exact & compact views, range/match selectors, full multi-page file reconstruction against GitHub Contents API |
| `ghSearchCode` | `1` | `1` | `3` | **`0`** | Keyword search with line numbers, commit SHA identity, pagination |
| `ghSearchHistory` | `4` | `13` | `20` | **`0`** | `commit`, `pullRequest`, `issue`, `workflowRun` (closed window, all pages), `codeScanningAlert`/`dependabotAlert` scope disclosure, full-history `diff` search |
| `ghGetHistoryItem` | `2` | `13` | `12` | **`0`** | PR files/patches/reviews, commit, tag `compare`, issue comments, failed `workflowRun` jobs/steps and `next.log` tail-to-head |
| `artifactSearch` | `1` | `3` | `3` | **`0`** | Package `resolve` and `search` verified against live registry metadata |
| `securityCheck` | `3` | `12` | `21` | **`0`** | All operations (`package`, `repository`, `commit`, `url`, `advisory`) against OSV + OpenSSF Scorecard parity against `api.deps.dev` (`unscored` vs clean) |
| `ghCloneRepo` | `1` | `3` | `3` | **`0`** | Sparse checkout + downstream `localSearch` / `localFetch` handoff |
| `surface` (presets & contracts) | `2` | `0`\* | `30` | **`0`** | All presets (`default`, `full`, `local`, `github`), enable flags, allow/deny lists, `octocode://contract/output/<tool>` resources |
| `security` (redaction & policy) | `1` | `164` | `190` | **`0`** | Partial value-only secret redaction, streaming page boundaries, credential-file withholding, symlink/path-traversal refusal |
| **Total** | **`36`** | **`366`** | **`426`** | **`0`** | **100% CLI = MCP parity across every tool** |

*\*Subprocess CLI checks counted under checks rather than the shared MCP-parity call counter.*

## MCP surface measurements on local `20.4.0+8cb37349`

| Preset / Surface | Tools | `tools/list` JSON Schema | `initialize` instructions | Turn-1 cached prefix |
|---|---:|---:|---:|---:|
| `OCTOCODE_TOOLS_PRESET=local` | `5` | `20,753` chars | `2,972` chars | — |
| `OCTOCODE_TOOLS_PRESET=github` | `6` | `21,066` chars | `2,946` chars | `12,001` tok |
| `default` (no flags) | `7` | `23,666` chars | `3,024` chars | — |
| Benchmark shared (`local` + `clone`, no `artifactSearch`) | `12` | `43,564` chars | `3,361` chars | `21,300` tok |
| `OCTOCODE_TOOLS_PRESET=full` (no key / with key) | `14` / `15` | `49,494` / `59,234` chars | `3,525` / `3,845` chars | — |

## Security

| Check ([list](../../../CHECKS.md#security)) | Verdict | Evidence |
|---|---|---|
| Partial redaction (value-only `[REDACTED-…]`) | **Pass** | Verified across `localSearch`, `localFetch`, views, and byte windows (`190`-check security suite) |
| Large-file & page-boundary masking | **Pass** | Multi-page walks never split or expose a secret across cursor boundaries |
| Credential files withheld (`.env`, `.env.example`, keys) | **Pass** | Unconditionally withheld locally and on GitHub |
| Symlinks & path traversal (`..`, outside `ALLOWED_PATHS`) | **Pass** | Refused with allowed roots named; benchmark sessions isolated to `{clones}` |
| Tokens and refusals | **Pass** | Missing `OCTOCODE_TYPESAFE_KEY` returns `missingConfiguration` with zero egress |
| Processes | **Pass** | Harness `stopSessionProcesses` and MCP close leave `0` stray processes |

## Benchmark summary (`jobs: 1`, warm cached MCP schemas)

Full per-question tables and host-shift breakdown: **[COMPARISON.md](COMPARISON.md)**.

| Comparison | Questions | Blind Quality (`0–10` / Facts) | Reliability (Failed Calls) | Tool Time (med / tot) | Wall Time (med / tot) | Total Cost\* | Verdict |
|---|---|---|---:|---:|---:|---:|---|
| **`v20.4.0` (12 tools) vs `v19.1.0` (8 tools) — All 68 questions** | [30 GitHub](../../../questions/github/README.md) + [30 Local](../../../questions/local-core/README.md) + [8 Workflows](../../../questions/workflows/README.md) | **`9.76`** (`60/68` tens; **`310` right, `0` wrong, `0` unsup.**; `33/43` all-right) vs `8.55` (`256` right, `11` wrong; `16/43` all-right) | **`1.4%`** (`5/356`) vs **`20.9%`** (`58/278`) | **`1.91s`** / `422s` vs `2.66s` / `223s` | `24.7s` / `2,048s` vs `20.3s` / `1,539s` | `$6.84` (**`$0.146`/all-right**) vs `$5.04` (`$0.178`/all-right) | **Massive quality & accuracy win (`23W–44T–1L`; sole loss `wf-W10` `noAnswer`)** |
| **`v20.4.0` (12 tools) vs `v19.1.0` (8 tools) — Local disk (30)** | [30 local-core questions](../../../questions/local-core/README.md) | **`10.00`** (**`30/30` perfect `10/10`**, `4W–26T–0L`, **`42` right, `0` wrong**) vs `9.32` (`23/30` tens, `5` wrong) | **`0.0%`** (`0/95`) vs **`35.6%`** (`48/135`) | **`0.30s`** (`3.5x` faster med) / `72s` vs `1.05s` / `56s` | **`14.5s` / `554s`** vs `19.1s` / `598s` | **`$1.77`** (`0.88x`, `17/30` cheaper) vs `$1.94` | **Clean sweep: perfect `30/30` `10/10`, `0%` failures, faster wall, lower cost** |
| **`v20.4.0` (12 tools) vs `v19.1.0` (8 tools) — Local workflows (4)** | [4 local workflows](../../../questions/workflows/README.md) | `7.50` (`3/4` scored `10/10`, `wf-W10` hit Claude Code `noAnswer`) vs `8.88` | **`0.0%`** (`0/35`) vs **`27.6%`** (`8/29`) | **`1.09s`** / `35s` vs `3.49s` / `27s` | **`36.8s`** / `167s` vs `38.8s` / `150s` | `$0.61` vs `$0.58` | **`0%` failures, `3/3` answered workflows scored `10/10` (`2W–1T–1L`)** |
| **`v20.4.0` (12 tools) vs `gh` CLI vs `v19.1.0` — 3-Way GitHub (30)** | [30 GitHub questions](../../../questions/github/README.md) | **`9.85`** (`25/30` tens; **`267` right, `0` wrong, `0` unsup.**; `20/30` all-right) vs `gh` `8.58` (`237` right, `3` wrong; `10/30`) vs `v19` `7.68` (`220` right, `5` wrong; `5/30`) | **`2.4%`** (`5/208`) vs `gh` **`11.1%`** (`12/108`) vs `v19` `2.1%` (`2/96`) | `3.99s` / `290s` vs `gh` `3.82s` / `117s` vs `v19` `3.66s` / `124s` | `29.8s` / `1,210s` vs `gh` `18.8s` / `614s` vs `v19` `22.0s` / `686s` | `$4.11` vs `gh` `$1.19` vs `v19` `$2.08` | **Outright quality winner: `12W–16T–0L` vs `gh`, `19W–10T–0L` vs `v19`, `0` losses** |
| **`v20.4.0` (`github` 6 tools) vs `gh` CLI — All 34 GitHub + WF** | [30 GitHub](../../../questions/github/README.md) + [4 GitHub workflows](../../../questions/workflows/README.md) | **`9.90`** (`30/34` tens, **`10.00` on workflows**; **`268` right, `0` wrong**) vs `gh` `8.68` (`9/34` tens; `237` right, `3` wrong) | **`0.5%`** (`1/204`) vs `gh` **`12.8%`** (`16/125`) | `4.12s` / `195s` (`2.41s` on WF) vs `gh` `3.87s` / `136s` | `29.6s` / `1,141s` vs `gh` `19.6s` / `694s` | `$4.06` vs `gh` `$1.33` | **`12W–22T–0L` vs `gh` (`0` losses), `25x` lower failure rate (`0.5%` vs `12.8%`)** |

*\*Cost, wall time, and turn counts reflect mixed Claude Code hosts (`2.1.341` for local `v20.4.0` vs `2.1.339` for reused `gh` and `v19.1.0`).*

## Not billed in this window

- **Live paid `clasify` inference:** Verified offline (`missingConfiguration` and zero-egress `preview`); paid Jev requests were not billed during this round.
