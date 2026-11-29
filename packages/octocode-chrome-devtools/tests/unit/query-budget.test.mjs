import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import {
  INLINE_JSON_BYTES,
  readerReply,
} from '../../dist/engine/capture-result.mjs';

const runtime = resolve(import.meta.dirname, '../../dist/runtime.js');
const engine = resolve(
  import.meta.dirname,
  '../../dist/engine/evidence-query.mjs'
);

test('shared reader shaping preserves arrays and exact numeric JSON values', () => {
  const data = [JSON.rawJSON('9007199254740993'), { text: 'value' }];
  const reply = readerReply(data, 'schema');
  assert(Array.isArray(reply.data));
  assert.equal(
    JSON.stringify(reply),
    '{"ok":true,"data":[9007199254740993,{"text":"value"}]}'
  );
});

test('typed query returns direct budgeted rows with continuations that reconstruct all requested evidence', () => {
  const work = mkdtempSync(
    join(tmpdir(), `query-budget-${'long-path-'.repeat(12)}`)
  );
  try {
    const expected = Array.from({ length: 80 }, (_, id) => ({
      id,
      text:
        id === 0
          ? 'm'.repeat(INLINE_JSON_BYTES / 2)
          : 'quoted " text \\ '.repeat(30),
    }));
    const file = join(work, 'source.json');
    writeFileSync(file, JSON.stringify(expected));
    const result = spawnSync(
      process.execPath,
      [
        '--input-type=module',
        '-e',
        `
      import assert from 'node:assert/strict';
      import {spawnSync} from 'node:child_process';
      import {call} from ${JSON.stringify(runtime)};
      let input = {file:${JSON.stringify(file)},limit:300};
      const rows = [], sizes = [], rawSizes = [];
      while (input) {
        const args = Object.entries(input).flatMap(([name,value]) => ['--'+name, typeof value==='object'?JSON.stringify(value):String(value)]);
        const raw = spawnSync(process.execPath,[${JSON.stringify(engine)},...args],{encoding:'utf8'});
        assert.equal(raw.status,0,raw.stderr);
        rawSizes.push(Buffer.byteLength(raw.stdout));
        const reply = await call('query',input);
        assert(Array.isArray(reply.data?.rows), 'query rows must arrive directly, not behind a stdout window');
        assert(reply.data.rows.every(row=>!row.oversized),'ordinary rows, including the 8KB row, must remain inline');
        sizes.push(Buffer.byteLength(JSON.stringify(reply)));
        rows.push(...reply.data.rows.map(row=>row.value));
        input = reply.data.next?.query;
      }
      console.log(JSON.stringify({rows,sizes,rawSizes}));
    `,
      ],
      { cwd: work, encoding: 'utf8', timeout: 15000 }
    );
    assert.equal(result.status, 0, result.stderr);
    const { rows, sizes, rawSizes } = JSON.parse(result.stdout);
    assert.deepEqual(rows, expected);
    assert(sizes.length > 1, 'the requested rows span whole-row pages');
    assert(
      [...sizes, ...rawSizes].every(bytes => bytes <= INLINE_JSON_BYTES),
      JSON.stringify({ sizes, rawSizes })
    );
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
});
