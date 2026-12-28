// B11: an engine refusal ({status: "ERROR"} on stdout) is an error reply on every surface, never ok.
import test from 'node:test';
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { mkdtempSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { promisify } from 'node:util';
import { freePort } from '../fixtures/free-port.mjs';
import {
  ENGINE_REFUSAL_STATUS,
  captureResult,
} from '../../dist/engine/capture-result.mjs';

const bin = join(import.meta.dirname, '../../bin/octocode-browser-tools.mjs');
const engine = join(import.meta.dirname, '../../dist/engine/cdp-proxy.mjs');

/** captureResult over one stdout text, as the adapter captured it, with the given exit status. */
async function shape(command, stdoutText, exitCode = 0) {
  const directory = mkdtempSync(join(tmpdir(), 'b11-'));
  try {
    const file = name => join(directory, `${name}.txt`);
    writeFileSync(file('stdout'), stdoutText);
    writeFileSync(file('stderr'), '');
    const outputs = Object.fromEntries(
      ['stdout', 'stderr'].map(name => [
        name,
        { file: file(name), bytes: statSync(file(name)).size },
      ])
    );
    return await captureResult(
      { exitCode },
      outputs,
      directory,
      command,
      undefined,
      directory
    );
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}

test('a host engine refusal is not ok even when the engine exits 0; successes are unchanged', async () => {
  const refusal = { status: ENGINE_REFUSAL_STATUS, message: 'refused here' };
  for (const command of ['proxy', 'open', 'cleanup']) {
    const reply = await shape(command, `${JSON.stringify(refusal)}\n`);
    assert.equal(reply.ok, false, command);
    assert.deepEqual(reply.data, refusal, command);
  }
  const started = { status: 'PROXY_STARTED', port: 9222 };
  const ok = await shape('proxy', `${JSON.stringify(started)}\n`);
  assert.equal(ok.ok, true);
  assert.deepEqual(ok.data, started);
});

test('page or script output cannot turn a call into a refusal', async () => {
  const page = `${JSON.stringify({ status: ENGINE_REFUSAL_STATUS })}\n`;
  for (const command of ['script', 'evaluate', 'extract'])
    assert.equal((await shape(command, page)).ok, true, command);
});

test('proxy start with no browser fails on the CLI with a non-zero exit and the refusal data', async () => {
  const cwd = mkdtempSync(join(tmpdir(), 'b11-cli-'));
  const port = await freePort();
  try {
    const failure = await promisify(execFile)(
      process.execPath,
      [bin, 'proxy', '--action', 'start', '--port', String(port), '--json'],
      { cwd }
    ).then(
      () => assert.fail('the CLI exited 0 on a refusal'),
      error => error
    );
    assert.notEqual(failure.code, 0);
    const payload = JSON.parse(
      [failure.stdout, failure.stderr]
        .flatMap(text => text.split('\n'))
        .find(line => line.includes('"ok":false')) ??
        assert.fail(`no failure payload: ${failure.stdout}${failure.stderr}`)
    );
    const reply = payload.structuredContent ?? payload;
    assert.equal(reply.ok, false);
    assert.equal(reply.data.status, ENGINE_REFUSAL_STATUS);
    assert.equal(reply.error, reply.data.message);
    // The engine itself exits non-zero too, so its raw callers agree.
    const raw = await promisify(execFile)(
      process.execPath,
      [engine, 'start', '--port', String(port)],
      { cwd }
    ).then(
      () => assert.fail('the proxy engine exited 0 on a refusal'),
      error => error
    );
    assert.notEqual(raw.code, 0);
    assert.equal(JSON.parse(raw.stdout).status, ENGINE_REFUSAL_STATUS);
  } finally {
    rmSync(cwd, { recursive: true, force: true });
  }
});
