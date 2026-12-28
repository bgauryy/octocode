# Where the extra 7,814 input tokens came from

The [30-question comparison](README.md) used **226,723 input tokens after cache for MCP and 218,909 for gh**. Responses to tools and further model requests are the first place to investigate. Reducing the opening prompt alone would miss the largest difference.

## Measured model usage before the changes

For each [request](requests.csv), subtract cached from input. Group step 1 of each question separately from all its later model requests. Both groups include whatever the provider actually billed as uncached context. Step 1 is the opening request of a turn in an ongoing session. It does not measure cold startup in isolation.

| MCP minus gh | First requests | Later requests | Input minus cache | Output | Model requests |
|---|---:|---:|---:|---:|---:|
| Astra | −534 | +7,517 | +6,983 | +808 | +12 |
| Sol | −5,368 | +6,199 | +831 | −1,623 | −1 |
| Both | −5,902 | +13,716 | +7,814 | −815 | +11 |

The 417 request records reconcile to [all four sessions](summary.csv) for input, cached and output. [Grouping matched questions](agents.csv) by request count shows two different problems.

| When MCP made… | Astra pairs | Astra extra input after cache | Sol pairs | Sol extra input after cache |
|---|---:|---:|---:|---:|
| More requests | 13 | +5,631 | 8 | −1,608 |
| The same number | 14 | +2,544 | 14 | −6,113 |
| Fewer requests | 3 | −1,192 | 8 | +8,552 |

Astra spent more on follow-ups. On Sol a single Vue review accounted for +8,417 despite fewer requests. That question's two MCP replies cost an estimated 14,954 tokens. The three shell replies cost about 5,601. Removing the question would reverse the sign for Sol, so it stays in the score.

Across both models, file reads accounted for 112,246 of 171,526 [estimated MCP reply tokens](payloads.csv). History item reads accounted for another 51,032. Together that is 95.2%. A tool reply estimate describes payload only. It cannot measure cache reuse, wrapper costs, internal reasoning or the causal effect of an extra call.

## Design review

| Proposal | Decision | Risk or safeguard |
|---|---|---|
| Remove batches or repeat repository fields | Keep both batching and shared scope | Sharing saved an estimated 1,972 argument tokens. Extra round trips can cost more than a repeated field. |
| Read a whole function for every match | Ask for nearby lines around a condition and a declaration for a complete body | A common identifier can expand into several unrelated bodies. Keep quotations exact. |
| Always fetch PR files before patches | Inspect the inventory for broad questions with unknown paths. Fetch known paths directly. | Include relevant tests. A complete review still requires the entire requested scope and every page. |
| Drop patch line numbers or summarize matches | Keep line numbers and exact source. Omit redundant gap markers in eligible batches. | Check that every line and separator can be rebuilt from the reply alone. |
| Shorten citations | Group references by path and revision with claim-specific line anchors | Never shorten away evidence needed to verify a claim. |

## Vue scope experiment

