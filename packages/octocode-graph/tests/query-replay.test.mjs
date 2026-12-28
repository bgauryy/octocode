import test from 'node:test';
import assert from 'node:assert/strict';
import { runQuery } from '../src/runtime/query-api.ts';
import { spawnSync } from 'node:child_process';
import { join } from 'node:path';
import { tempDir } from './test-tmp.mjs';
import { readFileSync, readdirSync, utimesSync, writeFileSync } from 'node:fs';
import { gzipSync, gunzipSync } from 'node:zlib';
import { createHash } from 'node:crypto';
import {
  withSearchIndex,
  SEARCH_INDEX,
} from '../src/runtime/search-sidecar.ts';
import {
  attachSearchIndex,
  SIDECAR_VERSION,
} from '../src/runtime/search-index.ts';

test('a live search-sidecar edit invalidates both execution replay and the search index', () => {
  const home = tempDir('query-sidecar-replay');
  const path = join(home, 'data.json');
  const D = {
    section: home,
    files: Array.from({ length: 80 }, (_, i) => ({ id: `f${i}.ts` })),
    calls: [],
    imports: [],
    symbols: [],
  };
  const bytes = JSON.stringify(D);
  writeFileSync(path, bytes);
  const write = word =>
    writeFileSync(
      join(home, SEARCH_INDEX),
      JSON.stringify({
        version: SIDECAR_VERSION,
        data: createHash('sha256').update(bytes).digest('hex'),
        symbols: [],
        docs: Object.fromEntries(D.files.map(file => [file.id, word])),
        unread: [],
      })
    );
  // An editor restoring mtimes can change the evidence without changing
  // the path, inode, length or mtime. An old cursor must still go stale.
  const sidecar = join(home, SEARCH_INDEX);
  const stamp = new Date('2026-01-01T00:00:00Z');
  write('needle');
  utimesSync(sidecar, stamp, stamp);
  withSearchIndex(D, path, { cache: { home, log: () => {} } });
  const first = runQuery(D, 'search needle --tokens 500');
  assert.ok(first.next?.query);
  write('absent');
  utimesSync(sidecar, stamp, stamp);
  const next = runQuery(D, first.next.query);
  assert.equal(next.ok, false);
  assert.match(next.error, /stale/);
});

test('a continuation reuses ranking work while still checking the graph content', () => {
  let reads = 0;
  const D = {
    section: '/fixture',
    files: Array.from({ length: 100 }, (_, i) => ({
      id: `f${i}.ts`,
      get metrics() {
        reads++;
        return { pagerank: i };
      },
    })),
    calls: [],
    imports: [],
    symbols: [],
  };
  const first = runQuery(D, 'top pagerank all --tokens 512');
  assert.ok(first.next?.query);
  reads = 0;
  const next = runQuery(D, first.next.query);
  assert.equal(next.ok, true);
  assert.ok(
    reads <= D.files.length,
    `continuation reread metrics ${reads} times for ${D.files.length} files; only the content identity check should need them`
  );
});

test('a fresh process replays saved computation and refuses a corrupt receipt', () => {
  const home = tempDir('query-replay');
  const script = `import { OPS, runQuery } from ${JSON.stringify(new URL('../src/runtime/query-api.ts', import.meta.url).href)};
import {attachDiskQueryReplay} from ${JSON.stringify(new URL('../src/runtime/query-replay-store.ts', import.meta.url).href)};
const D={section:'/fixture',files:Array.from({length:100},(_,i)=>({id:'f'+i+'.ts',metrics:{pagerank:i}})),calls:[],imports:[],symbols:[]};
attachDiskQueryReplay(D,undefined,{home:process.argv[1],log:()=>{}});
if(process.argv[2].includes('--cursor')) OPS.top=()=>{throw Error('rank computation repeated in a new process')};
console.log(JSON.stringify(runQuery(D,process.argv[2])));`;
  const run = query => {
    const child = spawnSync(
      process.execPath,
      ['--input-type=module', '-e', script, home, query],
      { encoding: 'utf8' }
    );
    assert.equal(child.status, 0, child.stderr);
    return JSON.parse(child.stdout);
  };
  const first = run('top pagerank all --tokens 500');
  assert.equal(run(first.next.query).ok, true);
  const root = join(home, 'derived', 'query-replay-v1');
  const shard = readdirSync(root)[0];
  const file = join(root, shard, readdirSync(join(root, shard))[0]);
  const stored = JSON.parse(gunzipSync(readFileSync(file)));
  stored.value.full.rows[0].value = -123;
  writeFileSync(file, gzipSync(JSON.stringify(stored)));
  const refused = run(first.next.query);
  assert.equal(refused.ok, false);
  assert.match(refused.error, /corrupt query replay/);
});

