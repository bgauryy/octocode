# v20 after the per-tool rating and fix rounds: 68 + 34 questions

> **Superseded for every comparison with v19 and `gh`.** The stored v19 and `gh` answers used here ran on Claude Code
> 2.1.334, before agent behavior changed on 2026-12-03; the v20 runs came after it. Use the
> [same-version round](../20.0.0-2026-12-05-v20-same-host/README.md). The v20 columns and the list of changes stand.

The v20 arm alone was run again on build `20.0.0+86085a69` (native SHA-256 `a48a6284…628c`, all release gates green),
against the stored v19 and `gh` answers of the
[12-03 runs](../20.0.0-2026-12-04-v20-after-research-fixes/README.md), graded blind again in both answer orders. One
pass; one pass varies by about ±10%.

## Result

Answer quality is the highest measured for v20, with fewer missing facts and almost no empty sessions. Tokens fell on
the local questions and overall against yesterday's build; on the GitHub questions they are flat against yesterday's
build and above this morning's 8,000-character-page build.

| 68 questions, v20 vs v19 | Yesterday's v20 (`b19abbe4`) | This build |
|---|---:|---:|
| Quality (v19: 8.69 / 8.56 as regraded) | 9.63 | **9.74** |
| Facts right / missing / wrong | 300 / 25 / 0 | **310 / 14 / 1** |
| Cost | $7.60 | **$7.17** |
| New input tokens | 1,137,543 | **1,037,709** |
| Reply characters | 1,891,188 | **1,679,016** |
| Tool calls (failed) | 351 (12) | 352 (**6**) |
| Sessions that ended without an answer | 2 | 1 |

| By set | Quality | Cost | Tool calls (failed) |
|---|---|---|---|
| 30 GitHub questions | 9.50 → **9.78** | $4.33 → $4.32 | 185 (0) → 206 (4) |
| 30 questions on disk | 9.98 → **10.00** | $2.00 → **$1.79** | 109 (9) → **91 (1)** |
| 4 GitHub workflows | 7.50 → **9.75** | $0.33 → $0.34 | 19 → 19 |
| 4 workflows on disk | 10.00 → 7.50 | $0.95 → **$0.72** | 38 (3) → 36 (1) |

The drop on the disk workflows is one session (W9) that ended on a progress note without its answer (graded 0); the
other three scored 10. W7 (callers of an interface method) kept 10 at $0.18 instead of $0.41.

| 34 questions, v20 vs `gh` | Yesterday's v20 | This build | `gh` CLI |
|---|---:|---:|---:|
| Quality | 8.71 | **9.84** | 8.38 |
| Facts right / missing / wrong | 228 / 54 / 0 | **270 / 12 / 0** | 222 / 52 / 1 (+7 unsupported) |
| Sessions that ended without an answer | 4 | **0** | 0 |
| Cost | $4.16 | $4.32 | $1.29 |
| New input tokens | 657,687 | 646,631 | 151,853 |
| Reply characters | 1,147,542 | 1,113,061 | 201,911 |

Against this morning's 8,000-page build ([token A/B](../20.0.0-2026-12-04-v20-token-ab/README.md), mean of 3 passes on
the same 34 questions): cost $3.91 → $4.32, new input 566k → 647k, quality as graded 9.53 → 9.84. The page rules added
today (one automatic page per query of a batch; a bounded reply within two pages returned whole), the outline lead and
the enclosing-symbol data make first replies larger; they are the first suspects for the tokens given back and have
not been tested apart.

## What changed in this build

Each tool was rated twice by an independent agent on five criteria and on the standing bar (a location on every
finding, a very large file and a megabyte-long line, follow-up calls made only from values copied out of replies), with
fix rounds between. Ratings moved from 6-8 to 7-9 (12 tools up, 3 flat, none down); 174 of 185 follow-ups (94%) needed
no guess, up from 91%. The ledger of ratings and defects per tool is kept outside the repository
(`.octocode/tmp/rate/ratings.md`).

| Area | Change | Evidence |
|---|---|---|
| Paging | Pages follow `responseChars` and fill (structureSearch, localSearch, astSearch, ghStructure, ghSearchRepo); `limit` sizes page 1 only on four tools; one top-level `next` reaches every asked section of a history item | localSearch at a 30,000 page: 12 calls → 2; nodejs/node refs 33 → 2; ghGetFileContent over 318 stored calls: 473 pages → 345 |
| Locations | `worktree`, `upstream`, `repoPath` on local rows; enclosing declarations on astSearch and lspSearch rows; `path` always stated where entries are relative to it | follow-up tests per tool |
| Huge inputs | Long lines served as hit windows with columns; minified-file reads; a file over the read bound is partial, never "absent" | minified match read 57 pages → 6; a 7.6 MB header now `fileTooLarge` with a call that finds the hit |
| Row forms | One-line hits (localSearch), one-line history rows, listings relative to the root, empty lines left out inside windows, HTML comments left out of bodies | localSearch −16.9% reply characters; workflow-run rows 399 → 228 characters |
| Search | ghSearchCode `matchString` (any one alternative), `include` / `exclude` / `testCode`; ghStructure the same filters; compare `include` on commits; `sections:["hunks"]` | flask search with tests excluded 5,634 → 1,840 characters |
| Reuse | Search answers reused within a disclosed window; held trees; cache keys independent of term order | repeated repo search 0.7-1.1 s → 0.125 s |
| lspSearch | `through` marks calls dispatched through an interface or trait; later pages continue on page 1's answer | Rust trait callers 1 row → 7; later pages 16 s → 0.4 s |
| Security | The on-disk index holds only text a read shows unredacted (pack format v4) | index-level tests |

## Limits

| Limit | Effect |
|---|---|
| One pass | About ±10%; the GitHub-set token comparison with the three-pass A/B is across runs |
| The stored arms were graded again | v19 and `gh` quality moved by up to 0.2 between gradings of the same answers |
| Questions Octocode is developed against | As in the earlier rounds |
| Not tested apart | Which of today's rules cost the tokens given back on GitHub questions |

## Setup

| | |
|---|---|
| Manifests | [shared tools](../../../harness/rounds/20.0.0-2026-12-04-v19-v20-shared-tools-6.json), [`gh`](../../../harness/rounds/20.0.0-2026-12-04-v20-gh-6.json); `bench run --arms v20`, stored arms copied into the new campaigns |
| Runner / judge | `claude-sonnet-5-5` / `claude-opus-5-5`, blind, both answer orders |
| Raw records | `~/octocode-bench-20261202/campaign-shared-tools-6/`, `campaign-v20-gh-6/` |
