# Scorecard: Octocode `20.4.0`, `2026-12-10`

| Round | Value |
|---|---|
| Version | `@octocodeai/octocode-mcp` `20.4.0+49f2e3c1` (`@octocodeai/octocode-core@21.8.0`, SHA-256 `8f382faac1fe…a231`) |
| Compared with | `octocode-mcp@19.1.0` (last published) and `gh` CLI `2.96.0` (same-host `CC 2.1.341` on GitHub) |
| Surfaces | CLI (`octocode-mcp <command>`) and the stdio MCP server |
| Agents and judges | Isolated agent sessions, one at a time; blind `claude-opus-5-5` judge, re-graded in reverse order |
| Full comparison | [COMPARISON.md](COMPARISON.md) · execution (speed, memory, processes): [EXECUTION.md](EXECUTION.md) · [localSearch vs rg](LOCALSEARCH-VS-RG.md) |

> Every arm (`v20`, the `gh` CLI and `v19`, on all 68 questions) ran on the same **Claude Code `2.1.341`** host (`mixedHosts: false`, 0 rate-limited sessions, 0 session timeouts, 0 empty answers); runs that overlapped a laptop sleep were set aside and re-run, and every judge verdict was audited to cover every arm.

## Verdict

| Area | Verdict | Blocking items |
|---|---|---|
| Core tools (all 17 tools, CLI = MCP parity, pagination) | **Ready** | None (`36 / 36` end-to-end cases, `426 / 426` checks passed, `0` failed, `0` unverified) |
| Configuration, presets & MCP surface | **Ready** | None (`10 / 10` surface configurations verified, `0` disabled-tool instruction leaks, `18` output-schema resources readable) |
| Security (redaction, credential denylist, path policy) | **Ready** | None (`190 / 190` end-to-end security checks passed across CLI and MCP) |
| Skills (20 bundled in `octocode-mcp` + `octocode-graph`) | **Ready** | None (`27 / 27` skills `OK`, `0` errors, `0` warnings, `74 / 74` script tests, `79` self-test cases) |
| Benchmark (v20 vs v19 and `gh` CLI) | **Quality tied with v19 (68 / 68) and `gh` (30 / 30), 0 wrong facts; cheaper than both (GitHub $3.53 vs `gh` $3.73 and v19 $6.11; local $1.69 vs v19 $5.99); 0 failed calls on the `github` preset and local** | None ([COMPARISON.md](COMPARISON.md)) |
| **Overall** | **Ready** | **None** |

## End-to-end tool & surface verification (`dev e2e --tier all`)

Run against the v20 build across both CLI and one persistent MCP stdio session, walking every top-level `next` cursor to completion and comparing against external oracles (`gh api`, npm registry, OSV, `api.deps.dev`, and ground-truth fixtures):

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

## MCP surface measurements

| Preset / Surface | Tools | `tools/list` JSON Schema | `initialize` instructions | Turn-1 cached prefix |
|---|---:|---:|---:|---:|
| `OCTOCODE_TOOLS_PRESET=local` | `5` | `20,757` chars | `2,972` chars | — |
| `OCTOCODE_TOOLS_PRESET=github` | `6` | `21,023` chars | `2,946` chars | `11,969` tok |
| `default` (no flags) | `7` | `23,623` chars | `3,024` chars | — |
| Benchmark shared (`local` + `clone`, no `artifactSearch`) | `12` | `43,538` chars | `3,361` chars | `21,253` tok |
| `OCTOCODE_TOOLS_PRESET=full` (no key / with key) | `14` / `15` | `49,539` / `59,010` chars | `3,525` / `3,845` chars | — |

## Security

