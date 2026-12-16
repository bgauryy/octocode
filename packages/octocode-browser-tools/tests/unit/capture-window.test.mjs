// Chrome keeps a page's console calls, exceptions and browser log entries and replays them, stamped
// with the time they happened, when a session enables Runtime or Log. A capture on a reused tab must
// count only what happened in its own window and list the replayed entries apart.
import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { run as monitor } from '../../dist/engine/cdp-checks/live-har-monitor.mjs';
import { run as consoleLog } from '../../dist/engine/cdp-checks/console-log-check.mjs';

const PAGE = 'http://fixture.test/';
// The earlier load ended well before this capture: any time before the window start will do.
const EARLIER_MS = 60_000;

const consoleCall = (text, timestamp) => [
  'Runtime.consoleAPICalled',
  {
    type: 'error',
    args: [{ type: 'string', value: text }],
    executionContextId: 1,
    timestamp,
  },
];
const exception = (text, timestamp) => [
  'Runtime.exceptionThrown',
  {
    timestamp,
    exceptionDetails: { text: 'Uncaught', exception: { description: text } },
  },
];
const logEntry = (text, timestamp) => [
  'Log.entryAdded',
  { entry: { source: 'network', level: 'error', text, timestamp, url: PAGE } },
];

/** What the earlier load left in Chrome's buffers, by the domain whose enable replays it. */
const earlier = stamp => ({
  Runtime: [
    consoleCall('earlier console error', stamp),
    exception('Error: earlier exception', stamp),
  ],
  Log: [logEntry('earlier: Failed to load resource (404)', stamp)],
});
/** What this capture's own load logs. */
const live = stamp => [
  consoleCall('live console error', stamp),
  exception('Error: live exception', stamp),
  logEntry('live: Failed to load resource (404)', stamp),
];
const LIVE_TEXT = /\blive\b/;
const EARLIER_TEXT = /\bearlier\b/;

/** A reused tab: each enable replays its domain's buffer before it answers; navigate logs the live load. */
function reusedTab(outputDir) {
  const handlers = new Map();
  const emit = (event, params) => {
    for (const fn of handlers.get(event) ?? []) fn(params, {});
  };
  const buffered = earlier(Date.now() - EARLIER_MS);
  return {
    outputDir,
    targetInfo: { url: PAGE },
    on: (event, fn) => {
      if (!handlers.has(event)) handlers.set(event, new Set());
      handlers.get(event).add(fn);
    },
    off: (event, fn) => handlers.get(event)?.delete(fn),
    async send(method) {
      const domain = method.endsWith('.enable') ? method.split('.')[0] : null;
      for (const [event, params] of buffered[domain] ?? []) emit(event, params);
      if (method === 'Page.navigate') {
        setTimeout(() => {
          for (const [event, params] of live(Date.now())) emit(event, params);
          emit('Page.loadEventFired', {});
        });
        return { frameId: 'main' };
      }
      return {};
    },
  };
}

function capture(t) {
  const lines = [];
  const keep = chunk => lines.push(...String(chunk).split('\n'));
  t.mock.method(console, 'log', (...args) => keep(args.join(' ')));
  // The test runner reports through stdout too: record the check's lines and pass every write on.
  const write = process.stdout.write;
  t.mock.method(process.stdout, 'write', function (chunk, ...rest) {
    keep(chunk);
    return write.call(this, chunk, ...rest);
  });
  const dir = mkdtempSync(join(tmpdir(), 'octo-capture-window-'));
  t.after(() => {
    t.mock.restoreAll();
    rmSync(dir, { recursive: true, force: true });
  });
  return { dir, lines };
}

const pageEntries = events =>
  events.filter(e => ['console', 'log', 'exception'].includes(e.kind));

test('the live monitor counts only its own window and lists replayed entries apart', async t => {
  const { dir, lines } = capture(t);
  const observed = await monitor(reusedTab(dir), {
    url: PAGE,
    monitorMs: 5000,
    waitUntil: 'load',
  });
  const entries = pageEntries(observed.events);
  const inWindow = entries.filter(e => !e.beforeWindow);
  const apart = entries.filter(e => e.beforeWindow === true);
  const replayed = Object.values(earlier(0)).flat().length;

  // Every entry is kept as evidence; each is either this window's or marked as earlier.
  assert.equal(inWindow.length, live(0).length);
  assert.equal(apart.length, replayed);
  assert.ok(inWindow.every(e => LIVE_TEXT.test(String(e.message))));
  assert.ok(apart.every(e => EARLIER_TEXT.test(String(e.message))));

  const { counts } = observed.summary;
  assert.equal(
    counts.consoleErrors,
    inWindow.filter(e => e.kind === 'console' && e.type === 'error').length
  );
  assert.equal(
    counts.exceptions,
    inWindow.filter(e => e.kind === 'exception').length
  );
  assert.equal(counts.beforeWindow, apart.length);

  const saved = readFileSync(observed.eventsPath, 'utf8')
    .trim()
    .split('\n')
    .map(line => JSON.parse(line));
  assert.equal(
    pageEntries(saved).filter(e => e.beforeWindow === true).length,
    apart.length
  );

  const findings = lines.filter(line =>
    /^\[FINDING\] (CONSOLE_ERROR|UNCAUGHT_EXCEPTION) /.test(line)
  );
  assert.ok(findings.length > 0, lines.join('\n'));
  assert.ok(
    findings.every(line => !EARLIER_TEXT.test(line)),
    findings.join('\n')
  );
});

test('console-log counts only its own window and keeps replayed entries apart in console.jsonl', async t => {
  const { dir, lines } = capture(t);
  const env = { CONSOLE_MS: '50', CONSOLE_URL: PAGE };
  for (const [name, value] of Object.entries(env)) {
    const prior = process.env[name];
    process.env[name] = value;
    t.after(() => {
      if (prior === undefined) delete process.env[name];
      else process.env[name] = prior;
    });
  }
  await consoleLog(reusedTab(dir));

  const rows = readFileSync(join(dir, 'console.jsonl'), 'utf8')
    .trim()
    .split('\n')
    .map(line => JSON.parse(line));
  const inWindow = rows.filter(row => !row.beforeWindow);
  const apart = rows.filter(row => row.beforeWindow === true);
  assert.equal(inWindow.length, live(0).length);
  assert.equal(apart.length, Object.values(earlier(0)).flat().length);
  assert.ok(inWindow.every(row => LIVE_TEXT.test(row.text)));

  const metric = lines.find(line => line.startsWith('[METRIC] CONSOLE '));
  assert.ok(metric, lines.join('\n'));
  assert.equal(Number(metric.match(/ events=(\d+)/)?.[1]), inWindow.length);
  assert.equal(
    Number(metric.match(/ error=(\d+)/)?.[1]),
    inWindow.filter(row => row.level === 'error').length
  );
  assert.equal(
    Number(metric.match(/ beforeWindow=(\d+)/)?.[1]),
    apart.length,
    metric
  );
  const shown = lines.filter(line => line.startsWith('[CONSOLE] error '));
  assert.ok(
    shown.every(line => !EARLIER_TEXT.test(line)),
    shown.join('\n')
  );
});
