# Anonymous engineering responses

## X

**Agree on two guarantees first.** Each search reads one immutable snapshot. Retrying a continuation returns the same page and successor. If one row plus required metadata cannot fit, return a budget error with the minimum bytes and a retry for the same position. If even that error cannot fit, reject the budget before searching.

| Owner | Work and acceptance |
|---|---|
| Engine | Persist ordered rows by occurrence index, including duplicates. Bind each cursor to the snapshot and next index. Retain snapshots for the promised retry lifetime. Unlimited retries require durable retention. |
| CLI and MCP, in parallel | Supply executable next calls and exact serializers to the shared paginator. Include the full envelope, escaping and continuation in byte counts. Emit only whole rows. Omit the successor on the final page. |
| QA, in parallel | Prepare an independent ordered fixture with duplicates, Unicode and escaped text. Test exact-fit budgets, one byte less and oversized rows. |

**Release after integration.** Walk both interfaces, edit files between calls and retry earlier cursors. Measure actual response bytes. Each uninterrupted walk must reproduce the fixture exactly, in order and with multiplicity.

## Y

**Goal:** Following continuations on either interface reconstructs the original ordered rows exactly once, including duplicates.

1. **Contract team** — Define a ready-to-run `next` call, a terminal response, and explicit errors for expired or unavailable snapshots. Include the unread position and recovery instructions. Restarting creates a new search.
2. **Engine team** — Freeze ordered results at search time. Store snapshots across CLI invocations and MCP requests. Bind each opaque continuation to the snapshot, query and next row index. Replaying it returns the same page without advancing shared state. Never deduplicate by text or silently rerun against changed files.
3. **Serialization team** — Measure complete UTF-8 JSON, including escaping, interface envelopes and `next`. Choose the largest fitting whole-row prefix. If one row cannot fit, return it alone with an oversized disclosure and continuation. Obtain approval for this budget exception. A hard cap requires a separate retrieval mechanism.
4. **Test team** — Compare both interfaces’ reconstructed sequences against frozen originals. Exercise duplicate rows, retries, file edits, expired snapshots, Unicode, escaping, exact byte boundaries, oversized rows and empty results. Verify every nonterminal page advances.

## Z

1. **Agree on the contract first.** Each page returns whole rows and an executable next call, absent on the last page. If a row plus required metadata exceeds the byte budget, agree to flag an oversized response or provide a separate retrieval path. A strict cap alone makes delivery impossible.
2. **Build the shared engine.** Freeze ordered row values at search time. Bind each continuation to the snapshot and next ordinal. Replaying it must return the same page after file edits. Define snapshot retention and return an explicit error on expiry. Measure complete serialized JSON in UTF-8 bytes, including escaping, metadata and the next call. Recheck after adding each row.
3. **Work in parallel once the contract is fixed.** CLI and MCP owners implement executable calls and supply their final serializers to the engine. An independent tester builds fixtures with identical rows, Unicode, escaping and oversized rows.
4. **Gate both interfaces.** Follow every next call, retry pages and edit files midstream. Compare the entire ordered sequence against the original snapshot, counting each page once. Check actual response bytes, forward progress, oversized handling and expiry.
