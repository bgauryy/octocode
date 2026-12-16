import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

test('the ledger accepts bounded support and flags empirical proof even when every quote is verified', () => {
  const dir = mkdtempSync(join(tmpdir(), 'claim-status-'));
  try {
    const ledger = join(dir, 'ledger.jsonl');
    const earlier = join(dir, 'earlier.jsonl');
    const rows = ['supported', 'contradicted', 'unresolved', 'proven'].map((claimStatus, id) => ({
      id, claimStatus, claim: `Claim ${id}`, url: `https://example.test/${id}`,
      quote: `A previously checked source passage for claim ${id}.`,
    }));
    writeFileSync(ledger, rows.map((row) => JSON.stringify(row)).join('\n'));
    writeFileSync(earlier, rows.map((row) => JSON.stringify({ ...row, verification: { status: 'verified' } })).join('\n'));
    const script = fileURLToPath(new URL('../verify-claims.mjs', import.meta.url));
    const result = spawnSync(process.execPath, [script, '--ledger', ledger, '--reuse', earlier], { encoding: 'utf8' });
    assert.equal(result.status, 0, result.stderr);
    const summary = JSON.parse(result.stdout);
    assert.equal(summary.verified, rows.length, 'quote verification is independent of the claim verdict');
    assert.equal(summary.reused, rows.length, 'the check needs no source fetch');
    assert.deepEqual(summary.claimStatus.invalid, ['proven']);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
