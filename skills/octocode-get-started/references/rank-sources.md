# Choose the next source to verify
Read short lists directly. Use this offline helper for a large collection of text excerpts with local citations. For a tool query, image, file or website, use the [scout guide](scout.md) instead. The helper never fetches references or calls a provider.

## Try it offline

Run from this skill's directory with Node. This synthetic exercise prints a request without sending it or writing files.

```sh
node scripts/rank-sources.mjs --example | node scripts/rank-sources.mjs
```

Expect one preview with `each:true` and separate questions about gains and misses. The helper gives each question a batch-specific key. It restores your question names when ranking. Citation text stays local.

## Prepare a real inventory

Use `--example` as a template for `sources.json`. Keep a new directory per run. Each `ref` identifies a repository revision, path and span or a paper version and section. Put the actual excerpt in `text`. Keep the inventory unchanged. Identical text shares one unit and keeps every citation.

- Research or brainstorming — ask one `noul` per observable condition. Include the strongest objection. Use instructions, criteria describing true or false cases, or both.
- One destination per record — replace `questions` with the pair below. Use this only when the alternatives are mutually exclusive.

```json
{
  "kind":{"type":"choice","instructions":"Which step is the main subject?","criteria":{"retrieval":"Build a shortlist.","ranking":"Reorder existing candidates."}},
  "fits":{"instructions":"Is this about building or reordering a shortlist?"}
}
```

## Preview before spending

```sh
node scripts/rank-sources.mjs < sources.json > preview.json
octocode-mcp clasify --input preview.json --json
```

Check the destination, evidence, questions, model and request ceiling. Exclude secrets. Set `maxRequests` in the inventory (default 1). If anything changes, regenerate the preview. After approval copy the request to `approved.json` and remove only `preview`. Keep the generated keys intact. Run once. MCP callers can save the complete JSON result instead.

```sh
octocode-mcp clasify --input approved.json --json --all-pages > reply.json
node scripts/rank-sources.mjs --rank reply.json < sources.json
```

## Verify and resume

- **Independent questions** — `nextReads` picks the strongest unchecked yes (at least 0.7) per question. Each selected unit lists every question it scored yes on, including secondary matches. Open `sources[unit]` once and check each claim before marking it inspected. Ties follow input order.
- **No strong lead** — if `nextReads` is empty, check `unscored`, warnings and coverage. Keep `rankings` for audit. Never promote the highest weak score to a recommendation. Send the reader back to exact sources or widen retrieval. An empty list cannot establish absence.
- **Exclusive routing** — verify `routes` against the original. Each needs a declared choice and a same-unit fit of at least 0.7. The fit tests whether any label applies. Inspect `review` separately.

For independent questions, record inspected refs in a JSON array such as `["paper A, results"]`. Rerun locally with `node scripts/rank-sources.mjs --rank reply.json --checked checked.json < sources.json`. Checking one mirror skips that excerpt in suggestions only. Keep every required citation in the coverage ledger.

**Batch mismatch** — recover the exact inventory and reply from the same run. The helper rejects changed plans, mixed keys and older untagged replies. Never relabel an old result. If recovery fails, read sources directly or preview a new run within authorization.
