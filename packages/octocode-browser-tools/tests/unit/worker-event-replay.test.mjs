import test from 'node:test';
import assert from 'node:assert/strict';
import { build } from 'esbuild';
import { cpSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { fixture, call } from './plan-fixture.mjs';

const work = mkdtempSync(join(tmpdir(), 'chrome-worker-replay-'));
const root = resolve(import.meta.dirname, '../..');
cpSync(join(root, 'dist/engine'), join(work, 'engine'), { recursive: true });
await build({
  entryPoints: ['browser-execute', 'plan-protocol-ops'].map(name =>
    join(root, 'src/engine/cdp-checks', `${name}.mts`)
  ),
  outdir: join(work, 'engine/cdp-checks'),
  outExtension: { '.js': '.mjs' },
  bundle: false,
  platform: 'node',
  format: 'esm',
  target: 'node24',
});
await build({
  entryPoints: [
    join(root, 'src/engine/cdp-runner-targets.mts'),
    join(root, 'src/engine/flows/data-flows.mts'),
  ],
  outbase: join(root, 'src/engine'),
  outdir: join(work, 'engine'),
  outExtension: { '.js': '.mjs' },
  bundle: false,
  platform: 'node',
  format: 'esm',
  target: 'node24',
});
const { run } = await import(
  pathToFileURL(join(work, 'engine/cdp-checks/browser-execute.mjs'))
);
const { selectTarget } = await import(
  pathToFileURL(join(work, 'engine/cdp-runner-targets.mjs'))
);
const { builtinFlows } = await import(
  pathToFileURL(join(work, 'engine/flows/index.mjs'))
);
const { expandFlow } = await import(
  pathToFileURL(join(work, 'engine/flows/flow-core.mjs'))
);
test.after(() => rmSync(work, { recursive: true, force: true }));

test('consecutive worker listeners receive synchronous registration, version and error replay exactly once', async () =>
  fixture(async ({ cdp, emit, read, dir, sent }) => {
    const events = [
      'workerRegistrationUpdated',
      'workerVersionUpdated',
      'workerErrorReported',
    ];
    cdp.send = async (method, params, sessionId) => {
      sent.push({ method, params, sessionId });
      if (method === 'ServiceWorker.enable')
        for (const event of events)
          emit(`ServiceWorker.${event}`, { marker: event });
      return {};
    };
    await run(cdp, {
      steps: events.map((event, index) => ({
        op: 'listen',
        id: `worker${index}`,
        event: `ServiceWorker.${event}`,
      })),
    });
    const result = read('browser-result.json');
    assert.equal(result.ok, true);
    assert.deepEqual(
      result.eventCoverage.map(row => row.observed),
      events.map(() => 1)
    );
    assert.equal(
      sent.filter(row => row.method === 'ServiceWorker.enable').length,
      1
    );
    const journal = readFileSync(join(dir, 'browser-steps.jsonl'), 'utf8')
      .trim()
      .split('\n')
      .map(JSON.parse);
    for (const [index] of events.entries()) {
      const entries = journal.filter(row => row.index === index + 1);
      assert.equal(entries.filter(row => row.status === 'complete').length, 1);
      const installed = entries.find(row => row.status === 'pending');
      assert.equal(installed.finishedAt, undefined);
      assert.equal(installed.enabled, undefined);
    }
    for (const [index, event] of events.entries()) {
      const rows = readFileSync(
        join(dir, `events-worker${index}.jsonl`),
        'utf8'
      )
        .trim()
        .split('\n')
        .map(JSON.parse);
      assert.deepEqual(
        rows.map(row => row.params.marker),
        [event]
      );
    }
  }));

test('automatic enable completes before the action after a listen group', async () =>
  fixture(async ({ cdp, emit, read, sent }) => {
    cdp.send = async (method, params, sessionId) => {
      sent.push({ method, params, sessionId });
      if (method === 'Runtime.enable')
        emit('Runtime.consoleAPICalled', { type: 'log', phase: 'replay' });
      if (method === 'Runtime.evaluate')
        emit('Runtime.consoleAPICalled', { type: 'log', phase: 'action' });
      return { result: { value: true } };
    };
    await run(cdp, {
      steps: [
        { op: 'listen', id: 'log', event: 'Runtime.consoleAPICalled' },
        call('Runtime.evaluate', { expression: 'console.log("action")' }),
        { op: 'waitEvent', listener: 'log', count: 2 },
      ],
    });
    const result = read('browser-result.json');
    assert.equal(result.ok, true);
    assert.equal(result.eventCoverage[0].observed, 2);
    assert.ok(
      sent.findIndex(row => row.method === 'Runtime.enable') <
        sent.findIndex(row => row.method === 'Runtime.evaluate')
    );
  }));

test('an unavailable event domain is disclosed on its subscription and all listeners are cleaned up', async () =>
  fixture(async ({ cdp, read }) => {
    let active = 0;
    const on = cdp.on.bind(cdp),
      off = cdp.off.bind(cdp);
    cdp.on = (...args) => {
      active++;
      return on(...args);
    };
    cdp.off = (...args) => {
      active--;
      return off(...args);
    };
    cdp.send = async method => {
      if (method === 'ServiceWorker.enable')
        throw Error('worker domain unavailable');
      return {};
    };
    await run(cdp, {
      steps: [
        {
          op: 'listen',
          id: 'workers',
          event: 'ServiceWorker.workerVersionUpdated',
        },
      ],
    });
    const result = read('browser-result.json');
    assert.match(result.steps[0].note, /worker domain unavailable/);
    assert.equal(result.eventCoverage[0].observed, 0);
    assert.equal(active, 0);
  }));

test('the service-worker-state flow enables once after all replay subscriptions exist', async () =>
  fixture(async ({ cdp, emit, read, sent }) => {
    cdp.send = async (method, params, sessionId) => {
      sent.push({ method, params, sessionId });
      if (method === 'ServiceWorker.enable') {
        emit('ServiceWorker.workerRegistrationUpdated', {
          registrations: [{ registrationId: 'registration' }],
        });
        emit('ServiceWorker.workerVersionUpdated', {
          versions: [{ versionId: 'version' }],
        });
      }
      return {};
    };
    const definition = builtinFlows.find(
      flow => flow.name === 'service-worker-state'
    );
    const { plan } = expandFlow(definition, { ms: 1 });
    await run(cdp, plan);
    const result = read('browser-result.json');
    assert.equal(result.ok, true);
    assert.equal(
      sent.filter(row => row.method === 'ServiceWorker.enable').length,
      1
    );
    assert.deepEqual(
      result.eventCoverage.map(row => row.observed),
      [1, 1, 0]
    );
  }));

test('a URL picks a page over a worker; a worker is chosen by URL when no page matches; same-type ambiguity is refused', async () => {
  const worker = {
    id: 'worker',
    type: 'service_worker',
    url: 'https://site.test/worker.js',
    title: 'worker',
    webSocketDebuggerUrl: 'ws://worker',
  };
  const page = {
    ...worker,
    id: 'page',
    type: 'page',
    webSocketDebuggerUrl: 'ws://page',
  };
  const endpoint = targets => ({
    targets: async () => targets,
    activate: async () => {},
  });
  const options = { targetUrl: 'worker.js', strict: true };
  const select = (targets, extra = {}) =>
    selectTarget(endpoint(targets), { ...options, ...extra }, () => {});
  // No page matches the URL: the URL alone reaches the worker.
  assert.equal((await select([worker])).targetInfo?.id, worker.id);
  // A page and a worker share the URL: the page wins, in either order.
  for (const targets of [
    [worker, page],
    [page, worker],
  ])
    assert.equal((await select(targets)).targetInfo.id, page.id);
  // --target-type names the worker.
  assert.equal(
    (await select([worker, page], { targetType: 'service_worker' })).targetInfo
      .id,
    worker.id
  );
  // Two targets of the chosen type still match: the selection refuses.
  const twin = (base, id) => ({
    ...base,
    id,
    webSocketDebuggerUrl: `ws://${id}`,
  });
  await assert.rejects(
    select([worker, page, twin(page, 'page-2')]),
    /Ambiguous target/
  );
  await assert.rejects(
    select([worker, twin(worker, 'worker-2'), page], {
      targetType: 'service_worker',
    }),
    /Ambiguous target/
  );
  await assert.rejects(
    select([worker, twin(worker, 'worker-2')]),
    /Ambiguous target/
  );
  assert.equal(
    (await selectTarget(endpoint([worker, page]), { strict: true }, () => {}))
      .targetInfo.id,
    page.id,
    'implicit selection still selects the page'
  );
});

test('a stopped listen group never journals an unactivated subscription as complete', async () =>
  fixture(async ({ cdp, read, dir, sent }) => {
    const on = cdp.on.bind(cdp);
    cdp.on = (event, handler) => {
      if (event === 'ServiceWorker.workerVersionUpdated')
        throw Error('subscription setup failed');
      on(event, handler);
    };
    await run(cdp, {
      steps: [
        {
          op: 'listen',
          id: 'registrations',
          event: 'ServiceWorker.workerRegistrationUpdated',
        },
        {
          op: 'listen',
          id: 'versions',
          event: 'ServiceWorker.workerVersionUpdated',
        },
      ],
    });
    const result = read('browser-result.json');
    assert.equal(result.ok, false);
    assert.equal(result.steps[0].status, 'incomplete');
    assert.equal(result.steps[0].enabled, undefined);
    assert.equal(
      sent.filter(row => row.method === 'ServiceWorker.enable').length,
      0
    );
    const journal = readFileSync(join(dir, 'browser-steps.jsonl'), 'utf8')
      .trim()
      .split('\n')
      .map(JSON.parse);
    assert.ok(
      !journal.some(row => row.index === 1 && row.status === 'complete')
    );
  }));

test('listener installation consumes its original deadline instead of receiving a second budget', async t => {
  t.mock.timers.enable({ apis: ['Date'], now: 1000 });
  await fixture(async ({ cdp, read, sent }) => {
    const on = cdp.on.bind(cdp),
      timeoutMs = 5;
    cdp.on = (...args) => {
      on(...args);
      t.mock.timers.tick(timeoutMs + 1);
    };
    await run(cdp, {
      steps: [
        {
          op: 'listen',
          id: 'versions',
          event: 'ServiceWorker.workerVersionUpdated',
          timeoutMs,
        },
      ],
    });
    const result = read('browser-result.json');
    assert.match(result.steps[0].note, /step deadline exceeded/);
    assert.equal(
      sent.filter(row => row.method === 'ServiceWorker.enable').length,
      0
    );
  });
});
