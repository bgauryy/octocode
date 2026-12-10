import assert from 'node:assert/strict';
import { once } from 'node:events';
import { mkdirSync, readdirSync, symlinkSync } from 'node:fs';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import { DatabaseSync } from 'node:sqlite';
import { test } from 'node:test';
import { binary, execFileSync, isChildFailure, jsonCall, only, resetRegistry, root, spawn, tempWorkspace, withReasoning } from './helpers.ts';
import type { JsonRecord } from './json-record.ts';
import { fixture as storeFixture, runtime } from './store-support.ts';

const cliEntry = join(
  new URL('../', import.meta.url).pathname,
  'bin/octocode-agents-communication.mjs',
);
const claudeGuardScript = join(
  new URL('../', import.meta.url).pathname,
  'dist/hosts/claude-lease-guard.js',
);

test('locks filters by owner peer name as promised by the catalog contract', t => {
  const workspace = tempWorkspace(t, 'audit-locks-owner-', { real: true });
  const database = join(workspace, 'state.sqlite');
  const raw = jsonCall(binary, workspace, database);
  const call = (command: string, input: Record<string, unknown> = {}, session?: string) =>
    raw(command, withReasoning(command, input), session);

  const reviewer = call('join', { name: 'api-reviewer', vendor: 'claude' });
  const writer = call('join', { name: 'writer', vendor: 'codex' });
  const revLease = call('lock', { path: 'src/api.ts' }, reviewer.id).lease;
  call('lock', { path: 'src/other.ts' }, writer.id);

  const byName = call('locks', { owner: 'api-reviewer' }, writer.id);
  assert.deepEqual(byName.items.map((item: JsonRecord) => item.id), [revLease.id]);

  const byId = call('locks', { owner: reviewer.id }, writer.id);
  assert.deepEqual(byId.items.map((item: JsonRecord) => item.id), [revLease.id]);

  assert.deepEqual(call('locks', { owner: 'nonexistent-peer' }, writer.id).items, []);
});

test('fetch filters by recipient peer name for both targeted records and direct messages, including after leave', t => {
  const workspace = tempWorkspace(t, 'audit-fetch-to-', { real: true });
  const database = join(workspace, 'state.sqlite');
  const raw = jsonCall(binary, workspace, database);
  const call = (command: string, input: Record<string, unknown> = {}, session?: string) =>
    raw(command, withReasoning(command, input), session);

  const author = call('join', { name: 'author', vendor: 'claude' });
  const recipient = call('join', { name: 'api-reviewer', vendor: 'codex' });
  const other = call('join', { name: 'other', vendor: 'grok' });

  const sent = call('send_message', { to: 'api-reviewer', parts: [{ text: 'Direct review mail' }] }, author.id);
  call('send_message', { to: 'other', parts: [{ text: 'Unrelated mail' }] }, author.id);
  const targeted = call('record', { type: 'event', to: 'api-reviewer', data: { name: 'handoff' } }, author.id);
  call('record', { type: 'event', to: 'other', data: { name: 'other-handoff' } }, author.id);

  const liveEvents = call('fetch', { type: 'event', to: 'api-reviewer' }, author.id);
  assert.deepEqual(liveEvents.items.map((item: JsonRecord) => item.recordId), [targeted.recordId]);

  const liveMail = call('fetch', { type: 'message', to: 'api-reviewer' }, author.id);
  assert.deepEqual(liveMail.items.map((item: JsonRecord) => item.data.messageId), [sent.id]);

  // History queries by recipient name continue to work after the recipient leaves.
  call('leave', {}, recipient.id);
  const pastEvents = call('fetch', { type: 'event', to: 'api-reviewer' }, author.id);
  assert.deepEqual(pastEvents.items.map((item: JsonRecord) => item.recordId), [targeted.recordId]);
  assert.deepEqual(call('fetch', { type: 'event', to: 'unknown-peer' }, other.id).items, []);
});

