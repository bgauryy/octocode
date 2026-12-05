# Results index

The version timeline of Octocode's benchmark and the index of every stored round. This file, the
[per-question baselines](baselines/) and the round reports under `rounds/` are tracked. Raw measurements
and transcripts in `campaigns/` are local and gitignored. Keep raw records immutable: these
are what new versions are compared against ([METHOD.md](../METHOD.md#compare-a-new-version)). Folder names
are relative to `results/` unless they start with `campaigns/` (relative to the benchmark package).
Raw evidence of every round (answers, verdicts, transcripts, receipts) lives in `campaigns/<version>-<date>-<purpose>/`. New rounds follow [METHOD.md](../METHOD.md#record) and the setup in [TESTING_ENV.md](../TESTING_ENV.md).

## Version timeline

Newest first. Each new round adds a row: version, date, binary, scorecard, and its headline against the
previous version and the stored baselines.

| Version | Date | Build | Round (scorecard or stored folder) | Headline |
|---|---|---|---|---|
| 20.0.0 final build of 12-05, one pass against each | 2026-12-05 | release build `20.0.0+92775355` (`e94ebe7a…2b8b`), all arms fresh on Claude Code 2.1.336, all gates and the end-to-end suite green | [Results](rounds/20.0.0-2026-12-05-v20-final/README.md) | 34 vs `gh`: quality 9.76 vs 9.47 (level without one `gh` session that ended without an answer), cost $4.28 vs $4.47 (ratio 0.98, no difference), tool calls 216 (1 failed) vs 402 (15), no rate-limited or no-answer v20 session; 68 vs v19: quality 9.88 vs 9.75, cost $6.91 vs $15.06 (0.42×, lower on 68 of 68), tool calls 355 (2) vs 621 (66); session tokens level with the same-version round's build; replay 0 of 339 calls lose evidence, reply characters -5.4% |
| 20.0.0 with the line prefix, every arm on one Claude Code version | 2026-12-05 | release build `20.0.0+561738a3` (`6e9272ae…c042e`), all arms on Claude Code 2.1.336 | [Results](rounds/20.0.0-2026-12-05-v20-same-host/README.md) | 68 questions vs v19: quality 9.91 vs 9.47, facts missing 11 vs 36, cost $6.76 vs $13.76 (0.455×), tool calls 352 (4 failed) vs 599 (55); 34 vs `gh`: quality 9.38 vs 9.68 (level without one session that ended without an answer), cost $3.82 vs $3.98, tool calls 179 (0 failed) vs 367 (14); line prefix: new input −9% against the 12-04 build, 0 of 543 replayed calls lose evidence; one pass |
| 20.0.0 after the per-tool rating and fix rounds | 2026-12-04 | release build `20.0.0+86085a69` (`a48a6284…628c`), all gates green | [Results](rounds/20.0.0-2026-12-04-v20-swarm/README.md) | **Comparisons with v19 and `gh` superseded by the 12-05 same-version round** (stored arms ran before the 12-03 behavior change). v20 columns: 68 questions quality 9.63 → 9.74, cost $7.60 → $7.17, new input −9%; 34 vs `gh`: quality 8.71 → 9.84 (`gh` 8.38), facts missing 54 → 12, empty sessions 4 → 0, cost $4.16 → $4.32; one pass |
| 20.0.0 token A/B: 8,000-character default page | 2026-12-04 | release builds `20.0.0`: base `b19abbe4…91ce`, candidate `dee1b22e…2ddd` (default page 8,000, read and history steering, pager fix) | [Results](rounds/20.0.0-2026-12-04-v20-token-ab/README.md) | 34 GitHub questions × 3 passes: new input 0.86× (0.81–0.91), cost $4.19 → $3.91, quality 9.79 vs 9.74 (empty sessions out), 9.30 vs 9.53 as graded; support bar 0.85 missed |
| 20.0.0 after the research fixes vs stored v19 and `gh` | 2026-12-04 | release build `20.0.0+fc253506`, native SHA-256 `b19abbe4…91ce`; v20 arm only, stored v19/`gh` answers regraded | [Results](rounds/20.0.0-2026-12-04-v20-after-research-fixes/README.md) | vs v19 9.62 vs 8.69 (21 won, 2 lost); vs `gh` 8.71 vs 8.57 (11 won, 4 lost); every loss an empty session (6 of 102); same-host cost 0.87× the previous build on GitHub questions |
| 20.0.0 every tool rated | 2026-12-03 | release build `20.0.0+fc253506` | [Scorecard](rounds/20.0.0-2026-12-03-all-tool-ratings/README.md) | 17 tools, `dev e2e` 35 cases green; scores 8.6–9.3 |
| 20.0.0 local tools, all seven dimensions | 2026-12-03 | local release build `20.0.0+7b92b0d1`, native SHA-256 `9bbd842a…393d`, CLI and MCP on the same pin | [Results](rounds/20.0.0-2026-12-03-local-ratings/README.md) | 47 questions, 169 calls, 0 CLI/MCP differences, a cold agent 12/12 first try; localSearch, localFetch, structureSearch and astSearch 9.3, lspSearch 9.0, all at 100% weight (11-18: 8.3, 8.7, 9.2, 8.7, 6.7) |
| 20.0.0 vs 19.1.0, GitHub and local tools, third run | 2026-12-03 | packed release build `20.0.0+3de4132e`, native SHA-256 `beb91289…c998`, vs `19.1.0`; cache warmed per arm; isolated from the repository | [Results](rounds/20.0.0-2026-12-03-v19-v20-shared-tools-3/README.md) · [summary](../../../docs/V20.md#results) | 68 questions, one pass, 136 sessions: quality 9.15 vs 8.71 (9 wins, 3 losses, 56 ties); failed calls 7% vs 21%; cost $3.48 vs $5.25 (0.63×, 0.57–0.70); GitHub 0.80×, disk 0.50× |
| 20.0.0 vs its own CLI vs read-only `gh`, third run | 2026-12-03 | packed release build `20.0.0+3de4132e`, native SHA-256 `beb91289…c998` (reads several names per `matchString` call), through MCP (6 GitHub tools) and through its CLI in Bash (`octocode-mcp` and its 6 GitHub tools), vs `gh` 2.96.0 read-only; cache warmed per arm; all isolated from the repository | [Results](rounds/20.0.0-2026-12-03-v20-gh-3/README.md) · [summary](../../../docs/V20.md#against-the-github-cli) | 34 GitHub questions, one pass, 102 sessions, fresh Sonnet 5.5, blind Opus 5.5 judge with answer keys, three answers per prompt: quality MCP 8.94, CLI 8.65, `gh` 8.54 (MCP vs `gh` 3 wins, 2 losses, 26 ties, 3 unresolved); missing facts 35 / 44 / 49; failed calls 0% / 14% / 11%; cost $1.77 / $2.16 / $1.29 (MCP 1.36× `gh`, 1.23–1.51; CLI 1.69×) |
| 20.0.0 instruction A/B: list the parts, think after each reply | 2026-12-03 | packed release builds `20.0.0+3de4132e`: base `beb91289…c998`, candidate `e380b483…1dc4` (instruction steps 1 and 6 only) | [Results](rounds/20.0.0-2026-12-03-v20-quality-ab/README.md) | 34 GitHub questions, three passes, 204 sessions: candidate rejected. Quality 8.53 vs 8.73 (2 wins, 5 losses, 91 ties, 4 unresolved); facts missed 130 vs 117; replies followed by thinking 19% vs 19%; cost 0.96× (0.91–1.02) |
| 20.0.0 vs read-only `gh`, second run | 2026-12-02 | packed release build `20.0.0+3de4132e`, native SHA-256 `cc7d8b4e…e4d4` (bare-fields warning removed, instruction step 6 changed), its 6 default GitHub tools, vs `gh` 2.96.0 through the read-only wrapper; both isolated from the repository | [Results](rounds/20.0.0-2026-12-02-v20-gh-2/README.md) · [summary](../../../docs/V20.md#against-the-github-cli) | 34 GitHub questions (Q1–Q30, W2–W5), one pass, 68 sessions, fresh Sonnet 5.5, blind Opus 5.5 judge with answer keys: quality 8.69 vs 8.51 (4 wins, 2 losses, 25 ties, 3 unresolved); cost $1.85 vs $1.28 (per question 1.40×, 1.25–1.58); failed calls 1% vs 10%; time 15.7 s vs 17.0 s, input 45.7k vs 27.3k tokens (medians) |
| 20.0.0 vs 19.1.0, GitHub and local tools, second run | 2026-12-02 | packed release build `20.0.0+3de4132e`, native SHA-256 `cc7d8b4e…e4d4` (bare-fields warning removed, instruction step 6 changed), vs `octocode-mcp` 19.1.0 from npm, both installed outside the repository; same tools as the first run | [Results](rounds/20.0.0-2026-12-02-v19-v20-shared-tools-2/README.md) · [summary](../../../docs/V20.md#results) | 68 questions (30 GitHub, 30 on disk, 8 workflows), one pass, 136 isolated sessions, fresh Sonnet 5.5, blind Opus 5.5 judge with answer keys: quality 9.20 vs 8.93 (8 wins, 2 losses, 57 ties, 1 unresolved); cost $3.35 vs $5.54 (per question 0.60×, 0.54–0.67); failed calls 7% vs 20%; time 13.7 s vs 20.9 s, input 70.8k vs 139.4k tokens (medians) |
| 20.0.0 vs read-only `gh` | 2026-12-02 | packed release build `20.0.0+3de4132e`, native SHA-256 `fc270795…01ff`, 12 tools, vs `gh` 2.96.0 through the read-only wrapper; both isolated from the repository | [Results](rounds/20.0.0-2026-12-02-v20-gh/README.md) | 34 GitHub questions (Q1–Q30, W2–W5), one pass, 68 sessions, fresh Sonnet 5.5, blind Opus 5.5 judge with answer keys: quality 8.63 vs 8.87 (2 wins, 4 losses, 26 ties, 2 unresolved); cost $1.93 vs $1.31 (per question 1.45×, 1.31–1.60); failed calls 1% vs 12%; time 15.9 s vs 17.4 s (median); replaces every earlier v20 vs `gh` row; first run of the [second](rounds/20.0.0-2026-12-02-v20-gh-2/README.md) |
| 20.0.0 vs 19.1.0, GitHub and local tools | 2026-12-02 | packed release build `20.0.0+3de4132e`, native SHA-256 `fc270795…01ff`, vs `octocode-mcp` 19.1.0 from npm, both installed outside the repository; v19 8 tools, v20 12 (no `securityCheck`, `clasify` or package search) | [Results](rounds/20.0.0-2026-12-02-v19-v20-shared-tools/README.md) | 68 questions (30 GitHub, 30 on disk, 8 workflows), one pass, 136 isolated sessions, fresh Sonnet 5.5, blind Opus 5.5 judge with answer keys: quality 9.17 vs 8.82 (9 wins, 1 loss, 53 ties, 5 unresolved); cost $3.59 vs $5.16 (per question 0.68×, 0.62–0.73); failed calls 5% vs 19%; time 13.2 s vs 19.6 s, input 69.5k vs 138.4k tokens (medians); replaces every earlier v19 vs v20 row; first run of the [second](rounds/20.0.0-2026-12-02-v19-v20-shared-tools-2/README.md) |
| 20.0.0 vs 19.1.0, isolated | 2026-12-02 | packed release build `20.0.0+3de4132e`, native SHA-256 `fc270795…01ff`, vs `octocode-mcp` 19.1.0 from npm, both installed outside the repository | [Results](rounds/20.0.0-2026-12-02-v19-v20-isolated/README.md) | **Superseded** by the GitHub and local tools round (this one also gave v20 `securityCheck` and `artifactSearch`, v19 `npmSearch`): 70 questions (30 GitHub, 30 on disk, 10 workflows), one pass, 140 sessions with nothing of this repository in reach, fresh Sonnet 5.5, blind Opus 5.5 judge with answer keys: quality 9.31 vs 8.53 (13 wins, 2 losses, 55 ties); cost $3.76 vs $5.10 (per question 0.71×, 0.64–0.78); failed calls 5% vs 18%; time 14.7 s vs 22.6 s, input 78.6k vs 142.6k tokens (medians); replaces every earlier v19 vs v20 row |
| 20.2.0 sanity: every tool, schemas, workflows | 2026-11-26 | local dev build `20.2.0+08808283`, SHA-256 `c8d336ec…`, with tool sections and gated clauses | [Results](rounds/20.2.0-2026-11-26-sanity/README.md) | One reviewer, direct calls on CLI and MCP: all 17 tools right against `sed`, `rg`, `find`, `gh`, npm and OSV; small pages rebuild a 614-line file, 158 commits and 162 tree files exactly once; 12 of 12 workflows in the expected calls; provisional 8.0–9.8 (efficiency, timing and freshness not measured) |
| 20.2.0 local MCP vs `gh` | 2026-11-26 | local dev build `20.2.0+91434a43`, SHA-256 `cce5ad43…d928`; read-only `gh` 2.96.0 | [Results](rounds/20.2.0-2026-11-26-local-gh/README.md) | 30 GitHub questions, three interleaved passes, 180 sessions, fresh Sonnet 5.5, blind Opus 5.5 judge: quality tied (9.68 vs 9.70 on 88 valid pairs, 0 wins either way; two `gh` answers invalid from a harness defect); Octocode 580 vs 1,038 tool calls (0.56×), cost 1.19× `gh` (1.09–1.31), $13.24 vs $11.11; no measurable change from the earlier 26 November round (1.14×, 585 vs 1,005 calls) |
| 20.2.0 before vs after the cost changes vs `gh` | 2026-11-26 | base `20.2.0+505dd250`, SHA-256 `693637dd…7b93`; candidate `20.2.0+91434a43`, SHA-256 `eb8f75f2…e612`; read-only `gh` 2.96.0 | `campaigns/v20-base-cand-gh-2026-11-26` | 60 questions, three interleaved passes, 540 sessions, quality scored per fact: on disk the candidate costs 0.83× the base (95% interval 0.77–0.90), 295 vs 392 calls, failed calls 9.4% → 2.0%; on GitHub 1.02× (0.96–1.08), facts right 797 vs 799 of 846; candidate vs `gh` cost 1.14× (1.07–1.22), 585 vs 1,005 calls; loading schemas on demand costs 1.11× (1.05–1.18) |
| 20.2.0 vs 19.1.0 vs `gh` | 2026-11-25 | local release build `20.2.0+505dd250`, SHA-256 `693637dd…7b93`, vs `octocode-mcp` 19.1.0 vs read-only `gh` | `campaigns/v19-v20-gh-2026-11-25` | **Withdrawn 2026-12-02** (clones inside this repository; see the isolated round): All 60 questions and 10 workflows, every arm rerun, fresh Sonnet 5.5 per version, blind Opus 5.5 judge: quality tied at the ceiling (v20 10.00 on all 70, v19 9.83–10.00, `gh` 9.93–10.00); v20 vs v19: cost $6.97 vs $11.64 on the 60, 36% fewer calls, failed calls 13% → 5%; v20 vs `gh` on the 30 GitHub questions: 183 vs 318 calls, 31.3 s vs 33.6 s, $4.74 vs $3.72 |
| 20.2.0 surface before vs after context efficiency | 2026-11-24 | one 20.2.0 build, SHA-256 `6ec8617b…3474`; each arm's `tools/list` served by a proxy | [Results](rounds/20.2.0-2026-11-24-context-efficiency/README.md) | 69 questions (29 GitHub, 40 local): input tokens per answer 0.900× (95% CI 0.848–0.953), tool calls and output unchanged; correctness not judged |
| 20.2.0 vs 19.1.0 vs `gh`: workflows | 2026-11-24 | 20.2.0 vs `octocode-mcp` 19.1.0 vs read-only `gh` | [Results](rounds/20.2.0-2026-11-24-workflows/README.md) | **Withdrawn 2026-12-02** (clones inside this repository; see the isolated round): 10 questions that each take several tools, judged against answer keys: GitHub W1–W6 v20 9.7, `gh` 9.3, v19 7.4; on disk W7–W10 v20 9.8, v19 9.3 |
| 20.2.0 vs 19.1.0 vs `gh` | 2026-11-24 | 20.2.0 vs `octocode-mcp` 19.1.0 vs read-only `gh` | [Results](rounds/20.2.0-2026-11-24-v19-v20-gh/README.md) · [summary](../../../docs/V20.md#results) | **Withdrawn 2026-12-02** (clones inside this repository; see the isolated round): All 60 questions (30 GitHub, 30 on code on disk), fresh Sonnet 5.5 per version, blind Opus 5.5 judge: quality 9.69 vs 9.34 (v20 5 wins, v19 3, 49 ties, 3 unresolved); failed calls 26% → 5%, 51% fewer characters, 45% fewer input tokens counting cached, 26% lower cost. GitHub: `gh` 9.57, v20 9.52, v19 8.97; `gh` re-reads 73% fewer cached tokens |
| 20.2.0 vs 19.1.0 vs `gh`: workflows | 2026-11-23 | 20.2.0 vs `octocode-mcp` 19.1.0 vs read-only `gh` | [Results](rounds/20.2.0-2026-11-23-workflows/README.md) | **Withdrawn 2026-12-02** (clones inside this repository; see the isolated round): 10 questions that each take several tools, judged against answer keys: GitHub W1–W6 v20 10.0, `gh` 9.3, v19 7.6; on disk W7–W10 v19 9.6, v20 8.9 (an estimated count where an exact one was asked) |
| 20.2.0 vs 19.1.0 vs `gh` | 2026-11-23 | 20.2.0 vs `octocode-mcp` 19.1.0 vs read-only `gh` | [Results](rounds/20.2.0-2026-11-23-v19-v20-gh/README.md) | **Withdrawn 2026-12-02** (clones inside this repository; see the isolated round): All 60 questions (30 GitHub, 30 on code on disk), fresh Sonnet 5.5 per version, blind Opus 5.5 judge: quality 9.59 vs 9.32 (v20 5 wins, v19 2, 52 ties); 47% fewer characters, 38% fewer input tokens counting cached, 43% lower cost. GitHub: `gh` 9.55, v20 9.45, v19 8.95; `gh` re-reads 79% fewer cached tokens |
| 20.2.0 | 2026-11-22 | staged host `881395dd…15813` | [Staged tool and core audit](rounds/20.2.0-2026-11-22-staged-audit/SCORECARD.md) | All 17 tools exercised. The public clone workflow and three older connected regressions passed. A contradictory Go release warning caps artifactSearch at 4.0. Provisional mean 8.6/10. |
| 20.2.0 | 2026-11-22 | dev build `9599f78a…eed12` | [Results and ratings](rounds/20.2.0-2026-11-22-core-context/SCORECARD.md) · [Core context inventory](rounds/20.2.0-2026-11-22-core-context/CONTEXT.md) · [Workflow receipts](rounds/20.2.0-2026-11-22-core-context/EFFICIENCY.md) | Fresh results and measured descriptions, schemas and instructions for all 17 tools. The follow-up live archive check passed. The provisional 17-tool mean is 8.7/10. |
| 20.2.0 | 2026-11-22 | dev build `62f112ed…8949a7` | [Public tool recheck](rounds/20.2.0-2026-11-22-tool-recheck/SCORECARD.md) | All 17 tools rated across local, GitHub, package, security and classifier workflows. Provider-backed verification on the rebuilt host was limited. |
| 20.2.0 | 2026-11-21 | dev build `e246ff42…a405f` (`20.2.0+56f67471`, after fix round 5) | [Rating round 4](rounds/20.2.0-2026-11-21-ratings-round-4/SCORECARD.md) | Not ready: rater average 8.6 (round 3 8.2), gated 8.1 (7.6), correct 9.5; 34 round-3 issues fixed, 12 partly; lspSearch uncapped; astSearch and graphQuery still capped at 4 (R4-K1 silent miss after an unterminated key block, R4-G1 symbol impact wrong both ways); R4-C1 search `classification` bills without a cap; 42 findings in FINDINGS.md |
| 20.2.0 | 2026-11-20 | dev build `cb4b7786…a422` (`20.2.0+4476eb38`, after fix round 4) | [Rating round 3](rounds/20.2.0-2026-11-20-ratings-round-3/SCORECARD.md) | Not ready: rater average 8.2 (round 2 8.0), correct 9.4; every re-tested round-2 issue fixed or partly fixed; astSearch, lspSearch and graphQuery capped at 4 by new silent misses or a wrong count (R3-K1, R3-K2, R3-G1); 48 findings in FINDINGS.md |
| 20.2.0 | 2026-11-20 | dev build `c6e1e3ab…10cd` (`20.2.0+69024e9f`, dirty tree) | [Independent ratings, 12 dimensions](rounds/20.2.0-2026-11-20-independent-ratings/SCORECARD.md) | Not ready: 8 independent raters, all 17 tools; rater average 8.0 (previous 7.8), correct 9.4; lspSearch, securityCheck and ghStructure capped at 4 by the correctness gate (K1, K2, P1, GR1); 58 findings frozen in FINDINGS.md |
| 20.2.0 | 2026-11-18 | release pin `3d691596…14a4` (round 3 `bin-r4l`, snapshot of the dirty tree) | [17-tool ratings](rounds/20.2.0-2026-11-18-tool-ratings/SCORECARD.md) | Not ready: ghSearchCode and securityCheck capped at 4 (walk refused after 625 files; false "no fix" for prerelease-only fixes); others 6.7–9.4; graphQuery cap lifted; 42 defects (2 blockers, 4 major) |
| 20.2.0 | 2026-11-15 | host release `bfe156c1…502b` | Deep efficiency and freshness | 8,696 Rust tests; fresh 17-tool CLI/MCP acceptance/131 pages; 70 independent cache scenarios; 12 Rust operations and real-workspace replay; smaller multiline output, comparable scoped speed, cumulative provisional ratings |
| 20.2.0 | 2026-11-15 | host release `4e2052ae…4f35` | Claude handoff follow-up | Replay after eviction, inline Rust test relevance and input-repair disclosures; 8,663 Rust tests passed, fresh CLI/MCP acceptance and qualified timing observations; prior comparative scores remain attached to their build |
| 20.2.0 | 2026-11-14 | repaired host release `c4f7ee4e…1c0` | 17-tool ratings | 120 owned questions (inventory, not 120 claimed passes), per-tool 1–10 dimensions, rg/ast-grep/gh-lean/LSP comparisons; three evidence-contract repairs and completed final-build checks |
| 20.2.0 | 2026-11-14 | host release, SHA-256 `0dd29415…0d2d`, commit `73cddf5b32` plus shared dirty tree | advanced capability scorecard | Fresh rg/ast-grep/gh-lean/direct-LSP comparisons: selected local/semantic evidence agrees; expert outputs smaller; graph queries faster in sample; explicit gh cache reverses the tested hybrid speed advantage; annotated-tag object gap |
| 20.2.0 | 2026-10-29 | native CLI, binary SHA-256 `30c301e0…a073`, commit `cb94ad744` plus uncommitted tree | `github30-v20-2026-10-29` | GitHub 30: correctness 9.57; 15,590 characters per question; 1.43× leaner than v18; gh-lean 0.47× v20's characters at 8.83 correctness; warm 1.5–2.3× faster than v18, cold 1.3–2.0× slower |
| 20.2.0 pre-release (`local-mcp-v9`, native 20.2.0) | 2026-10-10 | local MCP build | `local-30q-2026-10-10` | local core 30: correctness 10.0 vs lean shell 9.60; shell used 0.81× the characters; 19.1.0 used 2.32× |
| 20.x pre-release (`mcp-v9`) | 2026-10-10 | local MCP build | `lean-vs-mcp-30q-2026-10-10` | GitHub 30: correctness parity with gh-lean (8.83 vs 8.87); gh-lean leaner |
| 19.1.0 (published) | 2026-10-10/12 | `npx` | `lean-vs-mcp-30q-2026-10-10`, `local-30q-2026-10-10`, `pi-published-161933-2026-10-12` | the comparison point for the pre-release v20 builds |

Tool renames between v18 and v20 (needed to compare per tool across versions) are in
[baselines/release-notes-v18-v20.md](baselines/release-notes-v18-v20.md).

## Per-question baselines (tracked)

| File | What it holds |
|---|---|
| [baselines/github30.md](baselines/github30.md) | per question: characters and correctness for v20, gh-lean, v18, plain gh |
| [baselines/local-core30.md](baselines/local-core30.md) | per question: characters, calls, seconds and correctness for the pre-release v20 build, its clasify variant, 19.1.0 and the lean shell |
| [baselines/release-notes-v18-v20.md](baselines/release-notes-v18-v20.md) | v18 → v20 tool map: renames and what changed per tool |


## Rounds (tracked)

The 22 November 2026 core-context round includes the [blocker inventory and ratings for all 25 skills](rounds/20.2.0-2026-11-22-core-context/BLOCKERS-AND-SKILLS.md).

Every folder under `rounds/` is listed here; add a line when a round lands. Keep the newest scorecards; fold older ones into a timeline row.

`rounds/<version>-<date>/SCORECARD.md`, one per round, from the [scorecard template](../briefs/SCORECARD.md).
- [20.2.0 vs 19.1.0 vs `gh`, 2026-11-24](rounds/20.2.0-2026-11-24-v19-v20-gh/README.md): all 60 research questions
  again on fresh Sonnet 5.5 agents, with new, cached and output tokens per question; the
  [workflow questions](rounds/20.2.0-2026-11-24-workflows/README.md) beside it.
- [20.2.0 vs 19.1.0 vs `gh`, 2026-11-23](rounds/20.2.0-2026-11-23-v19-v20-gh/README.md): all 60 research questions on
  fresh Sonnet 5.5 agents, with new, cached and output tokens per question.
- [20.2.0 — rating round 4, 2026-11-21](rounds/20.2.0-2026-11-21-ratings-round-4/SCORECARD.md): the same 8 lanes and
  12 dimensions after fix round 5; findings in [FINDINGS.md](rounds/20.2.0-2026-11-21-ratings-round-4/FINDINGS.md),
  each lane's report in [lanes/](rounds/20.2.0-2026-11-21-ratings-round-4/lanes/).
- [20.2.0 — rating round 3, 2026-11-20](rounds/20.2.0-2026-11-20-ratings-round-3/SCORECARD.md): the same 8 lanes and
  12 dimensions after fix round 4; findings in [FINDINGS.md](rounds/20.2.0-2026-11-20-ratings-round-3/FINDINGS.md).
- [20.2.0 — independent ratings on 12 dimensions, 2026-11-20](rounds/20.2.0-2026-11-20-independent-ratings/SCORECARD.md):
  8 rater agents on fresh questions against ground truth, CLI plus MCP checks on the same binary; findings in
  [FINDINGS.md](rounds/20.2.0-2026-11-20-independent-ratings/FINDINGS.md).
- [20.2.0 — all 17 tool ratings, 2026-11-18](rounds/20.2.0-2026-11-18-tool-ratings/SCORECARD.md):
  newest build (round-3 pin), 5 lanes, CLI and MCP, two capped tools with verified causes.
Earlier 20.2.0 rounds (2026-11-14 and 2026-11-15: advanced comparisons, 17-tool ratings, final verification, deep
efficiency, handoff follow-up, full round, workflow efficiency, live CLI usage) were removed from the tree; their
headlines stay in the timeline above and the files stay in git history: `git show 6717848eb:packages/octocode-benchmark/results/rounds/<folder>/<file>`.

## GitHub research, 30 questions ([questions/github](../questions/github/README.md))

| Folder | Date | Arms | What it holds |
|---|---|---|---|
| `github30-v20-2026-10-29` | 2026-10-29 | Octocode v20 CLI, gh-lean (stored answers) | The v20 headline: answers, per-call logs (`metrics.json`), blind packet, Opus 5.5 verdicts with swapped re-judges, v18-vs-v20 timing, `per-question.md`, frozen `harness/` (historical, not runnable) |
| `lean-vs-mcp-114934-2026-10-09` (raw: `campaigns/lean-vs-mcp-114934-2026-10-09`) | 2026-10-09 | gh-lean, MCP v3/v4/v9/v10, extras, published 19.1.0 | **The stored gh-lean baseline answers** that new Octocode rounds are judged against |
| `lean-vs-mcp-30q-2026-10-10` | 2026-10-10 | MCP v9, gh-lean, 19.1.0 | correctness parity with gh-lean; gh-lean leaner |
| `output-quality-2026-10-16`, `release-review-rebuilt-2026-10-15`, `release-fixes-2026-10-16` | 2026-10-15/16 | MCP builds vs gh-lean | release checks against lean gh |
| `pi-local-163239-2026-10-12`, `pi-published-161933-2026-10-12`, `pi-local-vs-published-164221-2026-10-12`, `pi-local-now-vs-published-231129-2026-10-12` | 2026-10-12 | local build, published 19.1.0, gh-lean (pi runner) | build against published release |
| `local-3arm-q1-10-2026-10-09` | 2026-10-09 | gh, gh-lean, MCP v5–v8 | Q1–Q10 iteration runs |

## Local code, pinned clones

| Folder | Date | Set | Arms | What it holds |
|---|---|---|---|---|
| `local-30q-2026-10-10` | 2026-10-10 | local-core | local MCP v9/v10, clasify v9, 19.1.0, lean shell | the local headline: Octocode 10.0 vs shell 9.60 correctness; shell 0.81× characters |
| `local-native-terra-2026-10-17` (raw: `campaigns/terra-cli-ab-20261017T094616Z`) | 2026-10-17 | local-scenarios | native CLI vs shell | exploratory, not one fresh agent per question |
| `local40-terra-goals-2026-10-13`, `LOCAL_MATRIX`, `local-goals`, `local-overview` | 2026-10-13 | local-goals | local MCP ± clasify | goals ablation |
| `local-ranking-2026-10-13`, `read-tool-ranking-2026-10-13` | 2026-10-13 | local | read and ranking variants | context savings by ranking |

## Classification (clasify, JEV)

| Folder | Date | What it holds |
|---|---|---|
| `mcp-clasify-ab-111154-2026-10-09` | 2026-10-09 | MCP with clasify on vs off, GitHub |
| `gated-jev-2026-10-13`, `gated-jev-github30-2026-10-13`, `gated-jev-local40-2026-10-13`, `gated-jev-github`, `gated-jev-local`, `gated-jev-*-datasets`, `gated-jev-accounting-2026-10-13`, `gated-jev-evidence-2026-10-13`, `GATED_JEV_GITHUB_MATRIX`, `GATED_JEV_LOCAL_MATRIX` | 2026-10-13 | gated clasify enabled vs disabled, 30 GitHub and 40 local questions |
| `terra-goals-2026-10-13`, `github30-terra-goals-2026-10-13` | 2026-10-13 | goals with and without JEV |
| `selective-guidance-2026-10-13`, `selective-guidance-{github30,local40,transfer12}*`, `SELECTIVE_GUIDANCE_*_MATRIX`, `selective-semantics-2026-10-13`, `review-classification-2026-10-13` | 2026-10-13 | clasify guidance variants |
| `beta-jev-all-tools-20261017T131700Z` | 2026-10-17 | beta and JEV all-tool recheck |

## Retired lanes (kept, no longer run)

Local models through FreeLlama or Ollama with the native tools. These compare models, not
Octocode with a competitor, and are no longer part of the benchmark.

| Folder | Date |
|---|---|
| `local-model-all-tools-20261017T1520`, `local-model-search-20261017T143311Z`, `local-model-tools-pilot-20261017T1510`, `local-model-issues-and-options-20261017`, `jev-local-model-pilot-20261017`, `mac32-model-selection-20261017`, `devstral-native-pilot-20261017`, `bonsai-native-ollama0406-20261017`, `gemma-local-instructions-20261017T142630Z`, `gemma-without-freellama-20261017T142950Z`, `gemma-without-freellama-20261017T142958Z`, `freellama-mcp-smoke-20261017T141737Z`, `ollama-native-smoke-20261017T141117Z` | 2026-10-17 |

## Other

| Folder | What it holds |
|---|---|
| `archive-unified-2026-09` | September–October 2026 unified-results archive (dedup, production review, `s12`, `ff-final2`, `p7-final` runs) |
| `runs` | per-run records from the old summary scripts |
| `campaigns/*` | raw transcripts, answers, receipts and judge attempts for the October campaigns; historical JSON keeps original command paths; archive relocation is recorded separately |
