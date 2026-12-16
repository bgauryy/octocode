// A `script` module's run(cdp) return value comes back in the reply: inline as `result` when the
// reply stays within the JSON reply budget, else as `resultBytes` plus a `next.read` call whose
// pages rebuild the whole value. Only the file the host chose in its own capture folder counts.
import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { randomUUID } from 'node:crypto';
import {
  captureResult,
  INLINE_JSON_BYTES,
} from '../../dist/engine/capture-result.mjs';
import { SCRIPT_RESULT_NAME } from '../../dist/engine/script-result.mjs';
import { call, closeChrome } from '../../dist/runtime.js';

const engineDir = resolve(import.meta.dirname, '../../dist/engine');

/** One finished `script` call: its capture folder with stdout, stderr and an optional saved value. */
function scriptCall(workspace, { stdout = '', value, exitCode = 0 }) {
  const dir = join(
    workspace,
    '.octocode/octocode-browser-tools/tmp/adapter',
    randomUUID()
  );
  mkdirSync(dir, { recursive: true });
  const outputs = {};
  for (const [name, text] of [
    ['stdout', stdout],
    ['stderr', ''],
  ]) {
    writeFileSync(join(dir, `${name}.txt`), text);
    outputs[name] = {
      file: join(dir, `${name}.txt`),
      bytes: Buffer.byteLength(text),
    };
  }
  if (value !== undefined)
    writeFileSync(join(dir, SCRIPT_RESULT_NAME), JSON.stringify(value));
  return captureResult(
    { exitCode },
    outputs,
    dir,
    'script',
    engineDir,
    workspace
  );
}

async function inWorkspace(fn) {
  const workspace = mkdtempSync(join(tmpdir(), 'octo-script-result-'));
  const previous = process.cwd();
  process.chdir(workspace);
  try {
    await fn(workspace);
  } finally {
    closeChrome();
    process.chdir(previous);
    rmSync(workspace, { recursive: true, force: true });
  }
}

test('a small return value is the reply `result`, beside the printed output', async () =>
  inWorkspace(async workspace => {
    const value = { items: 3, names: ['alpha', 'beta', 'gamma'] };
    const reply = await scriptCall(workspace, { stdout: 'counted\n', value });
    assert.equal(reply.ok, true);
    assert.deepEqual(reply.result, value);
    assert.equal(reply.stdout, 'counted\n');
    assert.equal(reply.untrustedContent, true);
    assert.equal(reply.next?.read, undefined);

    // Printed JSON stays the reply `data`; the return value is still `result`.
    const both = await scriptCall(workspace, {
      stdout: '{"printed":true}\n',
      value: [1, 2],
    });
    assert.deepEqual(both.data, { printed: true });
    assert.deepEqual(both.result, [1, 2]);
  }));

test('a large return value is saved whole: resultBytes plus a next.read call that rebuilds it', async () =>
  inWorkspace(async workspace => {
    const value = Array.from({ length: 4000 }, (_, i) => ({
      i,
      text: `row "${i}" \\ ${'é'.repeat(i % 7)}`,
    }));
    const encoded = JSON.stringify(value);
    assert.ok(Buffer.byteLength(encoded) > INLINE_JSON_BYTES);
    const reply = await scriptCall(workspace, { value });
    assert.equal(reply.ok, true);
    assert.equal(reply.result, undefined);
    assert.equal(reply.resultBytes, Buffer.byteLength(encoded));
    assert.ok(Buffer.byteLength(JSON.stringify(reply)) <= INLINE_JSON_BYTES);
    // The continuation uses the tool contract's `next.read` channel name.
    assert.deepEqual(Object.keys(reply.next), ['read']);
    let next = reply.next.read;
    assert.equal(next.tool, 'query');
    let text = '';
    let pages = 0;
    while (next) {
      const page = await call(next.tool, next.query);
      // Every page rides inline: no page falls back to a stdout read.
      assert.equal(typeof page.data?.content, 'string', JSON.stringify(page));
      text += page.data.content;
      next = page.data.next;
      pages++;
    }
    assert.ok(pages > 1);
    assert.equal(text, encoded);
    assert.deepEqual(JSON.parse(text), value);
  }));

test('a failed script or a script that returned nothing has no result', async () =>
  inWorkspace(async workspace => {
    const silent = await scriptCall(workspace, { stdout: 'hello\n' });
    assert.equal(silent.ok, true);
    assert.equal(silent.stdout, 'hello\n');
    assert.equal('result' in silent, false);
    assert.equal('resultBytes' in silent, false);

    const failed = await scriptCall(workspace, { exitCode: 1, value: 7 });
    assert.equal(failed.ok, false);
    assert.equal('result' in failed, false);
    assert.equal(failed.next?.read, undefined);
  }));