test('blockingOwners inspects past 100 overlapping file leases to detect deadlocks and notify every blocker', t => {
  const workspace = tempWorkspace(t, 'audit-blocking-owners-', { real: true });
  const database = join(workspace, 'state.sqlite');
  const raw = jsonCall(binary, workspace, database);
  const call = (command: string, input: Record<string, unknown> = {}, session?: string) =>
    raw(command, withReasoning(command, input), session);

  const bulk = call('join', { name: 'bulk-holder', vendor: 'generic' }).id;
  const tail = call('join', { name: 'tail-holder', vendor: 'generic' }).id;
  const contender = call('join', { name: 'contender', vendor: 'generic' }).id;

  const db = new DatabaseSync(database);
  t.after(() => db.close());
  const at = Date.now();
  const insert = db.prepare(
    "INSERT INTO leases(workspace,path,kind,owner,acquiredAt,refreshedAt,expiresAt,reasoning,pathKey) VALUES(?,?,'file',?,?,?,?,?,?)",
  );
  for (let i = 0; i < 105; i++) {
    const file = join(workspace, 'src', `f-${String(i).padStart(3, '0')}.ts`);
    insert.run(workspace, file, bulk, at, at, at + 600_000, 'Bulk file reservation', file.toLowerCase());
  }
  // Lease #106 belongs to tail-holder, who waits on contender's gate.ts lease.
  call('lock', { path: 'src/z-tail.ts' }, tail);
  call('lock', { path: 'gate.ts' }, contender);
  assert.equal(call('lock', { path: 'gate.ts', wait: true }, tail).queued, true);

  // contender now tries to wait on the whole `src` tree: tail-holder holds lease #106 under `src` and waits on contender!
  const cycle = call('lock', { path: 'src', kind: 'tree', wait: true }, contender);
  assert.equal(cycle.ok, false);
  assert.equal(cycle.queued, undefined, 'must refuse deadlock even when cycle blocker is past the first 100 overlapping leases');
  assert.match(cycle.guidance, /would deadlock/);

  // Without a cycle, queueing on `src` notifies tail-holder as well as bulk-holder.
  const third = call('join', { name: 'waiter', vendor: 'generic' }).id;
  const queued = call('lock', { path: 'src', kind: 'tree', wait: true }, third);
  assert.equal(queued.queued, true);
  assert.equal(call('inbox', {}, tail).items.length, 1, '106th overlapping lease holder receives lease-wait notice');
});

test('borrowed MCP server survives expired session during initialize and tools/call without crashing', async t => {
  const workspace = tempWorkspace(t, 'audit-mcp-expired-', { real: true });
  const database = join(workspace, 'state.sqlite');
  const flags = ['--workspace', workspace, '--database', database];
  const raw = jsonCall(binary, workspace, database);

  const agent = raw('join', { name: 'borrowed-agent', vendor: 'claude', vendorSession: 'host-1' });
  const child = spawn(binary, ['mcp', '--session', agent.id, ...flags]);
  let stderr = '';
  child.stderr.on('data', chunk => (stderr += chunk));
  const exited = once(child, 'close');
  t.after(async () => {
    if (child.exitCode === null) child.kill('SIGKILL');
    await exited;
  });

  const lines = createInterface({ input: child.stdout })[Symbol.asyncIterator]();

  let id = 0;
  async function rpc(method: string, params: Record<string, unknown> = {}): Promise<JsonRecord> {
    child.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', id: ++id, method, params })}\n`);
    const next = await lines.next();
    assert.equal(next.done, false, `MCP crashed instead of responding: ${stderr}`);
    return JSON.parse(next.value);
  }

  // Confirm borrowed MCP finished startup, then expire the borrowed session BEFORE sending `initialize`:
  assert.deepEqual((await rpc('ping')).result, {});
  const db = new DatabaseSync(database);
  t.after(() => db.close());
  db.prepare('UPDATE sessions SET expiresAt=1 WHERE id=?').run(agent.id);

  const init = await rpc('initialize', { protocolVersion: '2025-03-26', capabilities: {}, clientInfo: { name: 'test', version: '1' } });
  assert.equal(init.error, undefined);
  assert.match(init.result.instructions, new RegExp(agent.id));

  const expiredCall = await rpc('tools/call', { name: 'messages', arguments: { type: 'read', input: {} } });
  assert.equal(expiredCall.result.isError, true);
  assert.match(expiredCall.result.content[0].text, /Unknown or expired session/);
  const { _meta: expiredMeta } = expiredCall.result;
  assert.equal(expiredMeta.caller.id, agent.id);

  // Once the external lifecycle owner resumes the session, the same MCP connection works immediately!
  raw('resume', { vendor: 'claude' }, agent.id);
  const revivedCall = await rpc('tools/call', { name: 'messages', arguments: { type: 'read', input: {} } });
  assert.equal(revivedCall.result.isError, undefined);

  child.stdin.end();
  const [code] = await exited;
  assert.equal(code, 0, stderr);
});

