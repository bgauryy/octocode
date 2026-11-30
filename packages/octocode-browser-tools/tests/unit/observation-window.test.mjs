import test from 'node:test';
import assert from 'node:assert/strict';
import { build } from 'esbuild';
import {
  cpSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { fixture, call } from './plan-fixture.mjs';

const work = mkdtempSync(join(tmpdir(), 'chrome-observation-'));
const root = resolve(import.meta.dirname, '../..');
cpSync(join(root, 'dist/engine'), join(work, 'engine'), { recursive: true });
await build({
  entryPoints: [
    'cdp-checks/browser-execute',
    'flows/data-flows',
    'flows/window-flows',
  ].map(name => join(root, 'src/engine', `${name}.mts`)),
  outbase: join(root, 'src/engine'),
  outdir: join(work, 'engine'),
  outExtension: { '.js': '.mjs' },
  bundle: false,
  platform: 'node',
  format: 'esm',
  target: 'node24',
});
// Exercise observation ownership without a Chrome transport or duplicating the monitor implementation.
writeFileSync(
  join(work, 'engine/cdp-checks/live-har-monitor.mjs'),
  `export const windows = [];
export async function run(cdp, options) {
  windows.push(options.monitorMs);
  await options.onReady();
  console.log('[MONITOR] observing');
  await new Promise(resolve => setTimeout(resolve, options.monitorMs));
}`
);
const { run } = await import(
  pathToFileURL(join(work, 'engine/cdp-checks/browser-execute.mjs'))
);
const { windows } = await import(
  pathToFileURL(join(work, 'engine/cdp-checks/live-har-monitor.mjs'))
);
const { builtinFlows } = await import(
  pathToFileURL(join(work, 'engine/flows/index.mjs'))
);
const { expandFlow } = await import(
  pathToFileURL(join(work, 'engine/flows/flow-core.mjs'))
);
test.after(() => rmSync(work, { recursive: true, force: true }));

async function startWindow(
  t,
  cdp,
  plan,
  marker = '[PROGRESS] BROWSER observing'
) {
  const observing = Promise.withResolvers();
  const logging = t.mock.method(console, 'log', line => {
    if (typeof line === 'string' && line.startsWith(marker))
      observing.resolve();
  });
  let finished = false;
  const completion = run(cdp, plan).then(() => {
    finished = true;
  });
  assert.equal(
    await Promise.race([
      observing.promise.then(() => 'observing'),
      completion.then(() => 'finished'),
    ]),
    'observing',
    'the declared observation window starts before cleanup and result completion'
  );
  return {
    completion,
    finished: () => finished,
    restore: () => logging.mock.restore(),
  };
}

for (const network of [undefined, false])
  test(`afterMs retains listeners after the last step with network=${network}`, async t => {
    t.mock.timers.enable({ apis: ['setTimeout', 'Date'], now: 1000 });
    await fixture(async ({ cdp, emit, read, dir, sent }) => {
      const afterMs = 100;
      const running = await startWindow(t, cdp, {
        observe: { ...(network === undefined ? {} : { network }), afterMs },
        steps: [
          { op: 'listen', id: 'events', event: 'Runtime.consoleAPICalled' },
        ],
      });
      t.mock.timers.tick(afterMs / 2);
      emit('Runtime.consoleAPICalled', { marker: 'during-window' });
      t.mock.timers.tick(afterMs / 2 - 1);
      await new Promise(setImmediate);
      assert.equal(running.finished(), false);
      t.mock.timers.tick(1);
      await running.completion;
      const result = read('browser-result.json');
      assert.equal(result.ok, true);
      assert.deepEqual(result.failedOptionalSteps, []);
      assert.equal(result.elapsedMs, afterMs);
      assert.equal(result.eventCoverage[0].observed, 1);
      const before = readFileSync(join(dir, 'events-events.jsonl'), 'utf8');
      emit('Runtime.consoleAPICalled', { marker: 'after-cleanup' });
      assert.equal(
        readFileSync(join(dir, 'events-events.jsonl'), 'utf8'),
        before
      );
      assert.ok(
        !sent.some(row =>
          ['Runtime.evaluate', 'Network.enable'].includes(row.method)
        )
      );
    });
  });

test('event window flows use the declared duration and succeed when no event arrives', async t => {
  t.mock.timers.enable({ apis: ['setTimeout', 'Date'], now: 1000 });
  for (const name of [
    'service-worker-state',
    'audits-window',
    'animation-timeline',
    'media-events',
  ]) {
    const afterMs = 200;
    const definition = builtinFlows.find(flow => flow.name === name);
    const { plan } = expandFlow(definition, { ms: afterMs });
    assert.deepEqual(plan.observe, { afterMs }, name);
    assert.ok(
      plan.steps.every(step => step.op === 'listen'),
      name
    );
    assert.ok(
      !definition.expects.some(text => /times out by design/.test(text)),
      name
    );
    await fixture(async ({ cdp, read, sent }) => {
      const running = await startWindow(t, cdp, plan);
      t.mock.timers.tick(afterMs);
      await running.completion;
      running.restore();
      const result = read('browser-result.json');
      assert.equal(result.ok, true, name);
      assert.deepEqual(result.failedOptionalSteps, [], name);
      assert.equal(result.elapsedMs, afterMs, name);
      assert.ok(
        result.eventCoverage.every(stream => stream.observed === 0),
        name
      );
      const domains = new Set(plan.steps.map(step => step.event.split('.')[0]));
      for (const domain of domains)
        assert.equal(
          sent.filter(row => row.method === `${domain}.enable`).length,
          1,
          name
        );
    });
  }
});

test('network observation keeps one window owned by the existing monitor', async t => {
  t.mock.timers.enable({ apis: ['setTimeout', 'Date'], now: 1000 });
  await fixture(async ({ cdp, read }) => {
    const afterMs = 100;
    const previous = windows.length;
    const running = await startWindow(
      t,
      cdp,
      {
        observe: { network: true, afterMs },
        steps: [call('Runtime.enable')],
      },
      '[MONITOR] observing'
    );
    assert.deepEqual(windows.slice(previous), [afterMs]);
    t.mock.timers.tick(afterMs);
    await new Promise(setImmediate);
    assert.equal(running.finished(), true, 'no second host window is added');
    await running.completion;
    assert.equal(read('browser-result.json').elapsedMs, afterMs);
  });
});