The question asks for two concrete scenarios and the roles of both runtime packages in [Vue PR 15035](https://github.com/vuejs/core/pull/15035/files), head `2c2b92d5f2018959d9c54050119132b21e72d392`. This is a strategy comparison on the original server. The paths and assertion patterns were chosen after inspection. It measures what a targeted read could save, without predicting whether a researcher would choose those selectors.

| Top-level page budget | Full PR calls | Full PR reply estimate | Targeted calls | Targeted reply estimate | Change |
|---|---:|---:|---:|---:|---:|
| Default | 8 | 15,967 | 4 | 7,747 | −51.5% |
| 48,000 characters | 2 | 14,878 | 2 | 7,112 | −52.2% |

Both walks followed continuations to completion for their respective scopes. Full requested body, files and patches. Targeted requested files, then batched two patch reads.

1. Include `**/src/*.ts` for the five implementation patches.
2. Include `**/__tests__/hydration.spec.ts` and match any of `test(`, `test.todo(`, `toMatchInlineSnapshot(`, `.showSuspense =`, `resolve()` with two lines before and four after.

The targeted replies contain the anchor handoff and unresolved async removal across both runtimes, test assertions for the surviving sibling after resolution and the outstanding pure Vapor test. They omit PR prose, other specs and unmatched setup. The implementation-only variant took 4,521 tokens at the larger budget and missed the tests. We rejected it as a default. These estimates use o200k_base and exclude model requests and answers.

## Frozen builds after paired implementation and review

Baseline `b8514b24bb5e` is the [scored build](verification.md). Candidate `abc6a239eb5007d444149aceb43e0a46eff0358dff6e057cbd9d04094f9fbf1d` includes the reviewed core text, regenerated contract and Rust presenter. Both used the shared checkout. Researchers' prompts and the question bank were unchanged.

| Bare MCP measurement | Before | After | Change |
|---|---:|---:|---:|
| Startup instructions, estimated tokens | 91 | 91 | 0 |
| Seven default tools, estimated tokens | 4,580 | 4,578 | −2 |
| Compact JSON with both, estimated tokens | 4,675 | 4,673 | −2 |
| Same combined JSON, UTF-8 bytes | 18,780 | 18,786 | +6 |
| 24 mixed batches, estimated reply tokens | 11,831 | 11,118 | −6.0% |
| Four batches across files or repositories | 2,734 | 2,413 | −11.7% |
| All 28 targeted batches | 14,565 | 13,531 | −7.1% |
| Same 28 replies, UTF-8 bytes | 45,096 | 43,692 | −3.1% |

Only the default descriptions or field notes for `ghGetFileContent`, `ghSearchHistory` and `ghGetHistoryItem` changed. All seven structural input schemas match across pins. The seven output resources are discoverable under `octocode://contract/output/<tool>` and match the corresponding CLI output help, ignoring its final newline. The server does not publish a formal `outputSchema` in the tool list. The CLI shows per-row requirements for a standalone query. The MCP batch also accepts repository fields on the envelope.

The native change applies only to complete, index-matched read batches. The presenter remembers eligibility flags without storing search text. For eligible sparse hits the line numbers encode each gap. A separate `scopes` string can carry the original declaration index. [Decoding rules](../../../../docs/TOOL_DATA_CONTRACT.md) apply independently to every row. Context, partial reads, redacted evidence and cursor responses keep their original representation.

### Replay details

Both pins handled the same 52 requests and 69 pages each. In 28 targeted batches, 34 rows changed representation. Reconstructing them restored all content, identity and status fields. The other 41 pages agreed after normalizing opaque cursors and expiry times. Independent CLI review covered 13 batches and 32 rows. Both a separate decoder and the parity checker restored the raw JSON evidence, including continuation tails.

| Eight batches per file | First pattern | Second pattern | Before | After |
|---|---|---|---:|---:|
| [is source/index.ts](https://github.com/sindresorhus/is/blob/e9c026c611c1160eaad50da00be4e676b626018f/source/index.ts) | `isNumber` | `isString` | 5,123 | 4,856 |
| [Express lib/application.js](https://github.com/expressjs/express/blob/43fca52d28a422c8be48fd489cbd4f2d6152bab6/lib/application.js) | `router` | `app.route` | 3,929 | 3,537 |
| [Local numbered.rs](../../../octocode-native/crates/runtime-base/src/response/numbered.rs) | `numbered_row` | `gutter_units` | 2,779 | 2,725 |

Pair a plain first match with each second selector. Use a miss, plain match, whole block, two context lines each side, lines 1–32, invalid symbols plus match, compact and auto. This includes three deliberate misses and three deliberate invalid siblings. The 18 ordinary successes alone fell from 9,656 to 9,109 tokens. Express resolved to the same SHA on both builds.

The four additional batches paired Express with `lib/request.js` matching `req.`, is with `readme.md` matching `is.string`, local `gutter_units` with `runtime/src/runtime/row_indices.rs` matching `index`, and the two repositories' first patterns together. Controls covered single reads, blocks, context, ranges and whole files with all continuations.

An independent live replay of Vue on both builds returned identical data for each fixed selection after removing the continuation pointer. Opaque cursor strings varied the estimated totals by a few tokens. Only changing the requested scope produced the large difference above.

### What remains unproven

The original traces show 72 multi-row file calls without a cursor, partial result or continuation out of 107 file calls. They do not identify which rows had recoverable gaps. Applying the targeted 7.1% saving to all 72 would overstate the result. The effect of the new guidance on model choices, quality, latency and provider input remains unmeasured. A new [paired agent comparison](../../SKILL.md) must use the same 30 questions and cache policy, keep judges blind, and report results separately for each model.

## Verification record

The first full gate attempt caught a missing standalone PR workflow hint. The author restored it, the reviewer verified the workflow, and the contract was regenerated and rebuilt. The checks below ran on the revised work. These checks do not constitute a full release gate pass.

| Check | Outcome |
|---|---|
| Sibling core | 2,195 tests passed, including single-tool guidance, schema examples and catalog budgets |
| Native CLI and MCP crate | 683 tests passed |
| Config and launcher | Contract check passed, 17 script checks, 277 config tests and 73 launcher tests passed |
| Development scripts, documentation and skills | 253 script tests passed, docs and skills verification passed |
| Both transports on frozen candidate | 52 cases, 477 calls, 930 checks, zero failures or unverified checks. Used 324 recorded provider answers. Live GitHub probes above are separate. |
| Repository static checks | The existing CLI timeout lint in [mcp_server.rs](../../../octocode-native/crates/cli/src/cli/mcp_server.rs) still reports nine uses against a limit of eight. The [earlier verification](verification.md) recorded this before the follow-up. No limit was raised. |