test('Claude lease guard denies subagent structured writes under parent session_id while allowing unguarded tools', t => {
  const workspace = tempWorkspace(t, 'audit-claude-subagent-', { real: true });
  const database = join(workspace, 'state.sqlite');
  const call = jsonCall(binary, workspace, database);
  const hostSession = 'claude-parent-session';
  const session = call('join', { name: 'parent', vendor: 'claude', vendorSession: hostSession }).id;
  call('lock', { path: 'guarded.txt', reasoning: 'Parent owns edit lease' }, session);

  const flags = ['--binary', binary, '--workspace', workspace, '--database', database, '--session', session, '--host-session', hostSession];
  const runGuard = (event: JsonRecord): JsonRecord =>
    JSON.parse(execFileSync(process.execPath, [claudeGuardScript, ...flags], { input: JSON.stringify(event), encoding: 'utf8' }));

  // Parent itself is admitted:
  assert.deepEqual(
    runGuard({ hook_event_name: 'PreToolUse', tool_name: 'Write', session_id: hostSession, cwd: workspace, tool_input: { file_path: 'guarded.txt', content: 'ok' } }),
    {},
  );
  // Subagent read-only tools remain allowed:
  assert.deepEqual(
    runGuard({ hook_event_name: 'PreToolUse', tool_name: 'Read', session_id: hostSession, agent_id: 'subagent-1', cwd: workspace, tool_input: { file_path: 'guarded.txt' } }),
    {},
  );
  // Subagent structured write sharing parent session_id MUST be denied:
  const subWrite = runGuard({
    hook_event_name: 'PreToolUse',
    tool_name: 'Write',
    session_id: hostSession,
    agent_id: 'subagent-1',
    agent_type: 'Explore',
    cwd: workspace,
    tool_input: { file_path: 'guarded.txt', content: 'hijack' },
  });
  assert.equal(subWrite.hookSpecificOutput?.permissionDecision, 'deny');
});

test('symlinked OCTOCODE_HOME resolves default database consistently in registry and host-hook context, and null alias fields fall back', t => {
  const rootDir = tempWorkspace(t, 'audit-home-symlink-', { real: true });
  const realHome = join(rootDir, 'real-home');
  const symlinkHome = join(rootDir, 'symlink-home');
  const workspace = join(rootDir, 'repo');
  mkdirSync(realHome, { recursive: true });
  mkdirSync(workspace, { recursive: true });
  symlinkSync(realHome, symlinkHome);

  const env = { ...process.env, OCTOCODE_HOME: symlinkHome };
  resetRegistry();
  const hookOut = JSON.parse(
    execFileSync(
      binary,
      ['host-hook', '--vendor', 'claude', '--workspace', workspace],
      {
        env,
        input: JSON.stringify({
          hookEventName: null,
          hook_event_name: 'SessionStart',
          sessionId: null,
          session_id: 'symlink-host',
          workspaceRoot: null,
          cwd: workspace,
        }),
        encoding: 'utf8',
      },
    ),
  );
  const contextText: string = hookOut.hookSpecificOutput.additionalContext;
  assert.match(contextText, /Communication identity:/);
  assert.doesNotMatch(contextText, /--database/, 'default database under symlinked OCTOCODE_HOME must not inject --database');
  assert.equal(existsSyncInRegistry(symlinkHome), false, 'default database under symlinked OCTOCODE_HOME must not register as custom DB');
});

function existsSyncInRegistry(home: string): boolean {
  try {
    return readdirSync(join(home, 'agents-communication', 'active-databases')).length > 0;
  } catch {
    return false;
  }
}

test('/cli accepts bare --branch names, --branch null, multiword commands after --json/help, and reports bad JSON via CliIo', async t => {
  const workspace = tempWorkspace(t, 'audit-cli-flags-', { real: true });
  const database = join(workspace, 'state.sqlite');
  const common = ['--workspace', workspace, '--database', database];
  const launch = (...args: string[]): JsonRecord =>
    JSON.parse(execFileSync(process.execPath, [cliEntry, '/cli', ...args, '--json'], { encoding: 'utf8', timeout: 10_000 }));

  const joined = launch('join', '--name', 'cli-agent', '--vendor', 'generic', '--branch', 'feature/api', ...common);
  assert.equal(typeof joined.id, 'string');
  assert.equal(launch('peers', ...common).items[0].branch, 'feature/api');

  launch('heartbeat', '--branch', 'release/1.0', '--session', joined.id, ...common);
  assert.equal(launch('peers', ...common).items[0].branch, 'release/1.0');

  launch('heartbeat', '--branch', 'null', '--session', joined.id, ...common);
  assert.equal(launch('peers', ...common).items[0].branch, undefined);

  // Multiword commands work even when `--json` or `help` precedes them:
  const dbInfo = JSON.parse(execFileSync(process.execPath, [cliEntry, '/cli', '--json', 'db', 'info', ...common], { encoding: 'utf8' }));
  assert.equal(dbInfo.exists, true);
  const helpDbInfo = execFileSync(process.execPath, [cliEntry, '/cli', 'help', 'db', 'info'], { encoding: 'utf8' });
  assert.match(helpDbInfo, /db-info/);

  // Programmatic runCommunicationCli honors CliIo instead of throwing uncaught on bad positional JSON:
  const { runCommunicationCli } = await import('../dist/cli.js');
  let err = '';
  const code = await runCommunicationCli(['fetch', '{"limit":"bad"}', '--session', joined.id, ...common], {
    stdout: () => {},
    stderr: text => { err += text; },
  });
  assert.equal(code, 2);
  assert.match(err, /limit|integer/i);
});

