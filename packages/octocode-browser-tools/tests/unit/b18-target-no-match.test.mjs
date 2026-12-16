// B18: a tab selection that matches nothing keeps its cause. The reply's error names the selector
// that matched no target (`TARGET_NOT_FOUND`), and `candidates` lists the tabs that selection could
// pick instead (filtered as selection filters them: no Chrome-internal page while a web page is
// open, no frame, worker or browser_ui target), each with the executable call that repeats the
// request on that tab. CLI `--json` and MCP return the same reply.
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { freePortText as freePort } from '../fixtures/free-port.mjs';

const skill = join(import.meta.dirname, '../..');
const bin = join(skill, 'bin/octocode-browser-tools.mjs');
const { selectTarget } = await import(
  join(skill, 'dist/engine/cdp-runner-targets.mjs')
);
const { targetCandidates } = await import(
  join(skill, 'dist/engine/cdp-runner-session.mjs')
);

const row = (id, type, url, extra = {}) => ({
  id,
  type,
  url,
  title: id,
  webSocketDebuggerUrl: `ws://127.0.0.1/devtools/${type}/${id}`,
  ...extra,
});
const endpoint = targets => ({
  targets: async () => targets,
  activate: async () => {},
});
const site = 'http://127.0.0.1:4173';
const app = row('app', 'page', `${site}/`);
const other = row('other', 'page', `${site}/other?token=secret`);
const newTab = row('ntp', 'page', 'chrome://newtab/');
const untrusted = row(
  'ntp-frame',
  'iframe',
  'chrome-untrusted://new-tab-page/one-google-bar'
);
const browserUi = row('omnibox', 'browser_ui', 'chrome://omnibox-popup/');
const worker = row('sw', 'service_worker', `${site}/sw.js`);
const prerender = row('pre', 'page', `${site}/next`, { subtype: 'prerender' });
const all = [newTab, untrusted, browserUi, app, worker, other, prerender];
const candidateOf = t => ({
  id: t.id,
  type: t.type,
  title: t.title,
  url: t.url.split('?')[0],
});

test('a URL that matches no target fails with its cause and the tabs selection could pick', async () => {
  for (const strict of [true, false]) {
    const selected = await selectTarget(
      endpoint(all),
      { strict, targetUrl: 'nomatch-q' },
      () => {}
    );
    assert.match(
      selected.error,
      /^\[ERROR\] TARGET_NOT_FOUND No target URL matching "nomatch-q"/
    );
    assert.deepEqual(
      targetCandidates(selected.error),
      [app, other].map(candidateOf)
    );
  }
  // With only Chrome's own page open, that page is the tab selection would pick.
  const alone = await selectTarget(
    endpoint([newTab, untrusted, browserUi]),
    { targetUrl: 'nomatch-q' },
    () => {}
  );
  assert.deepEqual(targetCandidates(alone.error), [candidateOf(newTab)]);
  // A --target-type selection lists the targets of that type.
  const typed = await selectTarget(
    endpoint(all),
    { targetUrl: 'nomatch-q', targetType: 'service_worker' },
    () => {}
  );
  assert.deepEqual(targetCandidates(typed.error), [candidateOf(worker)]);
});

test('a target type that matches nothing names its cause', async () => {
  const selected = await selectTarget(
    endpoint(all),
    { targetType: 'shared_worker' },
    () => {}
  );
  assert.match(
    selected.error,
    /^\[ERROR\] TARGET_NOT_FOUND No target of type "shared_worker"/
  );
});

/** An approved fake browser (open attach + acknowledge) with the given tab URLs, and an MCP client on it. */
async function approvedFake(urls) {
  const cwd = realpathSync(mkdtempSync(join(tmpdir(), 'octo-b18-')));
  const port = await freePort();
  const child = spawn(
    process.execPath,
    [
      join(skill, 'tests/fixtures/fake-chrome.mjs'),
      `--remote-debugging-port=${port}`,
    ],
    { stdio: ['ignore', 'pipe', 'inherit'] }
  );
  await new Promise((resolve, reject) => {
    child.stdout.once('data', resolve);
    child.once('exit', reject);
  });
  const base = `http://127.0.0.1:${port}`;
  for (const url of urls)
    await fetch(`${base}/json/new?${url}`, { method: 'PUT' });
  const { connectStdio } = await import('../fixtures/mcp-client.mjs');
  const client = await connectStdio({
    command: process.execPath,
    args: [bin],
    cwd,
  });
  const opened = await client.callTool({
    name: 'open',
    arguments: { port: Number(port), attach: true, acknowledge: true },
  });
  assert.notEqual(opened.isError, true, JSON.stringify(opened.content));
  return {
    cwd,
    port,
    client,
    tabs: async () => (await fetch(`${base}/json`)).json(),
    stop: async () => {
      await client.close();
      if (child.exitCode === null) {
        const exited = new Promise(resolve => child.once('exit', resolve));
        child.kill();
        await exited;
      }
      rmSync(cwd, { recursive: true, force: true });
    },
  };
}

test('typed run: a URL matching no tab states the cause and one executable call per candidate, on MCP and CLI', async () => {
  const fake = await approvedFake([
    'chrome://newtab/',
    'http://example.test/a',
    'http://example.test/b',
  ]);
  try {
    const input = {
      connection: { port: Number(fake.port), targetUrl: 'nomatch-q' },
      plan: { steps: [{ op: 'evaluate', expression: '1' }] },
    };
    const web = (await fake.tabs())
      .filter(tab => !tab.url.startsWith('chrome:'))
      .map(tab => tab.id)
      .sort();
    const check = (reply, via) => {
      assert.equal(reply.ok, false, via);
      for (const text of [reply.error, reply.summary])
        assert.match(
          text,
          /TARGET_NOT_FOUND No target URL matching "nomatch-q"/,
          `${via}: ${JSON.stringify(reply)}`
        );
      assert.deepEqual(
        (reply.candidates ?? []).map(c => c.id).sort(),
        web,
        `${via}: ${JSON.stringify(reply)}`
      );
      for (const candidate of reply.candidates) {
        assert.equal(candidate.next.tool, 'run');
        assert.deepEqual(candidate.next.query, {
          ...input,
          connection: { port: Number(fake.port), target: candidate.id },
        });
      }
    };
    const mcp = await fake.client.callTool({ name: 'run', arguments: input });
    assert.equal(mcp.isError, true);
    check(mcp.structuredContent, 'mcp');

    writeFileSync(join(fake.cwd, 'in.json'), JSON.stringify(input));
    const cli = spawnSync(
      process.execPath,
      [bin, '/cli', 'run', '--input', 'in.json', '--json'],
      { cwd: fake.cwd, encoding: 'utf8' }
    );
    assert.notEqual(cli.status, 0);
    check(JSON.parse(cli.stdout).structuredContent, 'cli');

    // A candidate's call reaches its tab.
    const [first] = mcp.structuredContent.candidates;
    const rerun = await fake.client.callTool({
      name: first.next.tool,
      arguments: first.next.query,
    });
    assert.doesNotMatch(
      JSON.stringify(rerun.structuredContent ?? rerun.content),
      /TARGET_NOT_FOUND/
    );
  } finally {
    await fake.stop();
  }
});
