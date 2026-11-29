import test from 'node:test';
import assert from 'node:assert/strict';
import { build } from 'esbuild';
import {
  cpSync,
  existsSync,
  mkdtempSync,
  openSync,
  closeSync,
  readFileSync,
  readdirSync,
  rmSync,
  statSync,
  utimesSync,
  writeFileSync,
  writeSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { execFile, spawnSync } from 'node:child_process';
import { promisify } from 'node:util';

const work = mkdtempSync(join(tmpdir(), 'chrome-json-window-'));
const root = resolve(import.meta.dirname, '../..');
const engine = join(work, 'engine');
cpSync(join(root, 'dist/engine'), engine, { recursive: true });
await build({
  entryPoints: ['artifact-query', 'json-array-stream', 'json-pointer-index']
    .map(name => join(root, 'src/engine', `${name}.mts`))
    .filter(existsSync),
  outdir: engine,
  outExtension: { '.js': '.mjs' },
  bundle: false,
  platform: 'node',
  format: 'esm',
  target: 'node24',
});
test.after(() => rmSync(work, { recursive: true, force: true }));
const preloader = join(work, 'reads.mjs');
writeFileSync(
  preloader,
  `
import fs from 'node:fs';
import { syncBuiltinESMExports } from 'node:module';
const original = { ...fs }, fds = new Map();
const counts = { sourceBytes: 0, wholeSourceReads: 0 };
fs.openSync = (...args) => { const fd = original.openSync(...args); fds.set(fd, args[0]); return fd; };
fs.closeSync = fd => { fds.delete(fd); return original.closeSync(fd); };
fs.readSync = (fd, ...args) => { const n = original.readSync(fd, ...args); if(fds.get(fd) === process.env.SOURCE) counts.sourceBytes += n; return n; };
fs.readFileSync = (file, ...args) => { if(file === process.env.SOURCE) counts.wholeSourceReads++; return original.readFileSync(file, ...args); };
fs.createReadStream = (file, ...args) => { const stream = original.createReadStream(file, ...args); if(file === process.env.SOURCE) stream.on('data', value => counts.sourceBytes += value.length); return stream; };
syncBuiltinESMExports();
process.on('exit', () => original.writeFileSync(process.env.METRICS, JSON.stringify(counts)));
`
);
function page(
  file,
  args = [],
  { heap, pointer = '/selected', failure = false } = {}
) {
  const metrics = join(work, 'metrics.json');
  const result = spawnSync(
    process.execPath,
    [
      ...(heap ? [`--max-old-space-size=${heap}`] : []),
      '--import',
      preloader,
      join(engine, 'artifact-query.mjs'),
      '--file',
      file,
      '--format',
      'json',
      '--pointer',
      pointer,
      ...args,
    ],
    {
      cwd: work,
      env: { ...process.env, SOURCE: file, METRICS: metrics },
      encoding: 'utf8',
      timeout: 60000,
    }
  );
  if (failure) {
    assert.notEqual(result.status, 0);
    return { error: result.stderr };
  }
  assert.equal(result.status, 0, result.stderr.slice(-2500));
  return {
    value: JSON.parse(result.stdout),
    reads: JSON.parse(readFileSync(metrics, 'utf8')),
  };
}

test('pointer windows preserve JSON serialization, duplicate keys, key order, exact numbers and Unicode boundaries', () => {
  const file = join(work, 'semantics.json');
  const source =
    '{"selected":{"ignored":1},"selected":{"10":"ten","2":"two","a":0,"a":1,"text":"a\\/b\\u0061\\n\\ud800😀","bom":"﻿inside","number":9007199254740993,"array":[true,null,{},[]]}}';
  writeFileSync(file, source);
  const parsed = JSON.parse(source, (_key, value, context) =>
    typeof value === 'number' ? JSON.rawJSON(context.source) : value
  );
  const expected = JSON.stringify(parsed.selected, null, 2);
  let offset = 0,
    actual = '';
  do {
    const { value } = page(file, ['--offset', String(offset), '--length', '7']);
    actual += value.content;
    offset += value.length;
    assert.equal(value.totalUnits, expected.length);
    if (!value.next) break;
    assert.equal(
      value.next.continue.args[
        value.next.continue.args.indexOf('--offset') + 1
      ],
      String(offset)
    );
  } while (offset < expected.length);
  assert.equal(actual, expected);
});

test('pointer selection follows replaced ancestors and rejects malformed JSON outside the selected value', () => {
  const file = join(work, 'pointer-validation.json');
  writeFileSync(file, '{"ancestor":{"selected":1},"ancestor":{}}');
  assert.match(
    page(file, [], { pointer: '/ancestor/selected', failure: true }).error,
    /JSON pointer not found/
  );
  writeFileSync(
    file,
    '{"ancestor":{"selected":1},"ancestor":{"selected":false}}'
  );
  assert.equal(
    page(file, [], { pointer: '/ancestor/selected' }).value.content,
    'false'
  );
  for (const invalid of [
    '01',
    '1.',
    '1e',
    '1e+',
    'tru',
    'truex',
    '[1,]',
    '{"key":1,}',
    '"\\q"',
  ]) {
    writeFileSync(file, `{"selected":[],"outside":${invalid}}`);
    assert.match(page(file, [], { failure: true }).error, /Invalid JSON/);
  }
  for (const value of [
    '-0',
    '1.0000000000000001',
    '1e10000',
    '-1E-1000',
    'null',
  ]) {
    writeFileSync(file, `{"selected":${value}}`);
    assert.equal(page(file).value.content, value);
  }
});

test('cached windows refuse mutated source or index bytes and recover interrupted metadata', () => {
  const file = join(work, 'integrity.json');
  const source = JSON.stringify({ selected: 'a'.repeat(100000) });
  writeFileSync(file, source);
  const first = page(file);
  const pinned = ['--sha256', first.value.sha256];
  const originalStat = statSync(file);
  writeFileSync(file, source.replace('aaaa', 'bbbb'));
  utimesSync(file, originalStat.atime, originalStat.mtime);
  assert.match(page(file, pinned, { failure: true }).error, /Capture changed/);
  writeFileSync(file, source);
  const indexes = join(
    work,
    '.octocode/octocode-chrome-devtools/tmp/json-pointer-index'
  );
  const index = readdirSync(indexes)
    .map(name => join(indexes, name))
    .find(dir => {
      try {
        return (
          JSON.parse(readFileSync(join(dir, 'index.json'), 'utf8')).file ===
          file
        );
      } catch {
        return false;
      }
    });
  assert.ok(index);
  const valueFile = join(index, 'value.utf16');
  const original = readFileSync(valueFile);
  const changed = Buffer.from(original);
  changed[2] ^= 1;
  writeFileSync(valueFile, changed);
  assert.match(
    page(file, pinned, { failure: true }).error,
    /pointer index changed/
  );
  writeFileSync(valueFile, original);
  const blocksFile = join(index, 'blocks.bin');
  const blocks = readFileSync(blocksFile);
  blocks[0] ^= 1;
  writeFileSync(blocksFile, blocks);
  assert.match(
    page(file, pinned, { failure: true }).error,
    /offset index changed/
  );
  // An interrupted/invalid manifest is not trusted as a completed index.
  writeFileSync(join(index, 'index.json'), '{"incomplete":');
  assert.equal(page(file, pinned).value.content, first.value.content);
});

test('competing first-page builders publish one complete reusable index', async () => {
  const file = join(work, 'concurrent.json');
  writeFileSync(file, JSON.stringify({ selected: 'shared'.repeat(100000) }));
  const args = [
    join(engine, 'artifact-query.mjs'),
    '--file',
    file,
    '--format',
    'json',
    '--pointer',
    '/selected',
    '--length',
    '19',
  ];
  const replies = await Promise.all(
    [0, 1].map(() =>
      promisify(execFile)(process.execPath, args, { cwd: work, timeout: 15000 })
    )
  );
  const values = replies.map(reply => JSON.parse(reply.stdout));
  assert.deepEqual(values[0], values[1]);
  assert.equal(page(file, ['--length', '19']).value.content, values[0].content);
});

test('later pointer windows verify source bytes once and reuse formatted evidence without reparsing the file', () => {
  const file = join(work, 'reuse.json');
  writeFileSync(
    file,
    JSON.stringify({
      selected: { body: 'x'.repeat(500000) },
      ignored: 'y'.repeat(500000),
    })
  );
  const first = page(file, ['--length', '31']);
  const second = page(file, [
    '--offset',
    '31',
    '--length',
    '31',
    '--sha256',
    first.value.sha256,
  ]);
  assert.equal(second.reads.wholeSourceReads, 0);
  assert.equal(second.reads.sourceBytes, statSync(file).size);
  assert.equal(
    second.value.content,
    JSON.stringify(
      JSON.parse(readFileSync(file, 'utf8')).selected,
      null,
      2
    ).slice(31, 62)
  );
});

test('large selected strings, arrays and objects page under a heap smaller than the selected value', () => {
  const block = Buffer.alloc(1024 * 1024, 120);
  const blocks = 40;
  for (const shape of ['string', 'array', 'object']) {
    const file = join(work, `${shape}.json`);
    const fd = openSync(file, 'w');
    writeSync(fd, '{"selected":');
    writeSync(fd, shape === 'string' ? '"' : shape === 'array' ? '[' : '{');
    for (let n = 0; n < blocks; n++) {
      if (shape !== 'string')
        writeSync(
          fd,
          `${n ? ',' : ''}${shape === 'object' ? `"key${n}":` : ''}"`
        );
      writeSync(fd, block);
      if (shape !== 'string') writeSync(fd, '"');
    }
    writeSync(fd, shape === 'string' ? '"}' : shape === 'array' ? ']}' : '}}');
    closeSync(fd);
    const { value, reads } = page(file, ['--length', '17'], { heap: 32 });
    assert.equal(value.content.length, 17);
    assert.equal(reads.wholeSourceReads, 0);
    assert.ok(value.totalUnits >= blocks * block.length);
    assert.ok(value.next);
  }
});