test('raw CLI validateFlags allows option values starting with -- and gives actionable bare db error', t => {
  const workspace = tempWorkspace(t, 'audit-raw-cli-', { real: true });
  const database = join(workspace, 'state.sqlite');
  // Bare `db` reaches the subcommand error rather than `Unknown command: db`:
  let bareDbError = '';
  try {
    execFileSync(binary, ['db', '--workspace', workspace, '--database', database], { encoding: 'utf8', stdio: 'pipe' });
  } catch (error) {
    assert.ok(isChildFailure(error));
    bareDbError = String(error.stderr);
  }
  assert.match(bareDbError, /Use db info, db protocol, db export, db retention, or db compact/);

  // Option value starting with `--` (e.g. `--name "--worker"`) is not mistaken for an unsupported flag:
  const joined = JSON.parse(
    execFileSync(binary, ['join', '{"vendor":"generic","name":"ok"}', '--workspace', workspace, '--database', database], { encoding: 'utf8' }),
  );
  assert.equal(typeof joined.id, 'string');
  // In `run`, `--prompt "--audit all"` must not fail flag validation with `--audit all is not supported for run`:
  let runError = '';
  try {
    execFileSync(binary, ['run', '--vendor', 'invalid-vendor', '--model', 'm', '--prompt', '--audit all', '--workspace', workspace, '--database', database], {
      encoding: 'utf8',
      stdio: 'pipe',
    });
  } catch (error) {
    assert.ok(isChildFailure(error));
    runError = String(error.stderr);
  }
  assert.doesNotMatch(runError, /is not supported for run/);
  assert.match(runError, /vendor/i);
});

test('proxy.persistUsage handles same-millisecond Pi messages without UUID collision and never throws on key conflicts', async t => {
  const f = storeFixture(t);
  const id = await f.join('pi-worker');
  const ts = 1_791_187_260_000;
  // Two distinct Pi assistant messages in the same millisecond with no event.uuid:
  runtime.proxy.persistUsage(f.store, id, 'pi', 'vs-1', {
    type: 'message_end',
    message: { role: 'assistant', timestamp: ts, usage: { input: 10, output: 5 } },
  });
  runtime.proxy.persistUsage(f.store, id, 'pi', 'vs-1', {
    type: 'message_end',
    message: { role: 'assistant', timestamp: ts, usage: { input: 25, output: 12 } },
  });
  assert.equal(only(f.store.db.raw.prepare("SELECT count(*) AS n FROM records WHERE type='usage'").get()).n, 2);

  // Even if an identical event.uuid is reused with conflicting numbers by a buggy vendor, persistUsage must not crash the worker:
  runtime.proxy.persistUsage(f.store, id, 'claude', 'vs-1', {
    type: 'result',
    uuid: 'dup-uuid',
    usage: { input_tokens: 10, output_tokens: 2 },
  });
  assert.doesNotThrow(() =>
    runtime.proxy.persistUsage(f.store, id, 'claude', 'vs-1', {
      type: 'result',
      uuid: 'dup-uuid',
      usage: { input_tokens: 99, output_tokens: 99 },
    }),
  );
  assert.equal(only(f.store.db.raw.prepare("SELECT count(*) AS n FROM records WHERE type='usage'").get()).n, 3);
});

