// B16: a page-targeted command picks a tab. A service worker of that page shares its URL and is
// chosen only by type; Chrome's own pages (chrome://newtab) are not a task tab while a web page is
// open. A selection that stays ambiguous lists every candidate, and the typed tools turn each into
// the executable call that repeats the request on that tab.
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { mkdtempSync, realpathSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { freePortText as freePort } from '../fixtures/free-port.mjs';

const skill = join(import.meta.dirname, '../..');
const { selectTarget } = await import(
  join(skill, 'dist/engine/cdp-runner-targets.mjs')
);
const { targetCandidates } = await import(
  join(skill, 'dist/engine/cdp-runner-session.mjs')
);

const row = (id, type, url) => ({
  id,
  type,
  url,
  title: id,
  webSocketDebuggerUrl: `ws://127.0.0.1/devtools/${type}/${id}`,
});
const endpoint = targets => ({
  targets: async () => targets,
  activate: async () => {},
  version: async () => ({
    Browser: 'FakeChrome/1.0',
    webSocketDebuggerUrl: 'ws://127.0.0.1/devtools/browser/fake',
  }),
});
const quiet = () => {};
const strict = { strict: true };
/** The thrown ambiguity: its coded line and the candidate rows it lists. */
const ambiguity = async (targets, selection) => {
  const error = await selectTarget(endpoint(targets), selection, quiet).then(
    () => assert.fail('the selection was not ambiguous'),
    thrown => thrown
  );
  return {
    text: error.message,
    candidates: targetCandidates(error.message),
  };
};

const site = 'http://127.0.0.1:4173';
const app = row('app', 'page', `${site}/`);
const worker = row('sw', 'service_worker', `${site}/sw.js`);
const newTab = row('ntp', 'page', 'chrome://newtab/');

test('a URL selector picks the page, not the service worker that shares its origin', async () => {
  const chosen = await selectTarget(
    endpoint([worker, app]),
    { ...strict, targetUrl: '127.0.0.1:4173' },
    quiet
  );
  assert.equal(chosen.targetInfo.id, app.id);
  // The worker is still selectable when asked for by type.
  const byType = await selectTarget(
    endpoint([worker, app]),
    { ...strict, targetUrl: '127.0.0.1:4173', targetType: 'service_worker' },
    quiet
  );
  assert.equal(byType.targetInfo.id, worker.id);
  // With no page at that URL, the URL alone still reaches the worker.
  const alone = await selectTarget(
    endpoint([worker, newTab]),
    { ...strict, targetUrl: 'sw.js' },
    quiet
  );
  assert.equal(alone.targetInfo.id, worker.id);
});

test('Chrome’s own pages do not compete with the one web page; alone they are still chosen', async () => {
  for (const order of [
    [newTab, app],
    [app, newTab],
  ]) {
    const chosen = await selectTarget(endpoint(order), strict, quiet);
    assert.equal(chosen.targetInfo.id, app.id);
  }
  const only = await selectTarget(endpoint([newTab, worker]), strict, quiet);
  assert.equal(only.targetInfo.id, newTab.id);
  // A raw cdp call without a page selector attaches the one web page, not the browser.
  const fallback = await selectTarget(
    endpoint([newTab, app]),
    { ...strict, browserFallback: true },
    quiet
  );
  assert.equal(fallback.targetInfo.id, app.id);
});

test('a remaining ambiguity names every candidate page, query stripped', async () => {
  const tabs = [
    row('one', 'page', `${site}/a?token=SECRET`),
    row('two', 'page', `${site}/b`),
    worker,
    newTab,
  ];
  for (const selection of [strict, { ...strict, targetUrl: site }]) {
    const { text, candidates } = await ambiguity(tabs, selection);
    assert.match(text, /^\[ERROR\] TARGET_AMBIGUOUS Ambiguous target: 2 /);
    assert.deepEqual(
      candidates.map(c => c.id),
      ['one', 'two']
    );
    assert.ok(candidates.every(c => c.type === 'page'));
    assert.doesNotMatch(text, /SECRET/);
    // Output after a tab was selected (a script's own stderr) adds no candidate.
    assert.deepEqual(
      targetCandidates(
        `[CDP_RUNNER] Using port 9222, target one ${site}/a\n${text}`
      ),
      []
    );
  }
});

/** An approved fake browser (open attach + acknowledge) with the given tab URLs, and an MCP client on it. */
async function approvedFake(urls) {
  const cwd = realpathSync(mkdtempSync(join(tmpdir(), 'octo-b16-')));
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
    args: [join(skill, 'bin/octocode-browser-tools.mjs')],
    cwd,
  });
  const opened = await client.callTool({
    name: 'open',
    arguments: { port: Number(port), attach: true, acknowledge: true },
  });
  assert.notEqual(opened.isError, true, JSON.stringify(opened.content));
  return {
    port,
    client,
    log: async () => (await fetch(`${base}/__log`)).json(),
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

test('typed run: an ambiguous tab selection returns one executable call per candidate', async () => {
  const fake = await approvedFake([
    'http://example.test/a',
    'http://example.test/b',
  ]);
  try {
    const input = {
      connection: { port: Number(fake.port), targetUrl: 'example.test' },
      plan: { steps: [{ op: 'evaluate', expression: '1' }] },
    };
    const reply = await fake.client.callTool({ name: 'run', arguments: input });
    assert.equal(reply.isError, true);
    const { candidates, summary } = reply.structuredContent;
    assert.match(summary, /TARGET_AMBIGUOUS/);
    const ids = (await fake.tabs()).map(tab => tab.id).sort();
    assert.deepEqual(candidates.map(c => c.id).sort(), ids);
    for (const candidate of candidates) {
      assert.equal(candidate.next.tool, 'run');
      assert.deepEqual(candidate.next.query, {
        ...input,
        connection: { port: Number(fake.port), target: candidate.id },
      });
    }
    // The call a candidate names reaches that tab and no other.
    const chosen = candidates[1];
    const before = (await fake.log()).length;
    const rerun = await fake.client.callTool({
      name: chosen.next.tool,
      arguments: chosen.next.query,
    });
    assert.doesNotMatch(
      JSON.stringify(rerun.structuredContent ?? rerun.content),
      /TARGET_AMBIGUOUS/
    );
    const touched = new Set(
      (await fake.log())
        .slice(before)
        .filter(entry => entry.kind === 'cdp')
        .map(entry => entry.tab)
    );
    assert.deepEqual([...touched], [chosen.id]);
  } finally {
    await fake.stop();
  }
});
