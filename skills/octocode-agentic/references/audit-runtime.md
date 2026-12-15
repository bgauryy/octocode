Load the matching cases when the [harness audit](audit.md) reaches a specific runtime, or to score a complete audit. Use synthetic events, disposable resources and redacted observations.

# Runtime checks

Treat product names as examples. Verify the deployed contract and record unsupported features. Do not require a particular provider, transport, cache, terminal, agent count, hook name or token threshold.

## Requests and model state

- Compare the serialized request at boot, normal use, tool discovery, mode change, interruption, fallback and compaction where available. Use sanitized field paths, lengths or controlled hashes. Locate the first relevant change and its owner. Never publish raw secrets, signed reasoning payloads or hidden prompts.
- Check stable ordering where semantically safe, dynamic fields, tool versions, breakpoint eligibility, retention and warm-up cost. Preserve order where it affects meaning. Measure cached, uncached and output tokens and time to first useful response separately. A stable prefix alone cannot establish reuse.
- Preserve required opaque provider state without inspecting private reasoning. Verify role order, call IDs, one terminal result per outstanding call when required, cancellation and partial streams. Reject unsupported conversions or resume from a verified checkpoint with explicit losses.
- Check root and nested rules, new user directions and revoked actions after mode switches. Enforce scope at the executor even when the visible tool catalog stays unchanged.

## Tools and execution

- Compare deterministic lookups, fused edit and diagnostic results, bounded batch APIs and direct calls on identical tasks. Include startup, tool discovery, schema hydration, validation, extra round trips and recovery cost. Never remove a necessary check to reduce turns.
- For MCP or another connector inspect discovery versus startup, capability negotiation, stale manifests, namespace collisions, auth renewal, audience and cancellation during a pending request. Check resume with the original identity and intent. Skip protocol variants outside the negotiated contract.
- In a browser fixture change route, frame or origin between discovery and invocation. A page declaring an operation read-only cannot authorize a mutation. A cancelled or timed-out action needs reconciliation before retry.
- For coding agents compare text lookup with symbol resolution on aliases. Verify a repository cannot launch hooks, servers or bundled scripts before trust is established. Check interactive prompts, background jobs, process cleanup, truncated logs and oversized binary or media input.
- Simulate an external edit between read and write. Check that stale writes stop, file metadata and user changes survive, and post-write diagnostics refer to the saved revision. For data agents apply the equivalent version and integrity checks to a record or object.
- Test tool selection before and after loading a skill or deferred schema. Preserve validation constraints, defaults and negative cases when trimming a schema. Check access again for each member of a batch.

## Recovery and release

- Model a crash after a remote commit but before local acknowledgement. Look up the durable intent, reconcile the remote receipt and resume only unfinished work. Also simulate an empty lookup followed by a late commit. Hold retries until the first attempt is definitively ineffective or the service guarantees deduplication for the same intent.
- Recover from a checkpoint after a user correction. Confirm the original goal, new constraints, unresolved errors and accessible evidence survive. Test stale references and expired or deleted memory. Verify private scope with separate synthetic identities.
- Compare a single worker to bounded parallel work. Check fresh versus inherited context, late writes, cancelled children, conflicting edits, empty findings, verifier independence and the integrated artifact.
- Challenge a success claim with an empty test set, softened acceptance rule or passing result predating the last write. Check independent outcome evidence, final revision, operational alerts, safe recovery and residual risk.

## Score a full audit

Run `node <skill-folder>/scripts/audit-score.mjs layers.json` with the [scorer](../scripts/audit-score.mjs). Supply a JSON array with one row per layer 1 through 13. Use these row shapes. Replace examples with actual anchors or a concrete reason.

```json
[
  {"layer":1,"verdict":"pass","evidence":"fixture run 7, independently graded outputs"},
  {"layer":2,"verdict":"unknown","reason":"No cache counters or matched trials"},
  {"layer":7,"verdict":"na","reason":"No browser or UI in this deployment"},
  {"layer":10,"verdict":"fail","evidence":"run 8, duplicate receipt for intent 4"}
]
```

The fragment is incomplete by design. Exit 2 means invalid input. Exit 1 means a failure, unknown or no applicable layer. Exit 0 means all applicable layers were marked pass. Coverage counts assessed layers over applicable layers. Pass rate counts passes over assessed layers. Zero denominators return null. Review the evidence separately. The scorer checks the matrix, never the truth of its entries.
