// A browser this package did not launch needs the user's consent (open with attach and acknowledge)
// before any route acts on it: tab selectors (`connection.targetUrl`, `target`, `newTab`) on run,
// check, script, cdp and tabs included, on the typed tools and the raw CLI alike. The consent holds
// for that browser launch until it restarts, so later calls on the port work without asking again.
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { mkdtempSync, realpathSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { freePortText as freePort } from '../fixtures/free-port.mjs';

const skill = join(import.meta.dirname, '../..');
const FAKE = join(skill, 'tests/fixtures/fake-chrome.mjs');
const OPEN = join(skill, 'dist/engine/open-browser.mjs');
const CLI = join(skill, 'dist/engine/cli.mjs');
const DEV_CHECK = join(skill, 'dist/engine/dev-check.mjs');
const REFUSAL = /did not launch is listening on port/;

async function foreign(port, browserId = 'fake') {
  const child = spawn(
    process.execPath,
    [FAKE, `--remote-debugging-port=${port}`, `--browser-id=${browserId}`],
    { stdio: ['ignore', 'pipe', 'inherit'] }
  );
  await new Promise((resolve, reject) => {
    child.stdout.once('data', resolve);
    child.once('exit', reject);
  });
  return child;
}
const stop = child =>
  new Promise(resolve => {
    if (child.exitCode !== null) return resolve();
    child.once('exit', resolve);
    child.kill();
  });
const workspace = () =>
  realpathSync(mkdtempSync(join(tmpdir(), 'octo-attach-routes-')));
const node = (cwd, file, args) =>
  spawnSync(process.execPath, [file, ...args], {
    cwd,
    encoding: 'utf8',
    timeout: 60000,
  });
const lastLine = result => JSON.parse(result.stdout.trim().split('\n').pop());
const tabUrl = 'http://example.test/signed-in';
const newTab = port =>
  fetch(`http://127.0.0.1:${port}/json/new?${encodeURIComponent(tabUrl)}`, {
    method: 'PUT',
  });

test('raw runner routes refuse a foreign browser until open attaches with consent, for that launch only', async () => {
  const port = await freePort();
  const cwd = workspace();
  let browser = await foreign(port);
  try {
    await newTab(port);
    const before = node(cwd, CLI, ['targets', '--port', port]);
    assert.notEqual(before.status, 0, before.stdout);
    assert.match(before.stderr, REFUSAL);
    assert.match(before.stderr, /attach: true/);
    assert.doesNotMatch(before.stdout, /signed-in/);
    const selected = node(cwd, CLI, [
      'run',
      '--json',
      JSON.stringify({ steps: [{ op: 'wait', ms: 1 }] }),
      '--port',
      port,
      '--target-url',
      'example.test',
    ]);
    assert.notEqual(selected.status, 0, selected.stdout);
    assert.match(selected.stderr, REFUSAL);

    const opened = node(cwd, OPEN, [
      '--port',
      port,
      '--attach',
      '--acknowledge',
    ]);
    assert.equal(opened.status, 0, opened.stdout);
    assert.equal(lastLine(opened).attached, true);
    const after = node(cwd, CLI, ['targets', '--port', port]);
    assert.equal(after.status, 0, after.stderr);
    assert.match(after.stdout, /example\.test/);

    // Another launch on the same port is another browser: the consent does not carry over.
    await stop(browser);
    browser = await foreign(port, 'restarted');
    const restarted = node(cwd, CLI, ['targets', '--port', port]);
    assert.notEqual(restarted.status, 0, restarted.stdout);
    assert.match(restarted.stderr, REFUSAL);
  } finally {
    await stop(browser);
    rmSync(cwd, { recursive: true, force: true });
  }
});

test('typed run and check with connection.targetUrl need the same consent, and keep it after attach', async () => {
  const { connectStdio } = await import('../fixtures/mcp-client.mjs');
  const port = Number(await freePort());
  const cwd = workspace();
  const browser = await foreign(port);
  const client = await connectStdio({
    command: process.execPath,
    args: [join(skill, 'bin/octocode-browser-tools.mjs')],
    cwd,
  });
  const text = reply => (reply.content ?? []).map(p => p.text ?? '').join('');
  const run = () =>
    client.callTool({
      name: 'run',
      arguments: {
        connection: { port, targetUrl: 'example.test' },
        plan: { steps: [{ op: 'wait', ms: 1 }] },
      },
    });
  const check = () =>
    client.callTool({
      name: 'check',
      arguments: {
        recipe: 'console-log',
        connection: { port, targetUrl: 'example.test' },
        options: { CONSOLE_MS: 100 },
      },
    });
  try {
    await newTab(port);
    for (const reply of [await run(), await check()]) {
      assert.equal(reply.isError, true, text(reply));
      assert.match(text(reply), REFUSAL);
    }
    const opened = await client.callTool({
      name: 'open',
      arguments: { port, attach: true, acknowledge: true },
    });
    assert.notEqual(opened.isError, true, text(opened));
    const after = await run();
    assert.doesNotMatch(text(after), REFUSAL);
    assert.notEqual(after.isError, true, text(after));
  } finally {
    await client.close();
    await stop(browser);
    rmSync(cwd, { recursive: true, force: true });
  }
});

test('check without a tab selector on a foreign browser names the route that works, not a retry that cannot', async () => {
  const port = await freePort();
  const cwd = workspace();
  const browser = await foreign(port);
  try {
    const opened = node(cwd, OPEN, [
      '--port',
      port,
      '--attach',
      '--acknowledge',
    ]);
    assert.equal(opened.status, 0, opened.stdout);
    const refused = node(cwd, DEV_CHECK, [
      '--port',
      port,
      '--url',
      'http://example.test/',
    ]);
    assert.notEqual(refused.status, 0);
    const said = `${refused.stdout}\n${refused.stderr}`;
    // The isolated-only rule stays; the message no longer asks for an attach the check cannot take.
    assert.doesNotMatch(said, /retry with attach/);
    assert.match(said, /isolated/);
    assert.match(said, /connection\.newTab/);
  } finally {
    await stop(browser);
    rmSync(cwd, { recursive: true, force: true });
  }
});
