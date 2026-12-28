import test from 'node:test';
import assert from 'node:assert/strict';
import * as delivery from '../src/runtime/diff-delivery.ts';
import { spawnSync } from 'node:child_process';
import { tempDir } from './test-tmp.mjs';

test('diff continuation reuses comparison work and still verifies both graph contents', () => {
  assert.equal(
    typeof delivery.runDiff,
    'function',
    'saved diff needs an execution replay entry point'
  );
  let reads = 0;
  const graph = n => ({
    section: '/fixture',
    files: Array.from({ length: n }, (_, i) => ({
      id: `f${i}.ts`,
      get metrics() {
        reads++;
        return { pagerank: i, betweenness: i };
      },
    })),
    imports: [],
    calls: [],
    symbols: [],
    fileEdges: [],
  });
  const before = graph(40),
    after = graph(120);
  const first = delivery.runDiff(before, after, {
    before: '/before.json',
    after: '/after.json',
    tokens: 512,
  });
  assert.ok(first.next);
  reads = 0;
  const second = delivery.runDiff(before, after, first.next.arguments);
  assert.ok(second.pagination.from > 0);
  assert.ok(
    reads <= before.files.length + after.files.length,
    `comparison work repeated: ${reads} metric reads`
  );
  after.files.push({ id: 'mutation.ts' });
  assert.throws(
    () => delivery.runDiff(before, after, first.next.arguments),
    /stale/
  );
});

test('diff computation replays across fresh processes with whole evidence', () => {
  const home = tempDir('diff-replay');
  const script = `import {runDiff} from ${JSON.stringify(new URL('../src/runtime/diff-delivery.ts', import.meta.url).href)};
import {attachDiskQueryReplay} from ${JSON.stringify(new URL('../src/runtime/query-replay-store.ts', import.meta.url).href)};
let reads=0;const graph=n=>({section:'/fixture',files:Array.from({length:n},(_,i)=>({id:'f'+i+'.ts',get metrics(){reads++;return {pagerank:i,betweenness:i}}})),imports:[],calls:[],symbols:[],fileEdges:[]});
const before=graph(20),after=graph(80);attachDiskQueryReplay(after,undefined,{home:process.argv[1],log:()=>{}});
const request=JSON.parse(process.argv[2]);const result=runDiff(before,after,request);
if(request.cursor&&reads>100)throw Error('diff computed again: '+reads);console.log(JSON.stringify(result));`;
  let request = { before: '/before.json', after: '/after.json', tokens: 800 };
  const added = [];
  do {
    const child = spawnSync(
      process.execPath,
      ['--input-type=module', '-e', script, home, JSON.stringify(request)],
      { encoding: 'utf8' }
    );
    assert.equal(child.status, 0, child.stderr);
    const page = JSON.parse(child.stdout);
    added.push(...page.files.added);
    request = page.next?.arguments;
  } while (request);
  assert.equal(added.length, 60);
  assert.equal(new Set(added).size, 60);
});

test('first page replay detects an in-place edit inside an unchanged array',()=>{
  const g=()=>({files:[{id:'a'},{id:'b'},{id:'c'}],imports:[],calls:[],fileEdges:[]});
  const a=g(), b=g(), req={before:'a',after:'b'};
  const first=delivery.runDiff(a,b,req);
  assert.equal(delivery.runDiff(a,b,req),first);
  b.files[1].id='other';
  assert.equal(delivery.runDiff(a,b,req).summary.filesAdded,1);
});
