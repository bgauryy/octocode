import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawn as spawnProcess } from 'node:child_process';
import { createHash } from 'node:crypto';
import { once } from 'node:events';
import { writeFileSync } from 'node:fs';
import { spawn, execFileSync } from './helpers.ts';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { binary, tempWorkspace, fastHeartbeatEnv, waitFor, only, isChildFailure } from './helpers.ts';
import type { TestContext } from 'node:test';
import type { JsonRecord } from './json-record.ts';

const { catalog, ownerLock } = await import('../dist/runtime.js');

function fixture(t: TestContext) {
  const workspace = tempWorkspace(t, 'communication-mcp-lifecycle-', { real: true });
  const database = join(workspace, 'communication.sqlite');
  const flags = ['--workspace', workspace, '--database', database];
  const call = (...args: string[]): JsonRecord => JSON.parse(execFileSync(binary, [...args, ...flags], {encoding:'utf8',stdio:['pipe','pipe','pipe']}));
  return {workspace, database, flags, call};
}
function start(t: TestContext, f: ReturnType<typeof fixture>, args: string[], env = process.env) {
  const child = spawn(binary, ['mcp', ...args, ...f.flags], {env});
  t.after(() => { if (child.exitCode === null) child.kill('SIGKILL'); });
  let stdout = '', stderr = '';
  child.stdout.on('data', data => stdout += data);
  child.stderr.on('data', data => stderr += data);
  const closed = new Promise<{ code: number | null; stdout: string; stderr: string }>((resolve,reject) => { child.once('error',reject);child.once('close',code=>resolve({code,stdout,stderr})); });
  async function ready() {
    const deadline = Date.now() + 10000;
    while (Date.now() < deadline) {
      const line = stderr.split('\n').slice(0,-1).find(line => line.includes('mcp_ready'));
      if (line) return JSON.parse(line);
      if (child.exitCode !== null) throw new Error(stderr);
      await new Promise(resolve=>setTimeout(resolve,20));
    }
    throw new Error(`No readiness: ${stderr}`);
  }
  return {child, closed, ready};
}
const initialize = `${JSON.stringify({jsonrpc:'2.0',id:1,method:'initialize',params:{protocolVersion:'2024-11-05',capabilities:{},clientInfo:{name:'test',version:'1'}}})}\n`;

test('managed MCP joins once, binds tools, keeps stdout pure and leaves on EOF', async t => {
  const f = fixture(t), worker = start(t,f,['--managed','--name','worker','--vendor','generic','--tools','agents,messages']);
  const ready = await worker.ready();
  assert.equal(ready.delivery,'manual-inbox');assert.equal(ready.automaticWake,false);
  worker.child.stdin.end(`${initialize + JSON.stringify({jsonrpc:'2.0',id:2,method:'tools/call',params:{name:'agents',arguments:{type:'list',input:{}}}})}\n`);
  const result = await worker.closed;assert.equal(result.code,0,result.stderr);
  const frames = result.stdout.trim().split('\n').map((line): JsonRecord => JSON.parse(line));
  assert.equal(frames.length,2);assert.ok(frames.every((frame: JsonRecord)=>frame.jsonrpc==='2.0'));
  assert.match(frames[0].result.instructions,new RegExp(ready.session));
  const peers=JSON.parse(frames[1].result.content[0].text);assert.equal(peers.items[0].id,ready.session);
  assert.equal(f.call('peers').items.length,0);
});

test('managed MCP refuses another owner without ending its identity and leaves on signal', async t => {
  const f=fixture(t), worker=start(t,f,['--managed','--name','worker','--vendor','generic']);
  const ready=await worker.ready();
  const duplicate=start(t,f,['--managed','--session',ready.session,'--vendor','generic']);duplicate.child.stdin.end();
  const rejected=await duplicate.closed;assert.equal(rejected.code,1);assert.match(rejected.stderr,/Another delivery owner/);
  assert.equal(f.call('peers').items[0].id,ready.session);
  worker.child.kill('SIGTERM');const ended=await worker.closed;assert.equal(ended.code,0,ended.stderr);
  assert.equal(f.call('peers').items.length,0);
});

