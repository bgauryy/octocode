Load before editing source for a requested design change, boundary refactor, or verified fix. For dead-code, duplicate, suppression, or dependency cleanup read [cleanup and debt](cleanup-and-debt.md).

# Change discipline and reversible refactors

## Authorization and scope gates

- Keep public-contract rewires, cross-package moves, schema/storage migrations, deletes, and renames within explicit user authorization; a review request authorizes findings, not unrequested edits. Ask only for the missing decision with options, trade-offs, and a recommendation.
- Stop opportunistic cleanup at code the change caused or touched; regenerate derived files at their canonical owner, make reachable unimplemented paths fail explicitly, and never overwrite or discard concurrent work.

## Safe refactor moves (`finding -> move + proof`)

| Finding | Move | Required proof |
|---|---|---|
| Mixed responsibility | Extract cohesive capability behind existing call shape | Characterization tests before and after |
| Wrong-way dependency | Core-owned port trait + outer adapter implementation | In-memory port test + negative import check |
| Leaky transport/ORM/UI type | Translate to domain value/DTO at boundary | Serialization, validation, and compatibility tests |
| Repeated business policy | Unify at one owner only when invariants and change pressure match | Shared edge-case tests; keep divergent rules separate |
| Harmful runtime cycle | Invert or extract shared types downward (`to_rank <= from_rank`) | Startup, cycle, and integration checks |
| Measured hot-path waste | Fix I/O batching, algorithm, or cache/lifetime owner | Same workload benchmark before vs after |

## Reversible vertical slices and verification

1. **Slice vertically:** Freeze behavior with characterization checks → introduce the seam → move one scenario → redirect callers → verify → repeat; delete the old path only after semantic (`lspSearch`) and external-consumer checks pass.
2. **Verify honestly:** Ensure a new regression check fails for the intended reason before passing, never stub the boundary under test, treat non-zero exit codes as failures regardless of stdout text, and release all handles/timers/subprocesses.
3. **Close out:** Record outcomes and any unrun checks in the [result form](../SKILL.md#result) or [decision record](../output.md#decision-record). If a seam exposes an unproven invariant, return to [analysis and checks](analysis-and-checks.md).