test('view HTTP API decodes URL-encoded standard base64 cursors and braced/URN agent UUIDs', async t => {
  const workspace = tempWorkspace(t, 'audit-view-url-', { real: true });
  const database = join(workspace, 'state.sqlite');
  const call = jsonCall(binary, workspace, database, { stdio: ['pipe', 'pipe', 'pipe'] });
  const a = call('join', { name: 'Writer', vendor: 'codex' }).id;
  const b = call('join', { name: 'Reviewer', vendor: 'claude' }).id;
  for (const text of ['one', 'two', 'three']) {
    call('send_message', { to: b, parts: [{ text }], reasoning: 'Seed view messages' }, a);
  }

  const child = spawn(binary, ['view', '{"open":false}', '--workspace', workspace, '--database', database], { stdio: ['pipe', 'pipe', 'pipe'] });
  const closed = once(child, 'exit');
  t.after(async () => {
    if (child.exitCode === null) child.kill();
    await closed;
  });
  const line = await new Promise<string>(resolve => createInterface({ input: child.stdout }).once('line', resolve));
  const ready: JsonRecord = JSON.parse(line);

  const cursor = Buffer.from(JSON.stringify({ entity: 'message', id: 3, filters: {}, pad: '??????' })).toString('base64');
  assert.match(cursor, /[+/=]/);
  const resCursor = await fetch(`${ready.url}api/message?${new URLSearchParams({ after: cursor }).toString()}`);
  assert.equal(resCursor.status, 200);
  const bodyCursor = (await resCursor.json()) as JsonRecord;
  assert.equal(bodyCursor.items.length, 2);

  const resAgent = await fetch(`${ready.url}api/session?${new URLSearchParams({ agent: `{${a.toUpperCase()}}` }).toString()}`);
  assert.equal(resAgent.status, 200);
  const bodyAgent = (await resAgent.json()) as JsonRecord;
  assert.equal(bodyAgent.items.length, 1);
  assert.equal(bodyAgent.items[0].id, a);

  const resUrn = await fetch(`${ready.url}api/session?${new URLSearchParams({ agent: `urn:uuid:${a}` }).toString()}`);
  assert.equal(resUrn.status, 200);
  assert.equal(((await resUrn.json()) as JsonRecord).items.length, 1);

  assert.equal((await fetch(`${ready.url}api/message?after=%GG`)).status, 400);
});

test('native dispatch returns its committed DispatchOutcome even when optional usage persistence throws', async t => {
  const f = storeFixture(t);
  const sender = await f.join('sender');
  const receiver = await f.join('receiver');
  await f.call(sender, 'send_message', { to: receiver, parts: [{ text: 'Deliver me' }], wake: 'action' });
  const { createServer } = await import('node:net');
  const sockPath = join(f.workspace, 'mock.sock');
  const srv = createServer();
  await new Promise<void>(resolve => srv.listen(sockPath, resolve));
  t.after(() => srv.close());
  f.store.attach(receiver, { transport: 'claude', endpoint: sockPath, vendorSession: 'vs-1' });
  const items = f.store.stageBound(receiver, 'claude', f.store.attachment(receiver));
  assert.equal(items.length, 1);

  const clients = new runtime.dispatch.DeliveryClients();
  clients.pending = items;
  const brokenUsageStore = new Proxy(f.store, {
    get(target, prop, receiverProxy) {
      if (prop === 'recordUsage') {
        return () => {
          throw new Error('simulated telemetry failure');
        };
      }
      return Reflect.get(target, prop, receiverProxy);
    },
  });

  const outcome = await clients.finish(brokenUsageStore, receiver, 'grok', async () => ({
    kind: 'turn-completed',
    turnRequested: true,
    usage: { key: 'k-1', scope: 'turn', inputTokens: 5 },
  }));
  assert.equal(outcome.submitted, 1);
  assert.equal(only(f.store.db.raw.prepare('SELECT state FROM dispatches').get()).state, 'submitted');
});

