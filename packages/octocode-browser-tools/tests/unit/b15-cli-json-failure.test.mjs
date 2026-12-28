// B15: `/cli <command> --json` prints one JSON shape on stdout whether the call succeeds or fails:
// `{structuredContent}` as MCP returns it (`ok: false`, summary, cause and continuations on a
// failure). The exit code carries the failure, and stderr keeps only the human summary, so a
// script that reads stdout never misses a failure.
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { freePort } from '../fixtures/free-port.mjs';

const bin = join(import.meta.dirname, '../../bin/octocode-browser-tools.mjs');

const cli = (cwd, command, input) => {
  writeFileSync(join(cwd, 'in.json'), JSON.stringify(input));
  return spawnSync(
    process.execPath,
    [bin, '/cli', command, '--input', 'in.json', '--json'],
    { cwd, encoding: 'utf8' }
  );
};

/** The one JSON value stdout holds; anything else on stdout fails the test. */
const stdoutJson = reply => {
  const lines = reply.stdout.split('\n').filter(Boolean);
  assert.equal(
    lines.length,
    1,
    `stdout: ${reply.stdout}\nstderr: ${reply.stderr}`
  );
  return JSON.parse(lines[0]);
};

test('/cli --json: success and failure share the stdout shape; the exit code carries the failure', async () => {
  const cwd = realpathSync(mkdtempSync(join(tmpdir(), 'octo-b15-')));
  try {
    const done = cli(cwd, 'wait', { ms: 1 });
    assert.equal(done.status, 0, done.stderr);
    const success = stdoutJson(done);
    assert.deepEqual(Object.keys(success), ['structuredContent']);
    assert.equal(success.structuredContent.ok, true);

    // Nothing listens on this port: the runner fails.
    const port = await freePort();
    const failed = cli(cwd, 'run', {
      connection: { port },
      plan: { steps: [{ op: 'evaluate', expression: '1' }] },
    });
    assert.notEqual(failed.status, 0);
    const failure = stdoutJson(failed);
    assert.deepEqual(Object.keys(failure), Object.keys(success));
    assert.equal(failure.structuredContent.ok, false);
    assert.match(failure.structuredContent.summary, /^Failed: /);
    // stderr is for people: the summary, not a second JSON copy.
    assert.match(failed.stderr, /Failed: /);
    assert.doesNotMatch(failed.stderr, /^\{/m);
  } finally {
    rmSync(cwd, { recursive: true, force: true });
  }
});
