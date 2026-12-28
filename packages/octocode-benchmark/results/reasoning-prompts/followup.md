# Follow-up responses

The three agents received their respective prefixes from [fixture.json](fixture.json) followed by this common brief.

> Standalone exercise. No tools, files, skills or delegation. Answer in English in at most 180 words. Give a team an actionable breakdown of this project. A CLI and an MCP server share an engine. Replace their silent search-result truncation with executable continuations. Search results are ordered rows, sometimes with identical text. The response budget covers the complete serialized JSON in bytes. Rows are indivisible and no evidence may be lost. A caller can retry any continuation. Files can change between calls. Plan only.

## Ordinary English

**Goal:** Following every continuation reconstructs the original ordered results exactly once, including identical rows. Retrying a continuation returns the same page.

| Owner | Work |
|---|---|
| Contract | Define executable continuation calls, oversized-row disclosures, and explicit errors for expired or invalid continuations and insufficient response budgets. |
| Engine | Freeze an immutable result snapshot on the first request. Assign each row an ordinal. Bind opaque continuation tokens to the snapshot, query, next ordinal, and budget. Keep reads idempotent. |
| Pagination | Measure complete serialized UTF-8 JSON, including metadata and the continuation. Select the largest fitting prefix of whole rows. Return an indivisible oversized row alone with disclosure and a continuation when needed. If even the required envelope cannot fit, report the minimum viable budget. |
| CLI and MCP | Expose the shared engine’s continuation in each interface’s executable syntax. Include interface-specific JSON overhead in budgeting. |
| Verification | Test duplicate rows, Unicode, escaping, exact byte boundaries, oversized rows, retries, file changes, and snapshot expiry. Walk every page through both interfaces and compare ordered rows against the frozen baseline. |

Agree on snapshot retention and the oversized-response exception before implementation.

## Greek logic

**Acceptance criterion** — Following every continuation reproduces the original ordered rows exactly once, including duplicates. Retrying a continuation returns the same page.

| Owner | Work |
|---|---|
| Engine | Capture an immutable snapshot on the first search. Identify each row by position. Keep snapshots available for the promised retry period. |
| Contract | Define a ready-to-run continuation containing a snapshot reference and next position. Specify explicit errors for unavailable snapshots. Never silently rerun against changed files. |
| CLI and MCP | Share pagination logic. Measure each complete response in serialized UTF-8 bytes, including escaping, envelope and continuation. Advance only past emitted rows. Omit the continuation on the final page. |
| QA | Reassemble pages and compare with the snapshot. Test duplicates, retries, concurrent file edits, multibyte characters, escaping, exact budget boundaries and both transports. |

**Decision required** — A hard budget cannot accommodate an indivisible row larger than the available space. Approve a disclosed oversized single-row response, or return an explicit error with the minimum required budget and a continuation that retries the same position.

## Matched English logic

**Contract team** — Define `next` as a directly executable call that returns the next page. Following one chain must reproduce every ordered row exactly once. Identical rows retain distinct positions. Retrying a call returns the same page.

**Engine team** — Capture an immutable result snapshot before serving page one. Bind each opaque continuation to the snapshot and next row index. Keep reads non-consuming. Define snapshot retention and return an explicit expiration error if the snapshot becomes unavailable. Never silently restart against changed files.

**Transport team** — Have both adapters measure the complete serialized UTF-8 response, including wrappers, escaping and `next`. Choose the largest fitting prefix of whole rows. Check the terminal page separately because it omits `next`.

**Decision needed** — An indivisible row plus required metadata can exceed a hard cap. Approve a disclosed single-row overrun or provide a separate retrieval channel. A hard cap alone cannot guarantee delivery.

**Test team** — Run both interfaces against duplicate rows, Unicode, escaped characters, exact byte boundaries, oversized rows, retries, file changes and expiration. Compare reconstructed results with the original snapshot.