test('automatic MCP borrows a stalled live owner without reviving it or releasing its leases', { timeout: 60000 }, async t => {
  const f = fixture(t);
  const vendorSession = `auto:${createHash('sha256').update(`${f.workspace}:${process.pid}`).digest('hex').slice(0, 16)}`;
  const agent = f.call('join', JSON.stringify({ name: 'stalled-owner', vendor: 'mcp-host', vendorSession }));
  const lease = f.call('lock', JSON.stringify({ path: 'owned.txt', reasoning: 'Preserve the live owner across a presence lapse' }), '--session', agent.id).lease;
  const owner = await ownerLock.claimDeliveryOwner(f.database, agent.id);
  t.after(() => owner.release());
  const db = new DatabaseSync(f.database);
  t.after(() => db.close());
  db.prepare('UPDATE sessions SET expiresAt=1 WHERE id=?').run(agent.id);
  const before = db.prepare('SELECT * FROM sessions WHERE id=?').get(agent.id);
  const records = only(db.prepare('SELECT count(*) AS n FROM records').get()).n;

  const borrower = start(t, f, ['--auto-session']);
  borrower.child.stdin.end(initialize);
  const result = await borrower.closed;

  assert.deepEqual(db.prepare('SELECT * FROM sessions WHERE id=?').get(agent.id), before, 'borrowing cannot change another owner\'s presence');
  assert.equal(only(db.prepare('SELECT count(*) AS n FROM leases WHERE id=?').get(lease.id)).n, 1, 'the live owner retains its lease');
  assert.equal(only(db.prepare('SELECT count(*) AS n FROM records').get()).n, records, 'borrowing writes no lifecycle events');
  assert.equal(result.code, 0, result.stderr);
  assert.match(JSON.parse(result.stdout.trim()).result.instructions, /external lifecycle owner/);
});

test('automatic MCP losing the ownership race borrows without closing the winning identity', { timeout: 60000 }, async t => {
  const f = fixture(t);
  const barrier = join(f.workspace, 'claim-barrier.mjs');
  writeFileSync(barrier, `
    import { Server } from 'node:net';
    const listen = Server.prototype.listen;
    Server.prototype.listen = function (...args) {
      Server.prototype.listen = listen;
      process.send('claim-ready');
      process.once('message', () => {
        listen.apply(this, args);
        process.disconnect();
      });
      return this;
    };
  `);
  const child = spawnProcess(process.execPath, ['--import', barrier, binary, 'mcp', '--auto-session', ...f.flags], { stdio: ['pipe', 'pipe', 'pipe', 'ipc'] });
  assert.ok(child.stdin && child.stdout && child.stderr);
  let stdout = '', stderr = '';
  child.stdout.on('data', data => stdout += data);
  child.stderr.on('data', data => stderr += data);
  const closed = once(child, 'close');
  t.after(async () => { if (child.exitCode === null) child.kill('SIGKILL'); await closed; });
  const ready = await Promise.race([once(child, 'message'), closed.then(() => { throw new Error(stderr || 'MCP exited before claiming ownership'); })]);
  assert.equal(ready[0], 'claim-ready');

  const agent = f.call('peers').items[0];
  const owner = await ownerLock.claimDeliveryOwner(f.database, agent.id);
  t.after(() => owner.release());
  const lease = f.call('lock', JSON.stringify({ path: 'winner.txt', reasoning: 'Keep the winning connection\'s lease' }), '--session', agent.id).lease;
  child.send('continue');
  child.stdin.end(initialize);
  const [code] = await closed;

  assert.equal(f.call('peers').items[0]?.id, agent.id, 'the losing connection cannot leave the winning identity');
  assert.equal(f.call('locks', '{}', '--session', agent.id).items[0]?.id, lease.id);
  assert.equal(code, 0, stderr);
  assert.match(JSON.parse(stdout.trim()).result.instructions, /external lifecycle owner/);
});

