import test from 'node:test';
import assert from 'node:assert/strict';
import { build } from 'esbuild';
import { cpSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { fixture } from './plan-fixture.mjs';

const root = resolve(import.meta.dirname, '../..');
const work = mkdtempSync(join(tmpdir(), 'chrome-flow-references-'));
cpSync(join(root, 'dist/engine'), join(work, 'engine'), { recursive: true });
await build({
  entryPoints: ['flows/flow-core', 'cdp-checks/plan-validate'].map(name =>
    join(root, 'src/engine', `${name}.mts`)
  ),
  outbase: join(root, 'src/engine'),
  outdir: join(work, 'engine'),
  outExtension: { '.js': '.mjs' },
  bundle: false,
  platform: 'node',
  format: 'esm',
  target: 'node24',
});
const { expandFlow, validateDefinition, validateExpanded } = await import(
  pathToFileURL(join(work, 'engine/flows/flow-core.mjs'))
);
const { run } = await import(
  pathToFileURL(join(work, 'engine/cdp-checks/browser-execute.mjs'))
);
test.after(() => rmSync(work, { recursive: true, force: true }));
const definition = steps => ({
  name: 'references',
  description: 'Retain result identities',
  expects: [],
  params: {
    url: { type: 'string', description: 'Optional initial navigation' },
  },
  plan: { steps },
});
const navigate = { op: 'goto', url: '{{url}}' };

test('omitting a flow step preserves the intended CDP result, even when the old index remains valid', async () =>
  fixture(async ({ cdp, read }) => {
    const flow = definition([
      navigate,
      { op: 'cdp', method: 'DOM.getDocument' },
      { op: 'cdp', method: 'Runtime.getHeapUsage' },
      {
        op: 'cdp',
        method: 'DOM.querySelector',
        params: {
          nodeId: { $step: 2, pointer: '/root/nodeId' },
          selector: 'body',
        },
      },
    ]);
    validateDefinition(flow);
    const { plan } = expandFlow(flow, {});
    validateExpanded(plan, []);
    const intended = 11,
      unrelated = 22;
    let selected;
    cdp.send = async (method, params) => {
      if (method === 'DOM.getDocument') return { root: { nodeId: intended } };
      if (method === 'Runtime.getHeapUsage')
        return { root: { nodeId: unrelated } };
      if (method === 'DOM.querySelector') {
        selected = params.nodeId;
        return { nodeId: selected };
      }
      return {};
    };
    await run(cdp, plan);
    assert.equal(read('browser-result.json').ok, true);
    assert.equal(selected, intended);
  }));

test('rebasing covers nested params, sessions and stream handles while retaining event and literal data', () => {
  const flow = definition([
    navigate,
    {
      op: 'listen',
      id: 'events',
      event: 'Runtime.consoleAPICalled',
      where: { '/$step': 3 },
    },
    {
      op: 'cdp',
      method: 'Target.attachToTarget',
      params: { targetId: 'worker', flatten: true },
    },
    {
      op: 'cdp',
      method: 'Page.printToPDF',
      params: { transferMode: 'ReturnAsStream' },
    },
    {
      op: 'cdp',
      method: 'Runtime.getProperties',
      session: { $step: 3, pointer: '/sessionId' },
      params: {
        nested: [{ $step: 4, pointer: '/stream' }],
        literal: '{"$step":3}',
        event: { $event: 'events', pointer: '/$step' },
      },
    },
    {
      op: 'readStream',
      handle: { $step: 4, pointer: '/stream' },
      session: { $step: 3, pointer: '/sessionId' },
    },
  ]);
  const before = structuredClone(flow);
  const { plan } = expandFlow(flow, {});
  validateExpanded(plan, []);
  assert.deepEqual(plan.steps[3].session, { $step: 2, pointer: '/sessionId' });
  assert.deepEqual(plan.steps[3].params.nested, [
    { $step: 3, pointer: '/stream' },
  ]);
  assert.deepEqual(plan.steps[4].handle, { $step: 3, pointer: '/stream' });
  assert.deepEqual(plan.steps[4].session, { $step: 2, pointer: '/sessionId' });
  assert.deepEqual(plan.steps[0].where, { '/$step': 3 });
  assert.deepEqual(plan.steps[3].params.event, {
    $event: 'events',
    pointer: '/$step',
  });
  assert.equal(plan.steps[3].params.literal, '{"$step":3}');
  assert.deepEqual(flow, before, 'the reusable definition remains immutable');
});

test('references to omitted steps fail explicitly rather than selecting a surviving replacement', () => {
  const flow = definition([
    { op: 'cdp', method: 'Page.navigate', params: { url: '{{url}}' } },
    { op: 'cdp', method: 'Runtime.getHeapUsage' },
    {
      op: 'cdp',
      method: 'DOM.querySelector',
      params: { nodeId: { $step: 1 }, selector: 'body' },
    },
  ]);
  assert.throws(() => expandFlow(flow, {}), /omitted step 1/);
});

test('repeated steps preserve absolute template references and parameterized reference numbers', () => {
  const flow = definition([navigate, { op: 'cdp', method: 'DOM.getDocument' }]);
  flow.params.source = {
    type: 'number',
    required: true,
    description: 'Original source step',
  };
  flow.params.count = {
    type: 'number',
    required: true,
    description: 'Repeat count',
  };
  flow.repeat = {
    param: 'count',
    steps: [
      {
        op: 'cdp',
        method: 'DOM.querySelector',
        params: {
          nodeId: { $step: '{{source}}', pointer: '/root/nodeId' },
          selector: 'body',
        },
      },
    ],
  };
  const { plan } = expandFlow(flow, { source: 2, count: 2 });
  validateExpanded(plan, []);
  assert.equal(plan.steps.length, 3);
  assert.deepEqual(
    plan.steps.slice(1).map(step => step.params.nodeId.$step),
    [1, 1]
  );
  const unchanged = expandFlow(flow, {
    url: 'https://example.com/',
    source: 2,
    count: 2,
  }).plan;
  assert.deepEqual(
    unchanged.steps.slice(2).map(step => step.params.nodeId.$step),
    [2, 2]
  );
});
