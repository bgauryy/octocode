// The Firefox engine's pure parts: the BiDi message layer, key combos, the refusal router, Firefox discovery.
import test from 'node:test';
import { realpathSync } from 'node:fs';
import assert from 'node:assert/strict';
import { chromeSchemaFor } from '../../src/contract/chrome.ts';

const dist = new URL('../../dist/engine/firefox/', import.meta.url);
const { BidiClient, BidiError, decodeMessage } = await import(
  new URL('bidi.mjs', dist)
);
const { keyCombo, typeKeys } = await import(new URL('keys.mjs', dist));
const refusal = await import(new URL('refusal.mjs', dist));
const { findFirefox, FIREFOX_PATH_ENV } = await import(
  new URL('find-firefox.mjs', dist)
);

const fakeSocket = () => {
  const handlers = {};
  return {
    sent: [],
    send(text) {
      this.sent.push(JSON.parse(text));
    },
    close() {
      handlers.close?.forEach(fn => fn());
    },
    addEventListener(type, fn) {
      (handlers[type] ??= []).push(fn);
    },
    deliver(message) {
      handlers.message?.forEach(fn => fn({ data: JSON.stringify(message) }));
    },
  };
};

test('replies resolve the command with the same id, in any order', async () => {
  const socket = fakeSocket();
  const client = new BidiClient(socket);
  const first = client.send('a.one');
  const second = client.send('a.two', { x: 1 });
  assert.equal(socket.sent.length, 2);
  assert.notEqual(socket.sent[0].id, socket.sent[1].id);
  socket.deliver({ type: 'success', id: socket.sent[1].id, result: { n: 2 } });
  socket.deliver({ type: 'success', id: socket.sent[0].id, result: { n: 1 } });
  assert.deepEqual(await first, { n: 1 });
  assert.deepEqual(await second, { n: 2 });
});

test('an error reply rejects with its code; events reach handlers', async () => {
  const socket = fakeSocket();
  const client = new BidiClient(socket);
  const seen = [];
  client.on('log.entryAdded', event => seen.push(event.params));
  const pending = client.send('x.y');
  socket.deliver({ type: 'event', method: 'log.entryAdded', params: { t: 1 } });
  socket.deliver({
    type: 'error',
    id: socket.sent[0].id,
    error: 'no such node',
    message: 'gone',
  });
  await assert.rejects(pending, error => {
    assert.ok(error instanceof BidiError);
    assert.equal(error.code, 'no such node');
    return true;
  });
  assert.deepEqual(seen, [{ t: 1 }]);
});

test('a closed socket and a timeout fail pending and later commands', async () => {
  const socket = fakeSocket();
  const client = new BidiClient(socket);
  const slow = client.send('slow.call', {}, 20);
  await assert.rejects(slow, /timed out/);
  const pending = client.send('open.call');
  client.close();
  await assert.rejects(pending, /closed/);
  await assert.rejects(client.send('after.close'), /closed/);
});

test('decodeMessage ignores what is not a BiDi message', () => {
  assert.equal(decodeMessage('not json'), undefined);
  assert.equal(decodeMessage('{"type":"other"}'), undefined);
  assert.equal(decodeMessage('{"type":"success","id":3}').kind, 'success');
});

test('key combos press modifiers around the key and release in reverse', () => {
  const combo = keyCombo('Control+Shift+A');
  assert.deepEqual(
    combo.map(key => key.type),
    ['keyDown', 'keyDown', 'keyDown', 'keyUp', 'keyUp', 'keyUp']
  );
  assert.equal(combo[2].value, 'A');
  assert.equal(combo[4].value, combo[1].value);
  assert.equal(typeKeys('hi').length, 4);
  assert.throws(() => keyCombo('Hyper+A'), /not a modifier/);
  assert.throws(() => keyCombo('NoSuchKey'), /Unknown key/);
});