| Check ([list](../../../CHECKS.md#security)) | Verdict | Evidence |
|---|---|---|
| Partial redaction (value-only `[REDACTED-…]`) | **Pass** | Verified across `localSearch`, `localFetch`, views, and byte windows (`190`-check security suite) |
| Large-file & page-boundary masking | **Pass** | Multi-page walks never split or expose a secret across cursor boundaries |
| Credential files withheld (`.env`, `.env.example`, keys) | **Pass** | Unconditionally withheld locally and on GitHub |
| Symlinks & path traversal (`..`, outside `ALLOWED_PATHS`) | **Pass** | Refused with allowed roots named; benchmark sessions isolated to `{clones}` |
| Tokens and refusals | **Pass** | Missing `OCTOCODE_TYPESAFE_KEY` returns `missingConfiguration` with zero egress |
| Processes | **Pass** | Harness `stopSessionProcesses` and MCP close leave `0` stray processes |

## Benchmark summary

Same host (Claude Code `2.1.341`), one pass, blind `claude-opus-5-5` judge in both orders. Full tables and ratios: **[COMPARISON.md](COMPARISON.md)**.

| Comparison | Quality (0–10), head-to-head | Failed tool calls | Model calls | Median tool time | New input + output / total tokens | Cost |
|---|---|---:|---:|---:|---:|---:|
| 34 GitHub + workflows, all three judged together: v20 12 tools vs `gh` CLI vs v19 | **9.71** vs 9.69 vs 9.60; scored 10: 24 / 24 / 22 of 34; 32 tied, 2 split | **3 of 217** vs 13 of 361 vs 5 of 269 | **179** vs 196 vs 214 | **3.91 s** vs 7.73 s vs 5.73 s | 734k vs **725k** vs 1,200k / 6.07M vs **3.23M** vs 10.58M | $4.31 vs **$4.06** vs $6.85 |
| 30 GitHub: v20 `github` preset vs `gh` CLI | 9.67 vs 9.77, 30 / 30 tied | **0 of 167** vs 11 of 327 | **142** vs 173 | **3.67 s** vs 7.73 s | **636k** vs 668k / 3.49M vs **2.95M** | **$3.53** vs $3.73 |
| 30 GitHub: v20 12 tools vs v19 | 9.67 vs 9.67, 30 / 30 tied | 3 of 195 vs 4 of 239 | **161** vs 188 | **3.91 s** vs 5.73 s | **674k** vs 1,073k / **5.54M** vs 9.28M | **$3.96** vs $6.11 (0.61×) |
| 30 local: v20 vs v19 | **10.00** vs 9.87, 30 / 30 tied | **0 of 89** vs 53 of 271 | **98** vs 226 | **0.19 s** vs 4.76 s | **280k** vs 1,030k / **2.64M** vs 11.40M | **$1.69** vs $5.99 (0.29×) |
| 8 workflows: v20 vs v19 | 10.00 vs 10.00, 8 / 8 tied | **0 of 55** vs 11 of 122 | **42** vs 97 | — | **165k** vs 511k | **$0.97** vs $3.12 |
| All 68: v20 vs v19 | **9.85** vs 9.79, 68 / 68 tied | **3 of 339** vs 68 of 632 | **301** vs 511 | **1.49 s** vs 5.37 s | **1.12M** vs 2.61M / **9.56M** vs 27.64M | **$6.62** vs $15.23 (0.41×) |
| 30 GitHub, second run: v20 `github` preset vs the same `gh` answers | 9.67 vs 9.73, 30 / 30 tied | **0 of 165** vs 11 of 327 | **144** vs 173 | **3.71 s** vs 7.73 s | **604k** vs 668k / 3.36M vs **2.95M** | **$3.37** vs $3.73 (0.95×) |
| 30 GitHub: v20 + `clasify` offered / instructed | 9.63 / 9.60, 30 / 30 tied | 0 of 181 / 0 of 217 | 149 / 170 | 3.36 s / 3.56 s | 632k / 675k; 5.43M / 6.62M | $3.72 / $4.08 |

`clasify` was called 0 times when offered and once in 34 questions when the prompt asked for it.

## Not billed in this window

- **Live paid `clasify` inference:** offline checks pass (`missingConfiguration` and the zero-egress `preview`). In the two benchmark rounds that listed `clasify` with a real key, agents made 1 call in 68 sessions (one paid `evaluate` on gh-Q30).
