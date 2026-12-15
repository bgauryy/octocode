# Staged migration

Use when old and new readers, writers or stored formats can coexist. A [release](catalog.md#execution-patterns) establishes which artifact shipped. This workflow checks whether consumers and state can safely move between versions.

## Establish compatibility

1. Identify affected producers, consumers, stored data, pending jobs and caches. Pin the old and new contracts, observable invariant, current source of truth and owner of each transition.
2. List the combinations that can occur during rollout and recovery. Test old and new readers against the writes they can encounter, including delayed messages. Block unsupported combinations or change the order before switching traffic.
3. Define phase acceptance, stop conditions and the last reversible step. Verify recovery with representative state. Separate permission to prepare or deploy from permission to remove data or compatibility support.

## Move and verify

- Introduce compatible support first. Check the [loaded identity](verification.md#automatically-check-artifact-identity) and exercise real consumer paths. If records must move, use [batch reconciliation](batch-reconciliation.md) and account for writes during the copy.
- Switch an authorized subset. Compare results and durable state with the agreed baseline. Advance only after the phase checks pass. If no subset is possible, establish a coordinated transition with a tested recovery path.
- On divergence, pause expansion and identify which writes committed. Restore the previous path only if it can consume the current state safely. Otherwise preserve the data and plan an authorized forward repair. Reconcile unknown effects before replay.
- Retire old support only when authorized and after checking remaining readers, writers, queued work and recovery needs. Report the last verified phase and any work deliberately left in place.

## Example

A producer starts writing a new field. Current consumers pass, but a delayed job still requires the old field. Keep compatible writes until old jobs drain or migrate and a consumer replay confirms compatibility. A passing deployment alone cannot close this migration.
