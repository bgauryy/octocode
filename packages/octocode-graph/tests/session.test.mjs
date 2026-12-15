import assert from 'node:assert/strict';
import test from 'node:test';
import { spawnSync } from 'node:child_process';
import { join } from 'node:path';
import { writeFileSync } from 'node:fs';
import { tempDir } from './test-tmp.mjs';

const cli = (args, options = {}) =>
  spawnSync(process.execPath, ['bin/octocode-graph.mjs', 'session', ...args], {
    encoding: 'utf8',
    timeout: 15000,
    ...options,
  });

test('graph session lists its input format and rejects extra arguments', () => {
  const help = cli(['--help']);
  assert.equal(help.status, 0, help.stderr);
  assert.match(help.stdout, /graphQuery/);
  assert.match(help.stdout, /JSON.*line/);
  assert.equal(cli(['--unknown']).status, 2);
});

test('session reuses one worker and preserves continuations, order and multiline text after bad input', () => {
  const worker = join(tempDir('graph-session-'), 'worker.mjs');
  writeFileSync(
    worker,
    `
    import {createInterface} from 'node:readline';
    if(process.argv.slice(2).join(' ') !== 'serve --stdio')process.exit(3);
    let count=0;
    for await (const line of createInterface({input:process.stdin})) {
      const {id,tool,input}=JSON.parse(line);
      const data={count:++count,tool,input};
      const stdout=JSON.stringify({results:[{data}],next:{tool:'graphQuery',input:{cursor:'cursor2.demo'}}});
      console.log(JSON.stringify({id,exit:0,stdout}));
    }
  `
  );
  const first = {
    tool: 'graphBuild',
    input: { queries: [{ path: 'a\nb/λ' }] },
  };
  const next = { tool: 'graphQuery', input: { cursor: 'cursor2.demo' } };
  const input = [
    JSON.stringify(first),
    ' ',
    '{',
    '{"tool":"localFetch","input":{}}',
    '{"tool":"graphQuery","input":[]}',
    JSON.stringify(next),
  ].join('\r\n');
  const result = cli([], {
    input,
    env: {
      ...process.env,
      OCTOCODE_GRAPH_STDIO: '1',
      OCTOCODE_CLI: `"${process.execPath}" "${worker}"`,
    },
  });
  assert.equal(result.status, 0, result.stderr);
  const rows = result.stdout
    .trim()
    .split('\n')
    .map(s => JSON.parse(s));
  assert.equal(rows.length, 5);
  assert.deepEqual(rows[0].results[0].data, { count: 1, ...first });
  assert.deepEqual(rows[0].next, next);
  assert(rows.slice(1, 4).every(r => typeof r.error === 'string'));
  assert.deepEqual(rows[4].results[0].data, { count: 2, ...next });
});

test('session frames count bytes and recover across split UTF-8, invalid and oversized lines', async () => {
  const { sessionLines } = await import('../src/runtime/session.ts');
  async function* chunks() {
    yield Buffer.from([0xce]);
    yield Buffer.from([0xbb, 10, 255, 10, 1, 2, 3]);
    yield Buffer.from('4\nok\nend');
  }
  const rows = await Array.fromAsync(sessionLines(chunks(), 3));
  assert.equal(rows[0].text, 'λ');
  assert.match(rows[1].error, /UTF-8/);
  assert.match(rows[2].error, /limit/);
  assert.deepEqual(rows.slice(3), [{ text: 'ok' }, { text: 'end' }]);
});
