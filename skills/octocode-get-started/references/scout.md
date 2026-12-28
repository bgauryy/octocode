# Scout unread evidence with `clasify`

**First decision.** Read short text lists, known spans and simple charts directly. Scout large unread pools when meaning changes the reading order. For ambiguous image matches, a second opinion can help distinguish similar objects or paper titles. Decide during the current read. Respect offline, supplied-only and advice-only requests. Without permission or tool access, use permitted reads and leave settings unchanged.

## Decide what the ranking will change

Retrieve candidates first. Preserve the order, revision and references. If the first few hits settle the question, stop. A classifier can reorder the list but cannot find a missing source. For an offline example, use the ranking helper in `octocode-get-started` or `octocode-research` when installed. Otherwise use the preview below.

- **Several sources can matter.** Ask one `noul` per independent condition. Keep separate queues for support and for evidence that could reverse the decision. Inspect the strongest rival even if it ranks low for support. A combined score can hide it.
- **One destination must win.** Use a `choice` with explicit alternatives and a separate `noul` describing when any alternative fits. Check both answers on the same unit. Route missing or uncertain fits to review. Verify the deciding fact before acting.
- **Everything must be covered.** Keep the original inventory, including quiet, failed and withheld items. Reconcile by stable source identity. Ranking only changes the order of checks. Never let it select a sample for a completeness claim.

## Choose a question

1. Name the decision and the observation that would change it. Narrow by path, revision, symbol or literal. Keep enough context to see the action.
2. Ask one observable question. Include the nearest false match. For a disputed claim, look for a counterexample as well as support. Keep independent conditions separate and check that they hold in the same case.
3. Check `source.tool` in `octocode-mcp schema clasify --view query` or the listed MCP schema. For a graph, tree or clone, take paths to a supported reader. Keep advisory checks in `securityCheck`. Never feed a judgment back as source evidence.
4. Use `evaluate` for hits or a file and `sections` for passages across files. For independent excerpts use `content` with `each:true` and retain the unit-to-source map. Use `view:"details"` to compare low scores.
5. For one PNG or JPEG use a whole-file source. For mixed evidence use `assets` with one reference per image in `content`. Apply text exclusions first. Ask which visible features distinguish the options. Check presence before location and verify edges, labels, axes and units on the original. Flag unreadable details.

To check “Every rate-limited job gets retried”, look for a branch that ends delivery. Adapt this preview to your paths. Run it through MCP `clasify` or pass the JSON to `octocode-mcp clasify`.

```json
{
  "queries": [{
    "operation": "evaluate", "preview": true, "maxRequests": 1,
    "source": {"tool": "localSearch", "query": {"rgCommand": "rg -C 4 429 src"}},
    "questions": {
      "stop": {
        "type": "noul",
        "instructions": "The 429 branch ends delivery of this job.",
        "criteria": {"true": "Drops the job permanently.", "false": "Logs the error and schedules another attempt."}
      }
    }
  }]
}
```

## Check before spending

- Keep secrets, private reasoning and held-out material out. A live call sends selected evidence, questions, `mainGoal` and `background` to the provider. Check destination, scope, omitted context and `requestsCeiling` when shown. Use `view:"details"` with preview to inspect local captures. Remote selectors may remain unresolved.
- Remove `preview` only with approval for the data and cost. Set `maxRequests` within that allowance. It applies across a search walk but **per page** for `sections`. Saved display pages are free. New judgments, retries, restarts and budget increases require authorization. Stop at the approved limit and report unread scope.

## Verify the lead

Open deciding spans through the source reads the reply offers. Check `related` for file reads or follow `next.read` and `next.readUnsettled` when present. Otherwise read the original at the pinned revision. Trace the caller too. A branch that returns an error may still trigger a retry upstream. A literal `429` search can also miss named constants.

If the first read fails, verify the strongest unopened lead that fits the constraints. With no supported lead, return to the original candidates and widen retrieval if needed. Keep the full ranking for review. Pass only supported leads to the next reader. Stop scouting when it no longer changes the next read.

Hand off the question, pinned source, observation, checked references and remaining gap. Reuse a reply with its original inventory only. Check identity, counts and proof exactly. Verify each claim attached to a shared lead. Compare verified hits at equal read depth, usage and preview and live times.