test('pi-inbox message_end ignores negative token counts while persisting nonnegative counts cleanly', async t => {
  const { registerPiInbox } = await import('../dist/hosts/pi-inbox.js');
  const { fakePi } = await import('./helpers.ts');
  const errors = t.mock.method(console, 'error', () => {});
  const workspace = tempWorkspace(t, 'audit-pi-usage-', { real: true });
  const database = join(workspace, 'db.sqlite');
  const ledger: JsonRecord[] = [];
  const { host: pi, handlers } = fakePi(message => {
    ledger.push({ type: 'custom_message', ...message });
  });
  const ctx = {
    cwd: workspace,
    sessionManager: {
      getSessionId: () => 'pi-usage-test',
      getSessionFile: () => join(workspace, 'pi-session.jsonl'),
      getEntries: () => ledger,
    },
  };
  registerPiInbox(pi, { binary, database });
  await handlers.get('session_start')?.({}, ctx);
  try {
    await handlers.get('message_end')?.(
      { message: { role: 'assistant', timestamp: 42, usage: { input: -5, output: 14, cacheRead: 3, cacheWrite: -1 } } },
      ctx,
    );
    assert.equal(
      errors.mock.calls.some(call => String(call.arguments[0]).includes('Communication usage:')),
      false,
    );
    const db = new DatabaseSync(database);
    t.after(() => db.close());
    const row = only(db.prepare("SELECT data FROM records WHERE type='usage'").get());
    const data = JSON.parse(String(row.data)) as JsonRecord;
    assert.equal(data.inputTokens, undefined);
    assert.equal(data.cacheWriteTokens, undefined);
    assert.equal(data.outputTokens, 14);
    assert.equal(data.cachedInputTokens, 3);
    assert.equal(data.contextTokens, undefined);
  } finally {
    await handlers.get('session_shutdown')?.({}, ctx);
  }
});

test('canonical SQLite schema version is v1 and rejects non-v1 versions unchanged', t => {
  assert.equal(runtime.database.schema().schemaVersion, 1);
    assert.equal(runtime.catalog.catalog().database.schemaVersion, 1);
  const f = storeFixture(t);
  f.store.close();
  for (const version of [0, 2, 6, 9]) {
    const db = new DatabaseSync(f.file);
    db.exec(`PRAGMA user_version=${version}`);
    db.close();
    const inspected = runtime.database.inspect(f.file, f.workspace);
    assert.equal(inspected.compatible, false);
    assert.equal(inspected.schemaVersion, version);
    assert.equal(inspected.expectedSchemaVersion, 1);
    assert.throws(
      () => runtime.database.openDatabase(f.file, false, false),
      /Incompatible agents-communication database/,
    );
  }
});