test('the refusal router sends every Chrome-only command to one message that lists what works', () => {
  for (const command of ['cdp', 'protocol', 'script', 'proxy']) {
    const message = refusal.refuseCommand(command);
    assert.match(message, /needs Chrome/, command);
    for (const op of refusal.FIREFOX_PLAN_OPS)
      assert.ok(message.includes(op), `${command} lists ${op}`);
  }
  for (const command of refusal.FIREFOX_COMMANDS)
    assert.equal(refusal.refuseCommand(command), undefined);
  for (const command of refusal.BROWSER_COMMANDS)
    assert.ok(
      refusal.FIREFOX_COMMANDS.includes(command) ||
        refusal.refuseCommand(command),
      command
    );
});

test('plans with unsupported ops, actions, fields or plan options are refused before any step', () => {
  const refuse = plan => refusal.refusePlan(plan);
  assert.equal(
    refuse({
      steps: [
        { op: 'goto', url: 'http://x' },
        { op: 'act', action: 'click', selector: 'a' },
      ],
    }),
    undefined
  );
  assert.match(
    refuse({ steps: [{ op: 'cdp', method: 'Page.enable' }] }),
    /step 1 op cdp/
  );
  assert.match(
    refuse({ steps: [{ op: 'listen', id: 'a', event: 'X.y' }] }),
    /needs Chrome/
  );
  assert.match(
    refuse({ steps: [{ op: 'act', action: 'inspect', selector: 'a' }] }),
    /act inspect/
  );
  assert.match(
    refuse({
      steps: [{ op: 'act', action: 'click', selector: 'a', holdMs: 5 }],
    }),
    /holdMs/
  );
  assert.match(
    refuse({ steps: [{ op: 'wait', selector: 'a', frame: { url: 'x' } }] }),
    /frame/
  );
  assert.match(
    refuse({ steps: [{ op: 'wait', loadState: 'networkIdle' }] }),
    /networkIdle/
  );
  assert.equal(
    refuse({
      steps: [{ op: 'goto', url: 'http://x' }],
      observe: { network: true, afterMs: 100 },
      dialog: { accept: true, promptText: 'x' },
    }),
    undefined
  );
  assert.match(
    refuse({
      steps: [{ op: 'goto', url: 'http://x' }],
      observe: { downloads: true },
    }),
    /plan\.observe\.downloads/
  );
  assert.match(
    refuse({
      steps: [{ op: 'goto', url: 'http://x' }],
      routeFromHar: { file: 'a.har' },
    }),
    /acknowledge/
  );
  assert.equal(
    refuse({
      steps: [
        { op: 'act', action: 'upload', selector: 'input', value: 'a' },
        {
          op: 'act',
          action: 'click',
          selector: 'a',
          cache: 'go',
          preview: true,
        },
      ],
    }),
    undefined
  );
});

test('open refuses Chrome-only flags and connections refuse Chrome-only selectors', () => {
  assert.equal(
    refusal.refuseOpenFlags([
      '--browser',
      'firefox',
      '--port',
      '9484',
      '--url',
      'http://x',
      '--headless',
    ]),
    undefined
  );
  assert.equal(
    refusal.refuseOpenFlags(['--headless', 'false', '--no-headless']),
    undefined
  );
  for (const flag of [
    '--attach',
    '--remote',
    '--default-browser',
    '--group',
    '--chrome-flags',
    '--stealth',
  ])
    assert.match(
      refusal.refuseOpenFlags(['--browser', 'firefox', flag, 'x']),
      /Chrome-only/,
      flag
    );
  assert.equal(
    refusal.refuseConnection([
      '--port',
      '9484',
      '--target',
      'abc',
      '--plan',
      '-',
    ]),
    undefined
  );
  assert.equal(
    refusal.refuseConnection(['--group', 'g', '--group-index', '1']),
    undefined
  );
  assert.match(refusal.refuseConnection(['--new-tab', 'x']), /Chrome-only/);
  assert.equal(
    refusal.refuseOpenFlags([
      '--cookies',
      '{}',
      '--emulation',
      '{}',
      '--acknowledge',
    ]),
    undefined
  );
});

