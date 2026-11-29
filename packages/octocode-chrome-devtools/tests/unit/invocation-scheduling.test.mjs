import test from 'node:test';
import assert from 'node:assert/strict';
import { build } from 'esbuild';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const root = resolve(import.meta.dirname, '../..');
const exec = promisify(execFile);
const waitFor = `async function waitFor(file) {
  while (!existsSync(file)) await new Promise(resolve => setTimeout(resolve,5));
}`;

function stopOwnedEngines(file) {
  if (!existsSync(file)) return;
  for (const row of readFileSync(file, 'utf8')
    .trim()
    .split('\n')
    .map(line => JSON.parse(line)))
    try {
      process.kill(row.pid, 'SIGKILL');
    } catch (error) {
      if (error.code !== 'ESRCH') throw error;
    }
}

async function adapterFixture(body) {
  const work = mkdtempSync(join(tmpdir(), 'chrome-scheduling-'));
  let completed = false;
  try {
    await build({
      stdin: {
        contents: `export {spec,annotationRules} from ${JSON.stringify(join(root, 'src/adapter.ts'))}; export {stopEngine} from ${JSON.stringify(join(root, 'src/invocation.ts'))}; export {canRunOffline} from ${JSON.stringify(join(root, 'src/command-policy.ts'))};`,
        resolveDir: root,
        sourcefile: 'scheduling-entry.ts',
      },
      outfile: join(work, 'adapter.mjs'),
      bundle: true,
      platform: 'node',
      format: 'esm',
      target: 'node24',
      alias: {
        '@octocodeai/mcp-to-cli': resolve(root, '../mcp-to-cli/src/index.ts'),
      },
      banner: {
        js: "import {createRequire as bundleRequire} from 'node:module';const require=bundleRequire(import.meta.url);",
      },
    });
    mkdirSync(join(work, 'engine'));
    writeFileSync(
      join(work, 'engine/cli.mjs'),
      `
      import {appendFileSync,existsSync,writeFileSync} from 'node:fs';
      ${waitFor}
      const command=process.argv[2];
      appendFileSync('launches.jsonl',JSON.stringify({command,pid:process.pid})+'\\n');
      console.log('captured '+command+' evidence');
      writeFileSync(command+'.ready','ready');
      if(command==='run'||(command==='query'&&existsSync('hold-query')))
        await waitFor('release-'+command);
      console.log(JSON.stringify({command}));
    `
    );
    writeFileSync(
      join(work, 'fixture.mjs'),
      `
      import assert from 'node:assert/strict';
      import {existsSync,readFileSync,readdirSync,writeFileSync} from 'node:fs';
      import {spec,stopEngine,annotationRules,canRunOffline} from './adapter.mjs';
      ${waitFor}
      const call=async(name,input={},signal)=>
        (await spec.commands.find(row=>row.name===name).run(input,{signal})).json.structuredContent;
      const plan={steps:[{op:'wait',value:'ready'}]};
      const launches=()=>readFileSync('launches.jsonl','utf8').trim().split('\\n').map(JSON.parse);
      ${body}
    `
    );
    const result = await exec(process.execPath, [join(work, 'fixture.mjs')], {
      cwd: work,
      timeout: 5000,
      killSignal: 'SIGKILL',
    });
    assert.match(result.stdout, /scheduling verified/);
    completed = true;
  } finally {
    if (!completed) stopOwnedEngines(join(work, 'launches.jsonl'));
    rmSync(work, { recursive: true, force: true });
  }
}

test('shared command effects drive public annotations and offline scheduling while unknown commands stay serialized', async () => {
  await adapterFixture(`
    assert.deepEqual(Object.keys(annotationRules).sort(),spec.commands.map(row=>row.name).sort());
    for(const {name,annotations} of spec.commands) {
      assert.equal(annotations.readOnlyHint,annotationRules[name].kind==='readOnly',name);
      assert.equal(annotations.openWorldHint,annotationRules[name].openWorld,name);
      assert.equal(canRunOffline(name),annotations.readOnlyHint&&!annotations.openWorldHint,name);
    }
    for(const name of ['snapshot-query','measure-query','har-pager']) assert.equal(canRunOffline(name),true,name);
    for(const name of ['targets','protocol','snapshot','screenshot','api-replay','prune','har-redact','flow','session','not-a-command','toString','__proto__']) assert.equal(canRunOffline(name),false,name);
    console.log('scheduling verified');
  `);
});

