import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { run } from '../../dist/engine/cdp-checks/browser-execute.mjs';
import { call, fixture } from './plan-fixture.mjs';

test('listeners installed after an explicit disable receive the next enable replay', async () =>
  fixture(async ({ cdp, emit, read, dir, sent }) => {
    let generation = 0;
    cdp.send = async (method, params, sessionId) => {
      sent.push({ method, params, sessionId });
      if (method === 'Runtime.enable')
        emit('Runtime.consoleAPICalled', { generation: ++generation });
      return {};
    };
    await run(cdp, {
      steps: [
        { op: 'listen', id: 'before', event: 'Runtime.consoleAPICalled' },
        call('Runtime.disable'),
        { op: 'listen', id: 'after', event: 'Runtime.consoleAPICalled' },
      ],
    });
    const result = read('browser-result.json');
    assert.equal(result.ok, true);
    assert.deepEqual(
      result.eventCoverage.map(row => row.observed),
      [2, 1]
    );
    assert.deepEqual(
      sent.map(row => row.method),
      ['Runtime.enable', 'Runtime.disable', 'Runtime.enable']
    );
    const events = id =>
      readFileSync(join(dir, `events-${id}.jsonl`), 'utf8')
        .trim()
        .split('\n')
        .map(JSON.parse)
        .map(row => row.params.generation);
    assert.deepEqual(events('before'), [1, 2]);
    assert.deepEqual(events('after'), [2]);
  }));