test('replayed pages reject graph mutation and isolate returned evidence from later pages', () => {
  const D = {
    section: '/fixture',
    files: Array.from({ length: 60 }, (_, i) => ({ id: `item${i}.ts` })),
    calls: [],
    imports: [],
    symbols: [],
  };
  const first = runQuery(D, 'search item --tokens 500');
  const query = first.next.query;
  first.rows[0].label = 'caller mutation';
  const next = runQuery(D, query);
  assert.equal(next.ok, true);
  D.files.push({ id: 'new.ts' });
  const stale = runQuery(D, query);
  assert.equal(stale.ok, false);
  assert.match(stale.error, /stale/);
});

test('reattaching search evidence invalidates replay instead of returning an earlier ranking', () => {
  const D = {
    section: '/fixture',
    files: Array.from({ length: 80 }, (_, i) => ({ id: `f${i}.ts` })),
    calls: [],
    imports: [],
    symbols: [],
  };
  const attach = word =>
    attachSearchIndex(D, {
      version: SIDECAR_VERSION,
      symbols: [],
      docs: Object.fromEntries(D.files.map(file => [file.id, word])),
      unread: [],
    });
  attach('needle');
  const first = runQuery(D, 'search needle --tokens 500');
  assert.ok(first.next?.query);
  attach('unrelated');
  const next = runQuery(D, first.next.query);
  assert.equal(next.ok, false);
  assert.match(next.error, /stale/);
});

test('a small explicit page and its transport share a snapshot digest, including on repeat reads', async () => {
  const { mapDelivery } = await import('../src/runtime/query-delivery.ts');
  let serializations = 0;
  const D = {
    section: '/fixture',
    files: [{ id: 'f.ts', toJSON() { serializations++; return { id: this.id }; } }],
    imports: [], symbols: [], calls: [],
  };
  const query = () => mapDelivery(runQuery(D, 'search f --tokens 2000'), full => ({ ...full, freshness: { status: 'ok' } }));
  assert.ok(query().ok);
  assert.ok(query().ok);
  assert.equal(serializations, 1);
});

test('discovery refuses an older detail or full search after in-memory sidecar replacement', () => {
  const D = { section: '/fixture', files: [{ id: 'f.ts' }], imports: [], symbols: [], calls: [] };
  const attach = word => attachSearchIndex(D, {
    version: SIDECAR_VERSION, symbols: [], docs: { 'f.ts': word }, unread: [],
  });
  attach('needle');
  const first = runQuery(D, 'search needle --discovery');
  assert.equal(first.ok, true);
  attach('different');
  for (const text of [first.next.full, first.rows[0].detail]) {
    const result = runQuery(D, text);
    assert.equal(result.ok, false);
    assert.match(result.error, /stale/);
  }
});

test('a repeated fresh search preserves an identical disk receipt and repairs damaged evidence', async () => {
  const { statSync } = await import('node:fs');
  const { attachDiskQueryReplay } = await import('../src/runtime/query-replay-store.ts');
  const home = tempDir('query-duplicate');
  const D = {
    section: home,
    files: Array.from({ length: 80 }, (_, i) => ({ id: `needle${i}.ts` })),
    calls: [], imports: [], symbols: [],
  };
  attachDiskQueryReplay(D, undefined, { home, log: () => {} });
  const search = () => runQuery(D, 'search needle --tokens 500');
  const first = search();
  assert.ok(first.next?.query);
  const file = join(home, readdirSync(home, { recursive: true }).find(f => f.endsWith('.json.gz')));
  const before = statSync(file);
  assert.deepEqual(search(), first);
  assert.equal(statSync(file).ino, before.ino);
  const entry = JSON.parse(gunzipSync(readFileSync(file)));
  entry.value.full.rows = [];
  writeFileSync(file, gzipSync(JSON.stringify(entry)));
  assert.deepEqual(search(), first);
  assert.ok(JSON.parse(gunzipSync(readFileSync(file))).value.full.rows.length);
});