test('the open contract refuses Chrome-only fields with browser firefox', () => {
  const open = input => chromeSchemaFor('open').safeParse(input);
  assert.equal(
    open({ browser: 'firefox', port: 9484, url: 'http://x', headless: false })
      .success,
    true
  );
  assert.equal(open({ port: 9484 }).success, true);
  assert.equal(
    open({
      browser: 'firefox',
      port: 9484,
      cookies: { from: { storageState: 's.json' } },
      emulation: { width: 400, userAgent: 'x', timezone: 'Asia/Tokyo' },
      acknowledge: true,
    }).success,
    true
  );
  assert.equal(open({ browser: 'opera' }).success, false);
  for (const extra of [
    { attach: true },
    { defaultBrowser: true },
    { remote: 'wss://x.test', acknowledge: true },
    { group: 'g' },
    { launch: { stealth: true } },
    { noSandbox: true },
  ]) {
    const result = open({ browser: 'firefox', port: 9484, ...extra });
    assert.equal(result.success, false, JSON.stringify(extra));
    assert.match(
      result.error.issues.map(i => i.message).join(' '),
      /Chrome-only/
    );
  }
});

test('a missing Firefox names every place that was looked at', () => {
  const saved = process.env[FIREFOX_PATH_ENV];
  process.env[FIREFOX_PATH_ENV] = '/nonexistent/firefox';
  try {
    assert.throws(
      () => findFirefox(),
      error => {
        assert.ok(error.message.includes(FIREFOX_PATH_ENV));
        assert.match(error.message, /Applications/);
        assert.match(error.message, /PATH/);
        assert.match(error.message, /Program Files/);
        return true;
      }
    );
  } finally {
    if (saved === undefined) delete process.env[FIREFOX_PATH_ENV];
    else process.env[FIREFOX_PATH_ENV] = saved;
  }
});

test('configured Firefox resolves parent segments on macOS and preserves other launcher paths', t => {
  const saved = process.env[FIREFOX_PATH_ENV];
  t.after(() => {
    if (saved === undefined) delete process.env[FIREFOX_PATH_ENV];
    else process.env[FIREFOX_PATH_ENV] = saved;
  });
  process.env[FIREFOX_PATH_ENV] =
    `${import.meta.dirname}/../unit/firefox-bidi.test.mjs`;
  const expected =
    process.platform === 'darwin'
      ? realpathSync.native(import.meta.filename)
      : process.env[FIREFOX_PATH_ENV];
  assert.equal(findFirefox(), expected);
});

test('cache recovery keeps the rest of the step budget after the initial lookup expires', async t => {
  const { performActFull } = await import(new URL('act.mjs', dist));
  const { FfPage } = await import(new URL('page.mjs', dist));
  t.mock.timers.enable({ apis: ['Date'], now: 1000 });
  const deadline = Date.now() + 8000;
  let probes = 0;
  const client = {
    async send(method, params, timeout) {
      if (method === 'browsingContext.locateNodes') {
        assert.equal(++probes, 1, 'initial lookup renewed its time budget');
        assert.ok(timeout < deadline - Date.now());
        t.mock.timers.tick(timeout);
        return { nodes: [] };
      }
      assert.equal(method, 'script.evaluate');
      assert.equal(params.expression, 'location.origin');
      assert.equal(timeout, deadline - Date.now());
      throw new Error('reached cache lookup');
    },
  };
  await assert.rejects(
    performActFull(
      new FfPage(client, 'tab', () => deadline),
      { action: 'click', selector: '#gone', cache: 'sure' },
      undefined,
      { workspace: '.', log() {} }
    ),
    /reached cache lookup/
  );
});