test('adapter offline readers complete while the browser queue is held and browser requests remain ordered', async () => {
  await adapterFixture(`
    const browser=call('run',{plan});
    await waitFor('run.ready');
    const queued=[call('targets'),call('protocol',{search:'Page'}),call('helper',{name:'api-replay',args:['--help']})];
    const offline=[
      ['query',{file:'completed.json'}],
      ['query',{file:'completed.txt',format:'text',offset:0}],
      ['artifact',{file:'completed.txt',format:'text'}],
      ['schema',{}],['skill',{topic:'operating'}],
      ['helper',{name:'snapshot-query',args:['--file','snapshot.json']}],
      ['helper',{name:'measure-query',args:['--dir','capture']}],
      ['helper',{name:'har-pager',args:['--file','capture.har']}],
    ];
    const results=await Promise.all(offline.map(([name,input])=>call(name,input)));
    assert.ok(results.every(row=>row.ok));
    assert.equal(existsSync('release-run'),false);
    assert.equal(launches().some(row=>['targets','protocol','api-replay'].includes(row.command)),false);
    assert.equal(launches().filter(row=>row.command==='artifact').length,2,'window query is classified after normalization');
    writeFileSync('release-run','release');
    await Promise.all([browser,...queued]);
    assert.deepEqual(launches().filter(row=>['run','targets','protocol','api-replay'].includes(row.command)).map(row=>row.command),['run','targets','protocol','api-replay']);
    const directories=readdirSync('.octocode/octocode-chrome-devtools/tmp/adapter');
    assert.equal(directories.length,launches().length);
    assert.equal(new Set(directories).size,directories.length);
    console.log('scheduling verified');
  `);
});

test('cancelling an offline reader preserves browser ownership and cancelled queued browser calls never launch', async () => {
  await adapterFixture(`
    writeFileSync('hold-query','hold');
    const browser=call('run',{plan});
    await waitFor('run.ready');
    const active=new AbortController(),pending=new AbortController();
    const reader=call('query',{file:'completed.json'},active.signal).catch(error=>error);
    const queued=call('targets',{},pending.signal).catch(error=>error);
    await waitFor('query.ready');
    pending.abort();active.abort();
    const failure=JSON.parse((await reader).message);
    assert.equal(failure.cancelled,true);
    assert.equal(failure.outcomeUncertain,true);
    const capture=JSON.parse(readFileSync(failure.next.query.file,'utf8'));
    assert.match(readFileSync(capture.logs.stdout,'utf8'),/captured query evidence/);
    assert.equal(existsSync('release-run'),false);
    writeFileSync('release-run','release');
    assert.equal((await browser).ok,true);
    assert.equal((await queued).name,'AbortError');
    assert.equal(launches().some(row=>row.command==='targets'),false);
    console.log('scheduling verified');
  `);
});

test('queued browser cancellation settles before the active browser releases ownership', async () => {
  await adapterFixture(`
    const browser=call('run',{plan});
    await waitFor('run.ready');
    const controller=new AbortController();
    const cancelled=call('targets',{},controller.signal).catch(error=>error);
    const later=call('protocol',{search:'Page'});
    controller.abort();
    assert.equal((await cancelled).name,'AbortError');
    const {getEventListeners}=await import('node:events');
    assert.equal(getEventListeners(controller.signal,'abort').length,0);
    assert.equal(existsSync('release-run'),false);
    assert.deepEqual(launches().map(row=>row.command),['run']);
    writeFileSync('release-run','release');
    await Promise.all([browser,later]);
    assert.deepEqual(launches().map(row=>row.command),['run','protocol']);
    console.log('scheduling verified');
  `);
});

test('shutdown owns simultaneous browser and offline engines and refuses all later calls', async () => {
  await adapterFixture(`
    writeFileSync('hold-query','hold');
    const browser=call('run',{plan}).catch(error=>error);
    await waitFor('run.ready');
    const reader=call('query',{file:'completed.json'}).catch(error=>error);
    await waitFor('query.ready');
    stopEngine();
    for(const error of await Promise.all([browser,reader])) {
      const failure=JSON.parse(error.message);
      assert.equal(failure.ok,false);
      assert.ok(failure.next.query.file);
    }
    await assert.rejects(call('schema'),/shutting down/);
    await assert.rejects(call('targets'),/shutting down/);
    assert.deepEqual(launches().map(row=>row.command).sort(),['query','run']);
    console.log('scheduling verified');
  `);
});

