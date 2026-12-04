# Token A/B: an 8,000-character default page, 34 GitHub questions × 3 passes

The candidate cut new-input tokens by 14% and cost by 7% per pass, at the same graded quality. That misses the
pre-registered support bar (a ratio of at most 0.85) by 0.006, so the hypothesis stays unresolved. The negative control
also failed as written (see Controls).

| | base `b19abbe4` | cand `dee1b22e` |
|---|---:|---:|
| New input per question (cache writes) | 18.9k | **16.6k**: ratio 0.86 (95% 0.81–0.91) |
| Cost per pass | $4.19 | **$3.91** |
| Quality, empty sessions left out of both arms | 9.79 | 9.74 |
| Quality as graded | 9.30 | **9.53** |
| Facts right, empty sessions left out | 95.9% | 95.0% |
| Facts right as graded | 90.1% | **92.8%** |
| Sessions that ended on a progress note | 5 | 2 |

Per question, on the 30 GitHub questions (geometric means): cost 0.92 (0.87–0.96), reply characters 0.91 (0.84–0.99),
tool calls 1.00, model calls 1.02, cached re-reads 1.01.

## What the candidate changed

| Change | Where |
|---|---|
| Default reply page 20,000 → 8,000 characters (one default for the shared `responseChars` field) | core `limits.ts` `DEFAULT_RESPONSE_CHARS` |
| Read steering: "Read what you will cite: matchString with every name … or view: symbols, then ranges around hits" (reverted after the round: read styles did not change, and the earlier text keeps its "one manifest key" rule) | core `tools/_read.ts` `READ_FIRST` |
| History steering: "Ask only needed sections"; the patch page size stated from the limit | core `tools/ghGetHistoryItem.ts` |
| A trailing-sibling split no longer drops the parent path, which lost a PR review comment at any page size | native `response/row_pages` |

## What the agents did

| | base | cand |
|---|---:|---:|
| Calls that set `responseChars` themselves (passes 1–2) | 12 of 394 | 95 of 420 (20,000 ×44, 30,000 ×26) |
| File-read characters, 30 GitHub questions (passes 1–2) | 1.49M | 1.44M |
| ghSearchCode characters | 226k | 179k |

The read steering did not change how agents read: matchString, ranges and whole reads kept the same shares. Ranges
carry half of all file-read characters in both arms. The saving came from smaller pages of search, history and
structure replies, and from page-1 replies that no longer overflow.

## Controls

| Control | Result |
|---|---|
| Fidelity: `bench replay` of 200 stored calls, then row `next.*` branches walked for every call that lost items | pass: nothing lost; 9 losses were `--` separators (harness fixed), 6 were reachable through `next.patches`, `next.files` or `next.readHits`, 1 was a real pager defect (fixed) |
| Positive: a default-page reply is at most 8,000 characters | pass: no default reply over 8,000 characters (cursor calls inherit a raised page) |
| Negative: a reply under 8,000 characters is identical in both builds | **fail**: 6 of 144 split into two pages, losing nothing. Windows count view characters while the page counts escaped UTF-16 units |

## Limits

| Limit | Effect |
|---|---|
| Pass 1 base answers reused from [campaign v20-gh-5](../20.0.0-2026-12-04-v20-after-research-fixes/README.md) (same host 2.1.335, earlier run) | Passes 2–3 ran both arms side by side: ratio 0.81 (0.74–0.91), cost $4.21 → $3.73. This check was chosen after seeing the data. |
| GitHub questions only | Local tools share the default page and were not measured here |

## Setup

| | |
|---|---|
| Manifest | [20.0.0-2026-12-04-v20-token-ab](../../../harness/rounds/20.0.0-2026-12-04-v20-token-ab.json), passes raised to 3 by the stopping rule |
| Runner / judge | `claude-sonnet-5-5` / `claude-opus-5-5`, blind, reverse-order regrade on gaps of 2 or more |
| Raw records | `~/octocode-bench-20261202/campaign-v20-token-ab/` |

## After the round

Fixed in the same tree, then `dev gates`:

| Change | Evidence |
|---|---|
| Windows are cut in the units the reply is published in (escaped UTF-16, each line's own gutter, `--` separators), not view characters with fixed reserves | replay of the stored calls at 8,000: pages 1,419 → 1,385, first-reply items 52,339 → 54,968, replies under 8,000 characters that split 24 → 14 |
| The local index never writes a path a reply shows redacted (pack format v3) | index-level test: 4 home files held a credential-named path, now 0 |
| An LSP references page no longer restarts because its own anchor was written moments before | `runtime_one_walk` under load: failed 2 of 2, now passes 3 of 3 |
| 23 tests that assumed the 20,000 page now size their fixtures from the constant | `dev test:dev` per crate |

