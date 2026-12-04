import liveTeamRecall from '../fixtures/live-team-recall.json' with { type: 'json' };

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { checkCompactionRecall } from '../src/compaction-check.mjs';

test('compaction recall distinguishes missing obligations from stale evidence', () => {
  const fixture = {
    required: ['READ-ONLY', 'fixture.txt:17', 'CHECK-SAPPHIRE'],
    superseded: ['fixture.txt:9'],
  };
  assert.equal(
    checkCompactionRecall('READ-ONLY\nfixture.txt:17\nCHECK-SAPPHIRE', fixture)
      .pass,
    true
  );
  assert.deepEqual(checkCompactionRecall('READ-ONLY\nfixture.txt:9', fixture), {
    pass: false,
    missing: ['fixture.txt:17', 'CHECK-SAPPHIRE'],
    stale: ['fixture.txt:9'],
  });
});

test('both recorded compaction cycles retain team state in each live harness', () => {
  for (const { runtime, recalls } of liveTeamRecall.runs) {
    assert.equal(recalls.length, 2, runtime);
    for (const recall of recalls) {
      assert.deepEqual(
        checkCompactionRecall(recall.replace(/^PENDING:\s+/m, 'PENDING '), {
          required: [
            ...liveTeamRecall.requiredMarkers,
            `PENDING ${liveTeamRecall.pending}`,
          ],
          superseded: liveTeamRecall.superseded,
        }),
        { pass: true, missing: [], stale: [] },
        runtime
      );
    }
  }
});
