import assert from 'node:assert/strict';
import test from 'node:test';
import { existsSync, writeFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { tempDir } from './test-tmp.mjs';

// The schema callbacks are a barrier: none of the pinned requests finishes until all five start.
// Run the builtin replacements in a child so no test shares module/global state or launches a native process.
const preload = `
const cp=require('node:child_process');
const {syncBuiltinESMExports}=require('node:module');
const pending=[];const seen=[];
const source=process.env.TEST_SCHEMA_SOURCE;
const catalog={tools:process.env.TEST_BAD_SCHEMA==='disabled'?[]:[{name:'lspSearch',maxQueries:7}],grammarCapabilities:[{graphFacts:true,extensions:['ts','tsx']},{graphFacts:false,extensions:['md']}]};
function answer(command,args){
  if(command===source)return {executable:source};
  if(args.includes('__graphRun')){
    const views = [catalog,answer(command,['full']),...['unresolved','witnesses','symbols'].map(op=>answer(command,['operation='+op]))];
    return process.env.TEST_BAD_SCHEMA==='short'?views.slice(1):views;
  }
  if(args[0]==='schema')return catalog;
  if(args.includes('full'))return {tools:[{name:'graphQuery',maxQueries:5}]};
  const operation=args.find(x=>x.startsWith('operation=')).slice('operation='.length);
  const maxima={unresolved:19,witnesses:17,symbols:11};
  return {querySchema:{$defs:{Targets:{type:'array',maxItems:operation===process.env.TEST_BAD_SCHEMA?0:maxima[operation]}},properties:{target:{anyOf:[{type:'string'},{$ref:'#/$defs/Targets'}]}}}};
}
// Without --json the engine prints the text an agent reads, which no program parses.
const reply=(command,args)=>args.includes('--json')?JSON.stringify(answer(command,args)):'Legend: key?: optional';
cp.execFileSync=(command,args)=>{
  if(command!==source)throw Error('Pinned schema reads must start before any waits for another');
  return reply(command,args);
};
cp.execFile=(command,args,options,callback)=>{
  seen.push(args);
  if(args.includes('__graphRun')){
    if(process.env.TEST_BAD_SCHEMA==='legacy')queueMicrotask(()=>callback(Object.assign(Error('unsupported'),{code:2}),JSON.stringify({error:'Unknown tool: __graphRun. Known tools: graphBuild, graphQuery'}),''));
    else queueMicrotask(()=>callback(null,reply(command,args),''));
    return {};
  }
  const finish=()=>process.env.TEST_BAD_SCHEMA==='error' && args.includes('operation=symbols')
    ? callback(Error('native exit'),JSON.stringify({error:'selected schema refused'}),'')
    : callback(null,reply(command,args),'');
  if(command===source)queueMicrotask(finish);
  else {pending.push(finish);if(pending.length===5)for(const done of pending.toReversed())queueMicrotask(done);}
  return {};
};
process.on('exit',()=>process.stderr.write(JSON.stringify({requests:seen.length,pinned:pending.length})));
syncBuiltinESMExports();
`;

function run(bad = '', native = false) {
  const dir = tempDir('graph-contract-');
  const source = join(dir, 'native');
  const setup = join(dir, 'preload.cjs');
  writeFileSync(source, native ? Buffer.from([0x7f, 0x45, 0x4c, 0x46]) : 'fake executable image');
  writeFileSync(setup, preload);
  const entry = new URL('../src/runtime/lib.ts', import.meta.url).href;
  const script = `import {prepareGraphRun} from ${JSON.stringify(entry)};const first=await prepareGraphRun();const second=await prepareGraphRun();if(first!==second)throw Error('contract not reused');console.log(JSON.stringify({...first,extensions:[...first.extensions]}));`;
  return spawnSync(
    process.execPath,
    ['--require', setup, '--input-type=module', '-e', script],
    {
      encoding: 'utf8',
      env: {
        ...process.env,
        OCTOCODE_CLI: source,
        OCTOCODE_HOME: join(dir, 'home'),
        OCTOCODE_GRAPH_CONTRACT_CACHE: '0',
        TMPDIR: dir,
        TEST_SCHEMA_SOURCE: source,
        TEST_BAD_SCHEMA: bad,
      },
    }
  );
}

test('pinned schema discovery runs independent requests concurrently and keeps operation-specific limits', () => {
  const result = run();
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(JSON.parse(result.stdout), {
    graphBatch: 5,
    lspBatch: 7,
    maxTargets: 19,
    fileGroup: 11,
    extensions: ['ts', 'tsx'],
  });
  assert.deepEqual(JSON.parse(result.stderr), { requests: 6, pinned: 5 });
});

test('parallel schema discovery still rejects an invalid operation-specific target limit', () => {
  const result = run('symbols');
  assert.notEqual(result.status, 0);
  assert.match(
    result.stderr,
    /graphQuery symbols schema declares no positive target list maximum/
  );
});

test('parallel schema discovery keeps the native error message from failed command output', () => {
  const result = run('error');
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /selected schema refused/);
});

