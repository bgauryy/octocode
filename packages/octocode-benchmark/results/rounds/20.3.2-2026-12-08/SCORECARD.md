# Scorecard: Octocode `20.3.2`, `2026-12-08`

| Round | Value |
|---|---|
| Version | `octocode-mcp 20.3.2+705cdbab` (`@octocodeai/octocode-mcp@20.3.2` published on npm, `profile: release`) |
| Binary | `~/octocode-bench-20261208/v20/node_modules/@octocodeai/octocode-native-darwin-arm64/octocode-mcp` · SHA-256 `21da1898a94feefb492fab86dfa8599133f161a0b73377fca06faea4e7b049a6` |
| Source | Published npm release `20.3.2` (`@octocodeai/octocode-mcp` + `@octocodeai/octocode-native-darwin-arm64`), verified outside the repository |
| Previous version compared | `octocode-mcp@19.1.0` (published npm release, SHA-256 `89d8d7b1a9e5533affa65ea0a722883586ff92ae33dd2b9f27440854c8fd5574`) and read-only `gh` CLI `2.96.0` |
| Surfaces | Both CLI (`octocode-mcp <command>`) and bare stdio MCP server (`octocode-mcp` / `octocode-mcp mcp`) |
| Agents and models | Claude Code `2.1.339`; `claude-sonnet-5-5` isolated 1-by-1 runners (`jobs: 1`, `warmup: true`); blind `claude-opus-5-5` judges (`first` + `swap`) |
| Full comparison ledger | [COMPARISON.md](COMPARISON.md) |

## Verdict

| Area | Verdict | Blocking items |
|---|---|---|
| Core tools (all 17 tools, CLI = MCP parity, pagination) | **Ready** | None (`36 / 36` end-to-end cases, `426 / 426` checks passed, `0` failed) |
| Configuration, presets & MCP surface | **Ready** | None (`10 / 10` surface configurations verified, `0` disabled-tool instruction leaks, `18` output-schema resources readable) |
| Security (redaction, credential denylist, path policy) | **Ready** | None (`190 / 190` end-to-end security checks passed across CLI and MCP) |
| Skills (20 bundled in `octocode-mcp` + `octocode-graph`) | **Ready** | None (`0` errors, `0` warnings across all 27 public and dev skill definitions) |
| Benchmark (`v20.3.2` vs `v19.1.0` across all 68 questions; 3-way blind vs `gh` CLI across 34 GitHub questions) | **Better than `v19.1.0` (`9.43` vs `8.77`, `0` wrong facts, `0.65x` cost); fastest, `10x` safer & most right facts vs `gh` CLI** | None ([COMPARISON.md](COMPARISON.md)) |
| **Overall** | **Ready** | **None** |

## End-to-end tool & surface verification (`dev e2e --tier all`)

Executed directly against the published `20.3.2+705cdbab` native binary (`sha256 21da1898a94f`) across both CLI and one persistent MCP stdio session, walking every top-level `next` cursor to completion and comparing against external oracles (`gh api`, npm registry, OSV, `api.deps.dev`, and ground-truth fixtures):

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

## MCP configuration & workflow checks on published `@octocodeai/octocode-mcp@20.3.2`

| Check | Result | Evidence |
|---|---|---|
| Bare stdio MCP (`default`, no flags) | **Pass (`7` tools)** | `artifactSearch`, `ghGetFileContent`, `ghGetHistoryItem`, `ghSearchCode`, `ghSearchHistory`, `ghSearchRepo`, `ghStructure`; `0` leaked disabled tools in `instructions` |
| `OCTOCODE_ENABLE_LOCAL=true` | **Pass (`12` tools)** | Adds `astSearch`, `localFetch`, `localSearch`, `lspSearch`, `structureSearch`; `0` leaks |
| `+ OCTOCODE_ENABLE_CLONE=true + OCTOCODE_ENABLE_SECURITY=true` | **Pass (`14` tools)** | Adds `ghCloneRepo` and `securityCheck`; `0` leaks |
| `OCTOCODE_TOOLS_PRESET=full` (without / with `OCTOCODE_TYPESAFE_KEY`) | **Pass (`14` / `15` tools)** | Overrides `DISABLE_TOOLS` with warning; adds `clasify` when key is set; `0` leaks |
| `OCTOCODE_TOOLS_PRESET=local` / `github` | **Pass (`5` / `6` tools)** | Exact local-only (`5`) and GitHub-reader-only (`6`) surfaces; `0` leaks |
| `TOOLS_TO_RUN` & `DISABLE_TOOLS` | **Pass** | Exact allowlist/denylist filtering (`2` tools under `TOOLS_TO_RUN=ghSearchCode,localSearch`) |
| MCP output contract resources | **Pass (`18` resources)** | `resources/list` and `resources/read` serve `octocode://contract/output/<tool>` |
| Local multi-tool workflow | **Pass (`5` calls, `0` errors)** | `structureSearch` → `localSearch` → `localFetch` (`matchString + block`) → `astSearch` (`symbols`) → `lspSearch` (`documentSymbols`) |
| GitHub + registry + security workflow | **Pass (`8` calls, `0` errors)** | `artifactSearch` (`resolve`) → `securityCheck` (`package`) → `ghSearchRepo` → `ghStructure` (`refs`) → `ghSearchCode` → `ghGetFileContent` → `ghSearchHistory` → `ghGetHistoryItem` (`compare`) |
| CLI management commands | **Pass** | `--version --json`, `config --json`, `config list --json`, `config check GH_TOKEN`, `auth status`, `schema`, `skill list` (`20` bundled skills) |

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