test('managed MCP resumes expired identity and removes stale leases; plain MCP leaves live identity untouched', async t => {
  const f=fixture(t), agent=f.call('join',JSON.stringify({name:'worker',vendor:'generic'}));
  f.call('lock',JSON.stringify({path:'owned.txt',reasoning:'Verify stale lease recovery'}),'--session',agent.id);
  const db=new DatabaseSync(f.database);t.after(()=>db.close());
  db.prepare('UPDATE sessions SET expiresAt=0 WHERE id=?').run(agent.id);
  const worker=start(t,f,['--managed','--session',agent.id,'--vendor','generic']);await worker.ready();
  assert.equal(only(db.prepare('SELECT count(*) AS n FROM leases WHERE owner=?').get(agent.id)).n,0);
  assert.equal(f.call('peers').items[0].id,agent.id);worker.child.stdin.end();assert.equal((await worker.closed).code,0);
  f.call('resume','{"vendor":"generic"}','--session',agent.id);
  const plain=start(t,f,['--session',agent.id]);plain.child.stdin.end(initialize);const result=await plain.closed;
  assert.equal(result.code,0,result.stderr);assert.equal(result.stderr,'');assert.equal(f.call('peers').items[0].id,agent.id);
  const instructions = JSON.parse(result.stdout.trim()).result.instructions;
  assert.match(instructions, /external lifecycle owner/);
  assert.match(instructions, /does not renew or release/);
});

test('managed MCP maintains idle presence and fails closed on externally expired identity', async t => {
  const f=fixture(t),worker=start(t,f,['--managed','--name','worker','--vendor','generic'],fastHeartbeatEnv());
  const ready=await worker.ready(), db=new DatabaseSync(f.database);t.after(()=>db.close());
  db.exec('PRAGMA busy_timeout=5000');
  const expiresAt=()=>only<JsonRecord>(db.prepare('SELECT expiresAt FROM sessions WHERE id=?').get(ready.session)).expiresAt;
  const initial=expiresAt();
  await waitFor(()=>expiresAt()>initial,{message:'Idle managed MCP did not renew presence'});
  f.call('leave','--session',ready.session);
  const result=await worker.closed;assert.equal(result.code,1);assert.match(result.stderr,/expired session/);
  assert.equal(f.call('peers').items.length,0);
});

test('heartbeat override is a bounded integer and invalid values fail closed before readiness', t => {
  const f=fixture(t);
  for(const value of ['abc','49','60001','1e3','-100',' 12.5 ']){
    let error: unknown;
    try { execFileSync(binary,['mcp','--managed','--name','bad-heartbeat','--vendor','generic',...f.flags],{input:'',encoding:'utf8',stdio:['pipe','pipe','pipe'],env:fastHeartbeatEnv(process.env,value)}); } catch(caught) { error=caught; }
    assert.ok(error,`${value} must be rejected`);
    assert.ok(isChildFailure(error));assert.equal(error.status,1);
    const stderr=String(error.stderr);assert.match(stderr,/OCTOCODE_COMMUNICATION_HEARTBEAT_MS must be an integer from 50 to 60000/);assert.doesNotMatch(stderr,/mcp_ready/);
  }
  assert.equal(f.call('peers').items.length,0,'rejected configuration leaves no live identity');
});

test('built entry exposes managed stdio MCP with discovery, calls and EOF cleanup', t => {
  const f=fixture(t);
  const requests=`${initialize+[
    {method:'notifications/initialized'},
    {id:2,method:'tools/list'},
    {id:3,method:'tools/call',params:{name:'agents',arguments:{type:'status',input:{status:'busy',task:'Verify launcher binding'}}}},
    {id:4,method:'tools/call',params:{name:'messages',arguments:{type:'read',input:{}}}},
  ].map(frame=>JSON.stringify({jsonrpc:'2.0',...frame})).join('\n')}\n`;
  const frames=execFileSync(binary,['mcp','--managed','--name','launcher-check','--vendor','generic','--tools','messaging',...f.flags],{input:requests,encoding:'utf8',timeout:10000,stdio:['pipe','pipe','pipe']}).trim().split('\n').map((line): JsonRecord=>JSON.parse(line));
  assert.equal(frames.length,4,'Notifications emit no stdout frame');
  assert.deepEqual(frames[0].result.capabilities,{tools:{}});
  assert.deepEqual(frames[1].result.tools.map((tool: JsonRecord)=>tool.name),catalog.selectedTools('messaging').map((tool: JsonRecord)=>tool.name));
  for(const frame of frames)assert.equal(frame.jsonrpc,'2.0');
  for(const frame of frames.slice(2))assert.equal(frame.result.isError,undefined);
  assert.equal(f.call('peers').items.length,0,'EOF releases the managed identity');
});