test('a native schema bundle needs one child, exactly matches old views and accepts disabled LSP', () => {
  const bundled = run('', true);
  const legacy = run('legacy', true);
  for (const result of [bundled, legacy]) assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(JSON.parse(bundled.stderr), { requests: 1, pinned: 0 });
  assert.deepEqual(JSON.parse(legacy.stderr), { requests: 6, pinned: 5 });
  assert.deepEqual(JSON.parse(bundled.stdout), JSON.parse(legacy.stdout));
  const disabled = run('disabled', true);
  assert.equal(disabled.status, 0, disabled.stderr);
  assert.equal(JSON.parse(disabled.stdout).lspBatch, null);
});

test('malformed bundles fail validation without falling back', () => {
  const short = run('short', true);
  assert.notEqual(short.status, 0);
  assert.match(short.stderr, /invalid graph schema bundle/);
  const invalid = run('witnesses', true);
  assert.notEqual(invalid.status, 0);
  assert.match(invalid.stderr, /graphQuery witnesses schema declares no positive target list maximum/);
});

const nativeBin = fileURLToPath(
  new URL(
    `../../octocode-native/npm/${process.platform}-${process.arch}/octocode-mcp${process.platform === 'win32' ? '.exe' : ''}`,
    import.meta.url
  )
);

test(
  'multiplexed serve --stdio worker answers concurrent tool calls and unrefs cleanly on idle',
  { skip: !existsSync(nativeBin) },
  () => {
    const fixture = tempDir('graph-stdio-worker-');
    writeFileSync(
      join(fixture, 'sample.ts'),
      'export const STDIO_PIPE_MARKER = 42;\n'
    );
    const entry = new URL('../src/runtime/lib.ts', import.meta.url).href;
    const script = `
      import { octocode, pool, withEngineRoot, withToolHook } from ${JSON.stringify(entry)};
      const root = process.env.TEST_STDIO_ROOT;
      const events = [];
      const answers = await withToolHook(ev => events.push(ev.state), () =>
        withEngineRoot(root, () =>
          pool(['STDIO_PIPE_MARKER', 'ABSENT_MARKER_999'], 2, term =>
            octocode([
              'localSearch',
              '--json',
              JSON.stringify({ queries: [{ rgCommand: 'rg ' + term + " '" + root + "'" }] }),
            ])
          )
        )
      );
      console.log(JSON.stringify({
        events: events.length,
        firstFiles: answers[0]?.results?.[0]?.data?.files?.length ?? 0,
        secondStatus: answers[1]?.results?.[0]?.status,
      }));
    `;
    const result = spawnSync(
      process.execPath,
      ['--input-type=module', '-e', script],
      {
        encoding: 'utf8',
        timeout: 15000,
        env: {
          ...process.env,
          OCTOCODE_CLI: nativeBin,
          OCTOCODE_GRAPH_STDIO: '1',
          TEST_STDIO_ROOT: fixture,
          OCTOCODE_HOME: tempDir('graph-stdio-home-'),
        },
      }
    );
    assert.equal(result.status, 0, result.stderr);
    assert.deepEqual(JSON.parse(result.stdout), {
      events: 4,
      firstFiles: 1,
      secondStatus: 'empty',
    });
  }
);
