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

const work = mkdtempSync(join(tmpdir(), 'chrome-domain-setup-'));
const root = resolve(import.meta.dirname, '../..');
const engine = join(work, 'engine');
cpSync(join(root, 'dist/engine'), engine, { recursive: true });
await build({
  entryPoints: [
    join(root, 'src/engine/cdp-scope.mts'),
    ...['browser-execute', 'plan-protocol-ops'].map(name =>
      join(root, 'src/engine/cdp-checks', `${name}.mts`)
    ),
  ],
  outbase: join(root, 'src/engine'),
  outdir: engine,
  outExtension: { '.js': '.mjs' },
  bundle: false,
  platform: 'node',
  format: 'esm',
  target: 'node24',
});
const schema = {
  domains: [
    {
      domain: 'PerformanceTimeline',
      commands: [
        { name: 'enable', parameters: [{ name: 'eventTypes', type: 'array' }] },
      ],
    },
  ],
};
writeFileSync(
  join(engine, 'cdp-schema.mjs'),
  `export * from ${JSON.stringify(pathToFileURL(join(root, 'dist/engine/cdp-schema.mjs')).href)};
  export async function trySchema(){ return { schema: ${JSON.stringify(schema)} }; }`
);
const { run } = await import(
  pathToFileURL(join(engine, 'cdp-checks/browser-execute.mjs'))
);
const { enableListener, protocolOps } = await import(
  pathToFileURL(join(engine, 'cdp-checks/plan-protocol-ops.mjs'))
);
test.after(() => rmSync(work, { recursive: true, force: true }));

test('a required-parameter setup note permits explicit configuration and replay on the same session', async () =>
  fixture(async ({ cdp, emit, read, dir, sent }) => {
    let active = 0;
    const on = cdp.on.bind(cdp),
      off = cdp.off.bind(cdp);
    cdp.on = (...args) => {
      active++;
      on(...args);
    };
    cdp.off = (...args) => {
      active--;
      off(...args);
    };
    cdp.send = async (method, params, sessionId) => {
      sent.push({ method, params, sessionId });
      if (method === 'PerformanceTimeline.enable') {
        emit(
          'PerformanceTimeline.timelineEventAdded',
          { source: 'unrelated' },
          { sessionId: 'other' }
        );
        emit(
          'PerformanceTimeline.timelineEventAdded',
          { source: 'selected' },
          { sessionId }
        );
      }
      return {};
    };
    const session = 'child-session';
    const params = { eventTypes: ['layout-shift'] };
    await run(cdp, {
      steps: [
        {
          op: 'listen',
          id: 'timeline',
          event: 'PerformanceTimeline.timelineEventAdded',
          session,
        },
        call('PerformanceTimeline.enable', params, { session }),
        { op: 'waitEvent', listener: 'timeline' },
      ],
    });
    const result = read('browser-result.json');
    assert.equal(result.ok, true);
    assert.match(
      result.steps[0].note,
      /PerformanceTimeline\.enable.*eventTypes/
    );
    assert.equal(result.steps[2].note, undefined);
    assert.equal(result.eventCoverage[0].observed, 1);
    assert.deepEqual(sent, [
      { method: 'PerformanceTimeline.enable', params, sessionId: session },
    ]);
    const events = readFileSync(join(dir, 'events-timeline.jsonl'), 'utf8')
      .trim()
      .split('\n')
      .map(JSON.parse);
    assert.deepEqual(
      events.map(row => [row.params.source, row.sessionId]),
      [['selected', session]]
    );
    assert.equal(
      active,
      0,
      'all subscription wrappers are removed after the setup warning and replay'
    );
  }));

test('waitEvent preserves an unresolved setup diagnostic without repeating its warning', async () => {
  const logs = [];
  const target = {
    targetInfo: { type: 'browser' },
    send: async () => {
      throw Error('no command should be sent');
    },
  };
  const stream = {
    target,
    event: 'PerformanceTimeline.timelineEventAdded',
    matched: 0,
  };
  const state = {
    plan: {},
    cdp: target,
    streams: new Map([['timeline', stream]]),
    log: line => logs.push(line),
  };
  const activation = {};
  await enableListener(state, { stream, row: activation });
  const row = {};
  await assert.rejects(
    protocolOps.waitEvent(state, {
      step: { listener: 'timeline' },
      timeout: 0,
      row,
    }),
    /Event condition timed out.*PerformanceTimeline\.enable.*eventTypes/
  );
  assert.equal(row.note, activation.note);
  assert.equal(logs.length, 1, 'unchanged activation warning is reported once');
});