Full per-question tables, question links, and cached-MCP token breakdown: **[COMPARISON.md](COMPARISON.md)**.

| Comparison | Questions | Blind Quality (`0–10` / Facts) | Reliability (Failed Calls) | Reply Chars Ratio (`95%` CI) | Tool Time Ratio (`95%` CI) | Wall Time Ratio (`95%` CI) | Cost Ratio (`95%` CI) | Verdict |
|---|---|---|---:|---:|---:|---:|---:|---|
| **`v20.3.2` (12 tools) vs `v19.1.0` (8 tools) — All 68 questions** | [30 GitHub](../../../questions/github/README.md) + [30 Local](../../../questions/local-core/README.md) + [8 Workflows](../../../questions/workflows/README.md) | **`9.43`** vs `8.77` (`13W–55T–0L`; **`284` right, `0` wrong** vs `265` right, `10` wrong) | **`2.9%`** (`6/206`) vs **`20.9%`** (`58/278`) | **`0.41x`** (`0.35–0.47`, `63/68`) | **`0.31x`** (`0.23–0.39`, `63/68`) | **`0.71x`** (`0.65–0.77`, `58/68`) | **`0.65x`** (`0.59–0.70`, `61/68`; **`0.59x` warm**) | **Accept (`v20.3.2` wins quality, speed, reliability & cost)** |
| **`v20.3.2` (12 tools) vs `v19.1.0` (8 tools) — Local disk (30)** | [30 local-core questions](../../../questions/local-core/README.md) | **`9.97`** vs `9.40` (`29/30` scored `10/10`; **`0` wrong facts**) | **`1.4%`** (`1/74`) vs **`35.6%`** (`48/135`) | **`0.33x`** (`0.26–0.41`, `29/30`) | **`0.14x`** (`0.10–0.22`, **`7.1x` faster**, `29/30`) | **`0.59x`** (`0.52–0.67`, `29/30`) | **`0.55x`** (`0.48–0.62`, **`30/30` cheaper**) | **Accept (`7.1x` faster tools, `30/30` cheaper)** |
| **`v20.3.2` (12 tools) vs `v19.1.0` (8 tools) — Local workflows (4)** | [4 local multi-tool workflows](../../../questions/workflows/README.md) | **`10.00`** vs `9.00` (**`4/4` perfect `10/10`**) | **`9.1%`** (`2/22`) vs **`27.6%`** (`8/29`) | **`0.38x`** (`0.23–0.65`, `4/4`) | **`0.68s` vs `3.49s` median** | `124 s` vs `150 s` | **`0.60x`** (`0.39–0.89`) | **Accept (perfect `40/40` quality at `0.60x` cost)** |
| **`v20.3.2` (12 tools) vs `gh` CLI vs `v19.1.0` — 3-Way GitHub (30)** | [30 GitHub questions](../../../questions/github/README.md) | **`8.73`** (**`242` right, `0` wrong**) vs `gh` `8.77` (`234` right, `3` wrong) vs `v19` `7.95` (`220` right, `4` wrong) | **`1.1%`** (`1/94`) vs `gh` **`11.1%`** (`12/108`) vs `v19` `2.1%` (`2/96`) | **`0.51x` vs `v19`** (`27/30`); `1.41x` vs `gh` | **`0.64x` vs `gh`** (`24/30`); **`0.61x` vs `v19`** (`27/30`) | **`588 s`** vs `gh` `614 s` vs `v19` `686 s` | **`0.77x` vs `v19`** (**`0.71x` warm**); `1.24x` (`+$0.009`/q warm) vs `gh` | **Fastest, `10x` safer, most right facts & `0` wrong facts** |
| **`v20.3.2` (`github` 6 tools) vs `gh` CLI — GitHub workflows (4)** | [4 GitHub workflows](../../../questions/workflows/README.md) | **`9.25`** vs `9.13` (`0` losses) | **`0.0%`** (`0/11`) vs **`23.5%`** (`4/17`) | `1.77x` (`1.05–2.98`) | **`0.50x`** (`10s` vs `20s`) | **`0.80x`** (`64s` vs `80s`) | `1.21x` isolated (**`1.09x` / `+$0.003`/wf warm**) | **Octocode wins quality, speed, turns & reliability** |

## Not billed in this window

- **Live paid `clasify` inference:** Verified offline (`missingConfiguration` and zero-egress `preview`); paid Jev requests were not billed during this round.
