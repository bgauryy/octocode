import test from 'node:test';
import assert from 'node:assert/strict';
import { build } from 'esbuild';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { spec } from '../../dist/runtime.js';

const directory = mkdtempSync(join(tmpdir(), 'chrome-typed-args-'));
const outfile = join(directory, 'invocation.mjs');
await build({
  entryPoints: [new URL('../../src/invocation.ts', import.meta.url).pathname],
  outfile,
  bundle: true,
  platform: 'node',
  format: 'esm',
  target: 'node24',
});
const { engineArgs } = await import(pathToFileURL(outfile).href);
test.after(() => rmSync(directory, { recursive: true, force: true }));

const schema = name => spec.commands.find(c => c.name === name).schema;

test('open.cookies, wait, and schema.topic produce the exact engine argv and stdin', () => {
  const cookiesPayload = {
    from: { port: 9333 },
    domains: ['a.example.com', 'b.example.com'],
    exportStorageState: 'out.json',
    dryRun: true,
  };
  const openTransfer = engineArgs('open', {
    port: 9222,
    cookies: cookiesPayload,
    acknowledge: true,
  });
  assert.equal(openTransfer.command, 'open');
  assert.deepEqual(openTransfer.args, [
    '--port',
    '9222',
    '--cookies',
    JSON.stringify(cookiesPayload),
    '--acknowledge',
  ]);

  const waitBrowser = engineArgs('wait', {
    connection: { port: 9222 },
    role: 'table',
    name: 'API keys',
    ms: 100,
    timeoutMs: 4000,
  });
  assert.equal(waitBrowser.command, 'run');
  assert.deepEqual(waitBrowser.args, ['--port', '9222', '--plan', '-']);
  assert.deepEqual(JSON.parse(waitBrowser.stdin), {
    waitMs: 4000,
    steps: [
      {
        op: 'wait',
        role: 'table',
        name: 'API keys',
        ms: 100,
        timeoutMs: 4000,
      },
    ],
  });

  const guide = engineArgs('schema', {
    topic: 'browser-execution',
    offset: 100,
    length: 500,
  });
  assert.deepEqual(guide, {
    command: 'skill',
    args: ['browser-execution', '--offset', '100', '--length', '500'],
    stdin: undefined,
  });
});

test('open.cookies requires acknowledge: true and domains when not using storageState', () => {
  const open = schema('open');
  const valid = {
    port: 9222,
    cookies: {
      from: { port: 9333 },
      domains: ['a.example.com', 'b.example.com'],
      exportStorageState: 'out.json',
      dryRun: true,
    },
    acknowledge: true,
  };
  assert.equal(open.safeParse(valid).success, true);
  assert.equal(
    open.safeParse({ ...valid, acknowledge: undefined }).success,
    false
  );
  assert.equal(
    open.safeParse({
      ...valid,
      cookies: { from: { port: 9333 }, domains: [] },
    }).success,
    false
  );
});

test('script accepts an acknowledged typed file with connection, has no args and refuses an unacknowledged file', () => {
  const script = schema('script');
  assert.equal(
    script.safeParse({
      file: 'probe.mjs',
      acknowledge: true,
      connection: { port: 9222 },
    }).success,
    true
  );
  assert.equal(script.safeParse({ file: 'probe.mjs' }).success, false);
  for (const field of ['scriptTimeout', 'dryRun', 'noReload', 'browser'])
    assert.equal(
      script.safeParse({
        file: 'probe.mjs',
        acknowledge: true,
        connection: { [field]: true },
      }).success,
      false,
      field
    );
  assert.equal(
    script.safeParse({
      file: 'probe.mjs',
      acknowledge: true,
      args: ['--dry-run'],
    }).success,
    false
  );
});
