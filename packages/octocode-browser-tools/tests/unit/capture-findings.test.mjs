import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, writeFileSync } from 'node:fs';
import { resolve, join } from 'node:path';
import { fixture, shape, call, typedCli } from './capture-fixture.mjs';
import {
  REPLY_SUMMARY_LINES,
  REPLY_WARNINGS,
} from '../../dist/engine/capture-result.mjs';

test('summary, warnings and finding continuations return each finding exactly once', () =>
  fixture(async (work, client) => {
    const errors = Array.from(
      { length: REPLY_WARNINGS + 2 },
      (_, i) => `[ERROR] earlier-${i}`
    );
    const findings = Array.from(
      { length: REPLY_SUMMARY_LINES + REPLY_WARNINGS + 4 },
      (_, i) => `[FINDING] observed-${i}`
    );
    const expected = [...errors, ...findings];
    const result = await shape(work, expected.join('\n'), '', 'check');
    const inline = [...(result.summary ?? []), ...(result.warnings ?? [])];
    const restored = [...inline];
    let next = result.next.findings;
    assert(next, 'findings beyond the inline budget must have a continuation');
    const input = join(work, 'continue.json');
    writeFileSync(input, JSON.stringify(next.query));
    const cli = typedCli(work, [next.tool, '--input', input, '--json']);
    assert.equal(cli.status, 0, cli.stderr);
    const cliPage = JSON.parse(cli.stdout).structuredContent.data;
    let first = true;
    while (next) {
      const response = await call(client, next);
      if (first) {
        assert.deepEqual(response.data.rows, cliPage.rows);
        first = false;
      }
      restored.push(...response.data.rows.map(row => row.value));
      next = response.data.next;
    }
    assert.equal(restored.length, expected.length);
    assert.deepEqual([...restored].sort(), [...expected].sort());
    const manifest = JSON.parse(
      readFileSync(resolve(work, result.evidence), 'utf8')
    );
    assert.deepEqual(
      manifest.findings,
      expected,
      'the complete source evidence remains unchanged'
    );
  }));