test('separate browser ports run in parallel while cross-process callers on the same port serialize and reclaim dead-PID locks', async () => {
  await adapterFixture(`
    import {spawn} from 'node:child_process';
    import {mkdirSync} from 'node:fs';
    writeFileSync('engine/cli.mjs', \`
      import {appendFileSync,existsSync,writeFileSync} from 'node:fs';
      ${waitFor}
      const command = process.argv[2];
      const portIdx = process.argv.indexOf('--port');
      const port = portIdx >= 0 ? process.argv[portIdx + 1] : '9222';
      const tag = command + '-' + port;
      appendFileSync('launches.jsonl', JSON.stringify({ command, port, pid: process.pid }) + '\\\\n');
      writeFileSync(tag + '.ready', 'ready');
      if (command === 'run') await waitFor('release-' + tag);
      console.log(JSON.stringify({ command, port }));
    \`);

    // Plant a stale lock from a guaranteed-dead PID on port 9222; it must be reclaimed automatically.
    mkdirSync('.octocode/octocode-chrome-devtools/tmp/locks/port-9222.lock', { recursive: true, mode: 0o700 });
    writeFileSync('.octocode/octocode-chrome-devtools/tmp/locks/port-9222.lock/owner.json', JSON.stringify({ pid: 999999, token: 'dead', startedAt: 1 }));

    // Hold port 9222 in this process
    const hold9222 = call('run', { connection: { port: 9222 }, plan });
    await waitFor('run-9222.ready');

    // Port 9223 runs in parallel without waiting for port 9222
    const parallel9223 = await call('targets', { connection: { port: 9223 } });
    assert.equal(parallel9223.ok, true);
    assert.equal(existsSync('release-run-9222'), false);

    // Spawn a second OS process targeting port 9222; it must block on the cross-process lock
    writeFileSync('peer.mjs', \`
      import { spec } from './adapter.mjs';
      import { renameSync, writeFileSync } from 'node:fs';
      writeFileSync('peer.started.tmp', '1');
      renameSync('peer.started.tmp', 'peer.started');
      const res = await spec.commands.find(r => r.name === 'targets').run({ connection: { port: 9222 } }, {});
      writeFileSync('peer.done.tmp', JSON.stringify(res.json.structuredContent));
      renameSync('peer.done.tmp', 'peer.done');
    \`);
    const peer = spawn(process.execPath, ['peer.mjs'], { stdio: 'ignore' });
    await waitFor('peer.started');
    await new Promise(r => setTimeout(r, 80));
    assert.equal(existsSync('peer.done'), false, 'second OS process waits while port 9222 lock is held');

    // Release port 9222; both this process and the peer process complete in order
    writeFileSync('release-run-9222', 'go');
    assert.equal((await hold9222).ok, true);
    await waitFor('peer.done');
    assert.equal(JSON.parse(readFileSync('peer.done', 'utf8')).ok, true);
    await new Promise(r => peer.exitCode !== null ? r() : peer.once('exit', r));
    assert.deepEqual(
      launches().filter(r => r.port === '9222').map(r => r.command),
      ['run', 'targets']
    );
    console.log('scheduling verified');
  `);
});

test('helper and offline commands dispatch directly to their engine script without spawning cli.mjs as a middleman', async () => {
  await adapterFixture(`
    // Replace cli.mjs with a script that fails if called, and provide direct guide.mjs + group-command.mjs
    writeFileSync('engine/cli.mjs', "console.error('cli.mjs should not be spawned'); process.exit(99);");
    writeFileSync('engine/guide.mjs', "import {appendFileSync} from 'node:fs'; appendFileSync('launches.jsonl', JSON.stringify({direct:'guide',argv:process.argv.slice(2)})+'\\\\n'); console.log(JSON.stringify({topic:process.argv[2]??'operating'}));");
    writeFileSync('engine/group-command.mjs', "import {appendFileSync} from 'node:fs'; appendFileSync('launches.jsonl', JSON.stringify({direct:'group',held:process.env.OCTO_PORT_LOCK_HELD,argv:process.argv.slice(2)})+'\\\\n'); console.log(JSON.stringify({action:process.argv[2]}));");
    const skillRes = await call('skill', { topic: 'operating' });
    assert.equal(skillRes.ok, true);
    const groupRes = await call('group', { action: 'list', port: 9225 });
    assert.equal(groupRes.ok, true);
    const rows = launches();
    assert.equal(rows.length, 2);
    assert.equal(rows[0].direct, 'guide');
    assert.equal(rows[1].direct, 'group');
    assert.equal(rows[1].held, '9225');
    console.log('scheduling verified');
  `);
});
