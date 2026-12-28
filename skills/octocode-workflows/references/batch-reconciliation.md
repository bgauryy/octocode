# Batch reconciliation

Use for imports, backfills, paginated scans or other work where a partial run can skip or repeat items. Use a [stateful procedure](verification.md#diagnose-and-replan-from-evidence) for one operation.

## Define the work

1. Pin the source scope, filters, version or cutoff, stable item keys and expected outcome per key. Identify the owner of each write and the destination where its effect can be checked.
2. Establish what the source guarantees about ordering, pagination and changes during the scan. Prefer a snapshot or stable range. If neither exists, track changes and reconcile against a fresh inventory. State any remaining limits on completeness.
3. Reuse the job's durable item records. Link the run and reconciliation evidence from the [coverage ledger](verification.md#keep-one-compact-coverage-ledger). Keep cursors and sensitive payloads in the authorized job store.

## Process and resume

- Record confirmed outcomes by key and input version. Advance the checkpoint only through a contiguous confirmed range, or persist every outstanding exception before advancing. A cursor alone proves no effect.
- On restart, check scope and version again. Reuse valid results, recheck changed items and account for newly discovered or removed keys. If a cursor expired, resume from a safe boundary and match by identity.
- Reconcile unknown writes by operation identity before retrying. Require proof of no effect and no possible late commit, or guaranteed deduplication of the same intent. A changed payload is a new decision.
- Compare expected and observed identities, multiplicities and required values. Report missing, duplicate, unexpected, failed and unresolved items separately. Preserve unrelated destination records. Claim completion only when each in-scope outcome is accounted for and meets its acceptance condition.

## Example

The source has A, B and C. Destination receipts show A, A and C. The counts match, yet B is missing and A may have been applied twice. Check durable effects for both keys. Keep C if its version still matches. Resume only the work proven safe to repeat.