test('Antigravity host-config and host-hook support named groups, PreInvocation injectSteps, presence-only PostToolUse, Stop allow, and workspacePaths scope', async t => {
  const workspace = tempWorkspace(t, 'antigravity-hook-', { real: true });
  const database = join(workspace, 'comm.sqlite');
  const flags = ['--workspace', workspace, '--database', database];
  const conversationId = 'ec33ebf9-0cba-4100-8142-c61503f6c587';

  const previewRun = spawn(binary, ['host-config', '--vendor', 'antigravity', ...flags], { stdio: ['pipe', 'pipe', 'pipe'] });
  let previewOut = '', previewErr = '';
  previewRun.stdout.on('data', chunk => { previewOut += chunk; });
  previewRun.stderr.on('data', chunk => { previewErr += chunk; });
  const [previewCode] = await once(previewRun, 'close');
  assert.equal(previewCode, 0, previewErr);
  const preview = JSON.parse(previewOut) as JsonRecord;
  const guardReceipt = JSON.parse(previewErr) as JsonRecord;
  assert.equal(guardReceipt.vendor, 'antigravity');
  assert.match(String(guardReceipt.reason), /Antigravity guard/);
  const group = preview['octocode-agents-communication'] as JsonRecord;
  assert.ok(group);
  assert.equal(Array.isArray(group.SessionStart), true);
  assert.equal(group.SessionStart[0].type, 'command');
  assert.equal(group.SessionStart[0].timeout, 10);
  assert.equal(group.SessionStart[0].hooks, undefined, 'SessionStart uses a flat handler list in Antigravity');
  assert.equal(Array.isArray(group.PreInvocation), true);
  assert.equal(group.PreInvocation[0].hooks, undefined, 'PreInvocation uses a flat handler list in Antigravity');
  assert.equal(group.PostToolUse[0].matcher, '');
  assert.equal(group.PostToolUse[0].hooks[0].timeout, 10);

  const hook = (event: string, override: JsonRecord = {}, cwd = workspace): JsonRecord =>
    JSON.parse(execFileSync(binary, ['host-hook', '--vendor', 'antigravity', ...flags], {
      cwd,
      input: JSON.stringify({
        hookEventName: event,
        conversationId,
        workspacePaths: [workspace],
        cwd: workspace,
        ...override,
      }),
      encoding: 'utf8',
      stdio: ['pipe', 'pipe', 'pipe'],
    }));

  // Workspace-less chat (`workspacePaths: []`, `cwd: ""`) must NOT match even when the hook process runs inside `workspace`.
  assert.deepEqual(hook('SessionStart', { workspacePaths: [], cwd: '' }, workspace), {});
  // Relative hook `cwd` must NOT resolve against the child process cwd across any vendor.
  const relClaude = JSON.parse(execFileSync(binary, ['host-hook', '--vendor', 'claude', ...flags], {
    cwd: workspace,
    input: JSON.stringify({ hook_event_name: 'SessionStart', session_id: 'rel-check', cwd: '.' }),
    encoding: 'utf8',
    stdio: ['pipe', 'pipe', 'pipe'],
  }));
  assert.deepEqual(relClaude, {});

  // Empty `cwd: ""` with valid `workspacePaths: [workspace]` binds cleanly and uses workspace-relative flags.
  const started = hook('SessionStart', { cwd: '' });
  const initialMsg = started.injectSteps?.[0]?.systemMessage?.systemMessage as string;
  assert.match(initialMsg, /Communication identity: [0-9a-f-]{36}\. CLI flags: --session [0-9a-f-]{36} --workspace \. --database comm\.sqlite/);
  assert.deepEqual(hook('SessionStart'), {});

  const call = jsonCall(binary, workspace, database, { stdio: ['pipe', 'pipe', 'pipe'] });
  const recipient = call('peers').items[0].id as string;
  const sender = call('join', { name: 'peer-sender', vendor: 'codex' }).id as string;
  const sent = call('send_message', { to: recipient, parts: [{ text: 'ANTIGRAVITY PREINVOCATION' }], reasoning: 'Deliver on PreInvocation' }, sender);

  // PostToolUse in Antigravity only accepts `{}`: it must renew near-expiry presence without consuming queued messages.
  const db = new DatabaseSync(database);
  t.after(() => db.close());
  db.prepare('UPDATE sessions SET expiresAt=? WHERE id=?').run(Date.now() + 5000, recipient);
  assert.deepEqual(hook('PostToolUse'), {});
  assert.ok(Number(only(db.prepare('SELECT expiresAt FROM sessions WHERE id=?').get(recipient)).expiresAt) > Date.now() + 45000);
  assert.equal(only(db.prepare('SELECT count(*) AS n FROM dispatches').get()).n, 0, 'PostToolUse must not stage messages in Antigravity');

  // PreInvocation injects the queued message once via injectSteps, then stays read-only `{}` when idle.
  const delivered = hook('PreInvocation');
  const deliveredMsg = delivered.injectSteps?.[0]?.systemMessage?.systemMessage as string;
  assert.match(deliveredMsg, /ANTIGRAVITY PREINVOCATION/);
  assert.deepEqual(hook('PreInvocation'), {});

  // Stop returns `{ decision: "allow" }` without blocking stop even while mail is unacknowledged.
  assert.deepEqual(hook('Stop'), { decision: 'allow' });
  call('complete', { messages: [sent.id] }, recipient);
  assert.deepEqual(hook('SessionEnd'), {});
});

test('Antigravity structured-edit lease guard gates write_file and edit_file via PreToolUse decisions', t => {
  const workspace = tempWorkspace(t, 'antigravity-guard-', { real: true });
  const database = join(workspace, 'coord.sqlite');
  const hostSession = 'ec33ebf9-0cba-4100-8142-c61503f6c587';
  const call = jsonCall(binary, workspace, database, { stdio: ['pipe', 'pipe', 'pipe'] });
  const session = call('join', { name: 'agy-writer', vendor: 'antigravity', vendorSession: hostSession }).id as string;
  const guardScript = join(root, 'dist/hosts/antigravity-lease-guard.js');
  const flags = ['--binary', binary, '--workspace', workspace, '--database', database, '--session', session, '--host-session', hostSession];
  const baseEvent: JsonRecord = {
    hookEventName: 'PreToolUse',
    conversationId: hostSession,
    workspacePaths: [workspace],
    cwd: workspace,
    toolCall: { id: 'toolu_1', name: 'write_file', args: { Path: 'src/app.ts', Content: 'export const x = 1;' } },
  };
  const runGuard = (input: JsonRecord | string = baseEvent, args = flags): JsonRecord =>
    JSON.parse(execFileSync(process.execPath, [guardScript, ...args], {
      input: typeof input === 'string' ? input : JSON.stringify(input),
      encoding: 'utf8',
      stdio: ['pipe', 'pipe', 'pipe'],
    }));

  // Preview config uses Antigravity named group + matcher.
  const cfg = JSON.parse(execFileSync(process.execPath, [guardScript, '--config', ...flags], {
    encoding: 'utf8',
    stdio: ['pipe', 'pipe', 'pipe'],
  })) as JsonRecord;
  assert.equal(cfg['octocode-agents-communication-guard'].PreToolUse[0].matcher, '^(write_file|edit_file)$');

  // Unrelated PreToolUse tools delegate with `{ decision: "allow" }`.
  assert.deepEqual(runGuard({ ...baseEvent, toolCall: { id: 't2', name: 'read_file', args: { Path: 'src/app.ts' } } }, []), { decision: 'allow' });

  // Unleased write_file / edit_file are denied.
  assert.equal(runGuard().decision, 'deny');
  call('lock', { path: 'src/app.ts', reasoning: 'Own src/app.ts for Antigravity edit' }, session);
  assert.deepEqual(runGuard(), { decision: 'allow' });
  assert.deepEqual(runGuard({ ...baseEvent, toolCall: { id: 't3', name: 'edit_file', args: { Path: 'src/app.ts', Target: 'a', Replacement: 'b' } } }), { decision: 'allow' });
  // Empty `cwd: ""` with valid `workspacePaths` and absolute `Path` is admitted when leased.
  assert.deepEqual(runGuard({ ...baseEvent, cwd: '', toolCall: { id: 't4', name: 'write_file', args: { Path: join(workspace, 'src/app.ts'), Content: 'x' } } }), { decision: 'allow' });
  // Subagent events and wrong sessions are denied.
  assert.equal(runGuard({ ...baseEvent, agent_id: 'sub-1' }).decision, 'deny');
  assert.equal(runGuard({ ...baseEvent, conversationId: '00000000-0000-0000-0000-000000000000' }).decision, 'deny');
});

