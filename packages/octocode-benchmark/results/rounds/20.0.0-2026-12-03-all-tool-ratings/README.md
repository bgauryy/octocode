# Octocode 20.0.0: every tool rated after the research fixes, 3 December 2026

All 17 tools answered every end-to-end case correctly on release build `20.0.0+fc253506` (native SHA-256
`b19abbe4…91ce`): `dev e2e --tier all`, 35 cases, 0 failed, 0 unverified, every listed `operation` and `view` sent, CLI = MCP
on every call. No score is capped. Scores follow [RATINGS.md](../../../RATINGS.md) over the dimensions measured; "–" is
not measured this round.

| Tool | Score | Correct | Schema/input | Output | Paging | Workflow | Efficiency | Freshness | Measured weight | Confidence | Main deduction |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---|
| localSearch | 9.3 | 10 | 9 | 9 | 10 | 9 | 8 | 9 | 100% | high | `matchOnly` costs about 4× `rg -o`; `relevance` has no stemming ("evicted" ≠ "evict") |
| localFetch | 9.3 | 10 | 9 | 9 | 10 | 9 | 8 | 9 | 100% | high | small reads cost 1.7× `sed -n` in wrapper text |
| structureSearch | 9.3 | 10 | 9 | 9 | 10 | 9 | 8 | 9 | 100% | high | small listings cost 2.5–2.8× `find` |
| astSearch | 9.3 | 10 | 9 | 9 | 9 | 9 | 9 | 9 | 100% | high | one symbols walk |
| lspSearch | 9.0 | 10 | 9 | 8 | 9 | 9 | 8 | 9 | 100% | high (TS), medium (Rust) | one analysis error stated three ways on each reply |
| ghSearchRepo | 9.2 | 10 | 9 | 9 | – | 9 | 8 | – | 85% | medium | `list` paging not walked |
| ghSearchCode | 8.8 | 9 | 9 | 9 | 10 | 9 | 7 | – | 95% | high | GitHub's index: default branch only, no regex |
| ghStructure | 9.0 | 10 | 9 | 8 | – | 9 | 8 | – | 85% | medium | three row shapes in one `files` list |
| ghGetFileContent | 9.1 | 10 | 9 | 9 | 10 | 9 | 7 | 9 | 100% | high | agents read whole files: 69% of reply characters in the 12-03 `gh` round |
| ghSearchHistory | 9.0 | 10 | 8 | 9 | 10 | 9 | 7 | 9 | 100% | high | seven operations in one schema (+1.6 KB); `diff` took 46 s over 2,381 commits |
| ghGetHistoryItem | 9.3 | 10 | 9 | 9 | 10 | 9 | 8 | 9 | 100% | high | a compare's files come only through the `next.files` branch |
| ghCloneRepo | 9.2 | 10 | 9 | 9 | – | 9 | 8 | 10 | 90% | medium | one sparse clone |
| artifactSearch | 9.2 | 10 | 9 | 9 | – | 9 | 8 | – | 85% | medium | npm only |
| securityCheck | 9.0 | 10 | 9 | 9 | – | 9 | 7 | 9 | 90% | high | seven checks take about 10 s |
| clasify | 8.6 | – | 8 | 9 | – | 9 | – | – | 40% | low | no billed answer run; preview and the missing-key refusal only |
| graphBuild | 8.7 | 9 | 8 | 9 | – | 9 | 8 | 9 | 90% | medium | tree-sitter edges: medium-confidence bindings remain |
| graphQuery | 8.8 | 9 | 8 | 9 | 10 | 9 | 8 | 9 | 100% | medium | schema 6.8 KB; `map` weights Rust sites above fan-in |

## What changed since the 12-03 local round and the 11-26 sanity round

| Change | Tools | Evidence in this round |
|---|---|---|
| Reads are exact by default (`output.minifyDefault` false) | localFetch, ghGetFileContent | a read without `view` equals `view: content` |
| GitHub Actions runs and paged job logs; Dependabot and code-scanning alerts; diff search through the clone store | ghSearchHistory, ghGetHistoryItem | runs match `gh api`; the failed job's log rebuilds exactly; `diff` matches `git log -S` |
| OpenSSF Scorecard from deps.dev, with its commit and the checks a published result leaves out | securityCheck | equals deps.dev's JSON; no Scorecard reads as unscored |
| Member name paths (`Outer/Inner/method`) without a line | lspSearch | resolves; an ambiguous path names every candidate |
| Relevance ranking (lexical BM25, experimental) | localSearch | expected file first; deterministic; paged |
| Edge confidence on every binding; `impact` floor; ranked `map` | graphQuery | the high floor drops only guesses; `map` ranks core.js first within its budget |
| A setting refusal carries no example of the same call | every tool with a setting gate | `materialize` and `diff` refusals |

The 11-26 scores (provisional, 60–80% weight, no efficiency) are not comparable one to one: this round measures
efficiency from the 12-03 rivals (local) and agent transcripts (GitHub).

## Setup

| | |
|---|---|
| Binary | `dev pin` of the release build `20.0.0+fc253506`, SHA-256 `b19abbe445fd52e4b0e25ae46a5a36569083d9220e312a51ab7700bf787691ce` |
| Correctness, paging, parity | `dev e2e --tier all` (skills-dev/octocode-dev/scripts/e2e/): fixture oracles, `gh api`, the npm registry, OSV and deps.dev at pinned tags |
| Efficiency | local: [12-03 local ratings](../20.0.0-2026-12-03-local-ratings/README.md) against rg, fd, ast-grep; GitHub: reply characters per tool in the 12-03 `gh` rounds |
| Gates | `dev gates` 16/16 (10,123 + 535 Rust tests, 2,090 core tests); `dev verify` exit 0 |
