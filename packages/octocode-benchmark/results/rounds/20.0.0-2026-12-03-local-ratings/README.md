# Octocode 20.0.0 local tools: ratings on all seven dimensions, 3 December 2026

All five local tools answered every question correctly, and every walk rebuilt its evidence exactly once.
Nothing caps a score. This is the first round since [11-18](../20.2.0-2026-11-18-tool-ratings/SCORECARD.md)
to measure efficiency against a rival, timing and freshness, so every score covers 100% of the rubric's weight.

| Tool | Score | Correct | Schema/input | Output | Paging | Workflow | Efficiency | Freshness | 11-26 (provisional) | 11-18 (100%) | Confidence | Main deduction |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---|
| localSearch | 9.3 | 10 | 9 | 9 | 10 | 9 | 8 | 9 | 9.5 (80%) | 8.3 | high | `matchOnly` costs about 4× `rg -o` for the same hits (a line and a column per hit) |
| localFetch | 9.3 | 10 | 9 | 9 | 10 | 9 | 8 | 9 | 9.5 (80%) | 8.7 | high | small reads cost 1.7× `sed -n` in envelope |
| structureSearch | 9.3 | 10 | 9 | 9 | 10 | 9 | 8 | 9 | 9.6 (70%) | 9.2 | high | small listings cost 2.5–2.8× `stat`/`find` |
| astSearch | 9.3 | 10 | 9 | 9 | 9 | 9 | 9 | 9 | 9.3 (60%) | 8.7 | high | one symbols walk; the lead the hint names is `related[1]`, not `[0]` |
| lspSearch | 9.0 | 10 | 9 | 8 | 9 | 9 | 8 | 9 | 8.4 (70%) | 6.7 | high (TS), medium (Rust) | one analysis error is stated three ways on every reply |

Scores follow [RATINGS.md](../../../RATINGS.md), weighted over all seven dimensions. A dimension checked by a single
probe scores at most 9. The 11-26 scores left out efficiency and freshness. Measured here, those two lower
localSearch, localFetch and structureSearch by 0.2–0.3 with no change in behavior. On the same five dimensions
as 11-26, those three still score 9.5, 9.5 and 9.6.

## Setup

| | |
|---|---|
| Binary | local release build `20.0.0+7b92b0d1`, native SHA-256 `9bbd842a…393d`, pinned by `dev pin`; tree at `17cc0ec48` with uncommitted changes |
| Surfaces | one persistent MCP session (the bare binary on a pipe) and the CLI on the same binary for every call: 99 comparisons, 0 differences after removing cursors, timings and `expiresAt` |
| Fixtures | copies of the `campaigns/20.2.0-2026-11-14-tool-ratings/` local and semantic fixtures, hashes verified; the native crates (3,604 `.rs` files) for stress |
| Oracles and rivals | rg 15.2.0, fd 10.5.0, ast-grep 0.45.0, `sed`/`stat`/`wc`; a direct LSP client to the same typescript-language-server, whose answers agree with the recorded `semantic/raw/direct-*.json`; rust-analyzer 1.99.0 |
| Agent check | one fresh `claude-sonnet-5-5` agent given only the served instructions and the five tools' schemas (20,850 characters) wrote one call for each of 12 tasks |
| Raw | `campaigns/20.0.0-2026-12-03-local-ratings/` (scripts, every reply in full) |

## What was measured

| Check | Result |
|---|---|
| Questions | 47: LS-01–07, LF-01–07, ST-01–07, AS-01–07, LSP-01–13, and 6 stress questions; 169 calls |
| Automatic checks | 79 of 81 passed; the 2 misses were wrong checks (two references share one line; `view:"files"` carries no `lsp` block), and both answers were verified by hand |
| Cold agent | 12 of 12 first calls accepted and correct; no repair needed |
| Pagination | 9 walks (search hits with declarations, whole files up to 3,606 lines, a 9,009-character line, listings, symbols, references) each rebuilt the oracle exactly once; an MCP cursor resumed on the CLI |
| Freshness | an edit to a copy showed on the next call for all five tools; lspSearch also on restore |
| Near misses | 11 malformed calls, each refused with the field to use and a runnable example (`matchStrings`, `range`, `sort.by:"size"`, `language`, `query`, `line:0`, `occurrence:5`, `startLine` at row level), or dropped with a warning (`contextLines` on callers) |

## Efficiency against the rival

| Case | Octocode | Rival |
|---|---|---|
| Count `terminal_limit` in crates | 86, warm 26 ms (cold 362 ms) | `rg -o \| wc -l` 86, 107 ms |
| Every line holding it | 2 pages, 18.6k chars | `rg -n` 14.1k chars (1.32×) |
| Count `.rs` files | 3,604, one call, 30 ms | `fd \| wc -l` 3,604, 45 ms |
| `terminal_limit($$$A)` calls | 5, warm 46 ms (cold 116 ms) | ast-grep 5, 644 ms |
| Largest file, 3,606 lines | 9 pages, 172k chars; outline 11.2k | the file 139k chars (1.24×) |
| A 613-line declaration | one call with `block:true`, no range needed | ast-grep for the range, then `sed` |
| A call inside `outer` | 192 chars | ast-grep JSON 3,161 chars |
| TS definition, references, callers | cold 0.37–0.63 s with the server start, warm 3–9 ms; callers in one call | raw LSP 0.3–2 ms warm, after the client's own setup; callers in two requests |
| Rust definition | cold 3.4 s (rust-analyzer indexing), then 4–24 ms | — |

## Findings

No finding changes an answer. They are listed by weight.

| # | What | Where | Effect |
|---|---|---|---|
| 1 | The instructions say warnings name "each normalized value", but value-preserving readings (`"1"` → `1`, `3.0` → `3`) are silent by design (`runtime-base/src/contracts/normalize.rs`) | served instructions, Replies | an agent may read no warning as no normalization; the value read is the same either way |
| 2 | One analysis error appears as `analysisContext.errorCount`, as `partialReasons` and as a 210-character warning on every reply in that document | lspSearch | repeated context per call |
| 3 | `view` says "countLines, countMatches: per file" without saying that countMatches counts occurrences | localSearch schema | the cold agent flagged it as unclear, then answered correctly |
| 4 | The qualified-call hint names "the related rule with `any`", which is `related[1]`; `related[0]` is a syntax tree | astSearch empty match | the agent must pick the second lead |

## What limits this round

| Limit | Effect |
|---|---|
| One pass, one machine | timings are single samples; cold times include parallel gate runs on the same machine for part of the round |
| Rust LSP | one smoke crate; Python and Go servers not exercised |
| One agent check | 12 tasks on one model; real multi-step sessions not run |
| Questions Octocode is developed against | the LS/LF/ST/AS/LSP sets are the campaign's standing questions |