test('mcp --auto-session survives restart after leave, crash recovery, and concurrent borrower connections', async t => {
  const workspace = tempWorkspace(t, 'auto-session-restart-', { real: true });
  const database = join(workspace, 'db.sqlite');
  const flags = ['--workspace', workspace, '--database', database, '--auto-session'];
  const openClient = async () => {
    const child = spawn(binary, ['mcp', ...flags], { stdio: ['pipe', 'pipe', 'pipe'] });
    let stderr = '';
    child.stderr.on('data', chunk => { stderr += chunk; });
    const exited = once(child, 'close');
    t.after(async () => { if (child.exitCode === null) child.kill('SIGKILL'); await exited; });
    const lines = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
    let reqId = 0;
    const request = async (method: string, params: object = {}): Promise<JsonRecord> => {
      child.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', id: ++reqId, method, params })}\n`);
      for (;;) {
        const next = await lines.next();
        assert.equal(next.done, false, stderr);
        const frame = JSON.parse(next.value) as JsonRecord;
        if ('id' in frame) {
          assert.equal(frame.error, undefined, JSON.stringify(frame));
          return frame.result as JsonRecord;
        }
      }
    };
    await request('initialize');
    return {
      child,
      request,
      close: async () => {
        child.stdin.end();
        const [code] = await exited;
        assert.equal(code, 0, stderr);
      },
      kill: async () => {
        child.kill('SIGKILL');
        await exited;
      },
    };
  };

  // 1. First connection starts and closes cleanly (leaves session expired).
  const first = await openClient();
  const firstPeers = JSON.parse((await first.request('tools/call', { name: 'agents', arguments: { type: 'list', input: {} } })).content[0].text) as JsonRecord;
  const sessionId = firstPeers.items[0].id as string;
  await first.close();

  // 2. Restarting `--auto-session` under the same parent PID revives the expired session instead of crashing.
  const second = await openClient();
  const borrower = await openClient();
  const secondPeers = JSON.parse((await second.request('tools/call', { name: 'agents', arguments: { type: 'list', input: {} } })).content[0].text) as JsonRecord;
  assert.equal(secondPeers.items.length, 1);
  assert.equal(secondPeers.items[0].id, sessionId);
  // Closing the concurrent borrower leaves the owner session active.
  await borrower.close();
  const afterBorrower = JSON.parse((await second.request('tools/call', { name: 'agents', arguments: { type: 'list', input: {} } })).content[0].text) as JsonRecord;
  assert.equal(afterBorrower.items.length, 1);

  // 3. SIGKILLing the owner and immediately restarting reclaims delivery ownership on the still-live session.
  await second.kill();
  const third = await openClient();
  const db = new DatabaseSync(database, { readOnly: true });
  t.after(() => db.close());
  assert.equal(runtime.ownerLock.deliveryOwnerLive(database, sessionId), true);
  await third.close();
});



