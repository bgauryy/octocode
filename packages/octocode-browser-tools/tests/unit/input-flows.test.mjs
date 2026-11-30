import test from 'node:test';
import assert from 'node:assert/strict';
import { runInNewContext } from 'node:vm';
import { builtinFlows } from '../../dist/engine/flows/index.mjs';
import {
  resolveParams,
  expandFlow,
  sampleParams,
  validateDefinition,
} from '../../dist/engine/flows/flow-core.mjs';
import { run } from '../../dist/engine/cdp-checks/browser-execute.mjs';
import { fixture } from './plan-fixture.mjs';

const names = [
  'pointer-click',
  'wheel',
  'touch-tap',
  'touch-scroll',
  'touch-pinch',
  'ime-input',
  'drop-file',
  'select-options',
];
function definition(name) {
  const found = builtinFlows.find(flow => flow.name === name);
  assert.ok(found, `${name} is available through the public flow registry`);
  return found;
}
function expand(name, params) {
  const def = definition(name);
  return expandFlow(def, resolveParams(def, params).values).plan;
}
const point = { x: 137.5, y: 62.25, acknowledge: true };
const snapshotReply = (method, params) => {
  if (method === 'Runtime.evaluate')
    return {
      result: {
        value:
          params.expression === 'document.title'
            ? 'Input result'
            : { ready: 'complete', content: true },
      },
    };
  if (method === 'Accessibility.getFullAXTree')
    return {
      nodes: [
        {
          nodeId: 'root',
          role: { value: 'RootWebArea' },
          childIds: ['status'],
        },
        {
          nodeId: 'status',
          role: { value: 'heading' },
          name: { value: 'Observed application state' },
          backendDOMNodeId: 22,
        },
      ],
    };
  if (method === 'DOMSnapshot.captureSnapshot')
    return { documents: [], strings: [] };
  return {};
};
const inputFixture = fn =>
  fixture(async context => {
    context.cdp.send = async (method, params) => {
      context.sent.push({ method, params });
      return snapshotReply(method, params);
    };
    return fn(context);
  });

test('advanced input flows validate through the public plan contract without injected expressions', () => {
  for (const name of names) {
    const def = definition(name);
    validateDefinition(def);
    const plan = expand(name, sampleParams(def));
    assert.equal(def.area, 'input');
    assert.equal(def.sensitive, true);
    assert.equal(def.params.acknowledge.required, true);
    assert.ok(
      !plan.steps.some(
        step => step.op === 'evaluate' || step.method === 'Runtime.evaluate'
      )
    );
    assert.ok(!JSON.stringify(plan).includes('__octoTarget'));
    if (name !== 'select-options')
      assert.ok(
        !plan.steps.some(step => step.method === 'Runtime.callFunctionOn')
      );
    assert.throws(
      () => resolveParams(def, { ...sampleParams(def), acknowledge: false }),
      /acknowledge/
    );
  }
});

test('pointer click forwards the observed point, button and modifier mask through native press and release', async () => {
  for (const button of ['left', 'right', 'middle']) {
    await inputFixture(async ({ cdp, sent, read }) => {
      await run(
        cdp,
        expand('pointer-click', { ...point, button, modifiers: 10 })
      );
      assert.equal(read('browser-result.json').ok, true);
      const events = sent
        .filter(row => row.method === 'Input.dispatchMouseEvent')
        .map(row => row.params);
      assert.deepEqual(
        events.map(event => event.type),
        ['mouseMoved', 'mousePressed', 'mouseReleased']
      );
      for (const event of events) {
        assert.equal(event.x, point.x);
        assert.equal(event.y, point.y);
        assert.equal(event.modifiers, 10);
      }
      for (const event of events.slice(1)) {
        assert.equal(event.button, button);
        assert.equal(event.clickCount, 1);
      }
      assert.equal(events[0].button, 'none');
      assert.equal(events[0].buttons, 0);
      assert.equal(events[2].buttons, 0);
    });
  }
});

test('wheel forwards both signed axes exactly; invalid coordinates and modifier masks are refused', async () => {
  await inputFixture(async ({ cdp, sent, read }) => {
    await run(
      cdp,
      expand('wheel', { ...point, deltaX: -217.125, deltaY: 4096.5 })
    );
    assert.equal(read('browser-result.json').ok, true);
    const wheel = sent.find(row => row.params?.type === 'mouseWheel');
    assert.equal(wheel.params.deltaX, -217.125);
    assert.equal(wheel.params.deltaY, 4096.5);
    assert.equal(wheel.params.x, point.x);
    assert.equal(wheel.params.y, point.y);
  });
  for (const value of [NaN, Infinity, -Infinity])
    assert.throws(() => expand('wheel', { ...point, deltaX: value }), /finite/);
  assert.throws(
    () => expand('pointer-click', { ...point, button: 'unknown' }),
    /one of/
  );
  assert.throws(
    () => expand('pointer-click', { ...point, modifiers: 16 }),
    /at most/
  );
  assert.throws(() => expand('pointer-click', { ...point, x: -1 }), /at least/);
});

test('touch flows use native gesture commands with touch source and observed coordinates', async () => {
  for (const [name, method, params] of [
    ['touch-tap', 'Input.synthesizeTapGesture', { duration: 25 }],
    [
      'touch-scroll',
      'Input.synthesizeScrollGesture',
      { xDistance: -120, yDistance: 350 },
    ],
    ['touch-pinch', 'Input.synthesizePinchGesture', { scaleFactor: 1.75 }],
  ]) {
    await inputFixture(async ({ cdp, sent, read }) => {
      await run(cdp, expand(name, { ...point, ...params }));
      assert.equal(read('browser-result.json').ok, true);
      const gesture = sent.find(row => row.method === method);
      assert.ok(gesture);
      assert.equal(gesture.params.gestureSourceType, 'touch');
      assert.equal(gesture.params.x, point.x);
      assert.equal(gesture.params.y, point.y);
      for (const [key, value] of Object.entries(params))
        assert.equal(gesture.params[key], value);
    });
  }
});

test('IME focuses through act before native composition and commit, passing text as data', () => {
  const text = '漢字\\\"\n${notCode}';
  const steps = expand('ime-input', {
    selector: '#editor',
    text,
    acknowledge: true,
  }).steps;
  assert.deepEqual(steps[0], {
    op: 'act',
    action: 'focus',
    selector: '#editor',
  });
  assert.equal(steps[1].method, 'Input.imeSetComposition');
  assert.equal(steps[1].params.text, text);
  assert.equal(steps[2].method, 'Input.insertText');
  assert.deepEqual(steps[2].params, { text });
});

test('file drop sends the full native drag lifecycle and one literal path', async () => {
  await inputFixture(async ({ cdp, sent, read }) => {
    const file = '/workspace/upload name "quoted".txt';
    await run(cdp, expand('drop-file', { ...point, file }));
    assert.equal(read('browser-result.json').ok, true);
    const drag = sent.filter(row => row.method === 'Input.dispatchDragEvent');
    assert.deepEqual(
      drag.map(row => row.params.type),
      ['dragEnter', 'dragOver', 'drop']
    );
    for (const row of drag)
      assert.deepEqual(row.params.data, {
        items: [],
        files: [file],
        dragOperationsMask: 1,
      });
  });
});

test('optional success text adds a real wait, while raw dispatch alone claims no application success', () => {
  for (const name of names) {
    const def = definition(name);
    const sample = sampleParams(def);
    delete sample.successText;
    assert.ok(!expand(name, sample).steps.some(step => step.op === 'wait'));
    const steps = expand(name, { ...sample, successText: 'Saved' }).steps;
    assert.deepEqual(
      steps.find(step => step.op === 'wait'),
      { op: 'wait', value: 'Saved' }
    );
    assert.ok(
      def.expects.some(text => /application|postcondition/i.test(text))
    );
  }
});

test('input flows return a final snapshot except when secret params could leak through observed page text', () => {
  for (const name of names) {
    const def = definition(name);
    const steps = expand(name, sampleParams(def)).steps;
    if (Object.values(def.params).some(param => param.secret)) {
      assert.ok(!steps.some(step => step.op === 'snapshot'));
      assert.ok(
        def.expects.some(text =>
          /secret.*snapshot|snapshot.*secret/i.test(text)
        )
      );
    } else {
      assert.deepEqual(steps.at(-1), { op: 'snapshot' });
      assert.equal(steps.at(-2).op, 'wait');
    }
  }
});

function selectFixture({
  count = 1,
  disabled = false,
  optionDisabled = false,
  multiple = true,
  changeSelection = false,
} = {}) {
  const events = [];
  const attrs = new Map();
  const select = {
    localName: 'select',
    isConnected: true,
    multiple,
    matches: selector => selector === ':disabled' && disabled,
    getAttribute: key => attrs.get(key) ?? null,
    hasAttribute: key => attrs.has(key),
    getBoundingClientRect: () => ({ width: 100, height: 30 }),
    querySelectorAll: () => options.slice(1),
    dispatchEvent(event) {
      events.push({ type: event.type, trusted: event.isTrusted });
      if (changeSelection && event.type === 'change')
        options[0].selected = true;
    },
  };
  const options = ['a', 'b', 'c'].map((value, index) => ({
    localName: 'option',
    value,
    label: value.toUpperCase(),
    selected: index === 0,
    parentNode: select,
    matches: selector =>
      selector === ':disabled' && optionDisabled && index === 2,
    getAttribute: () => null,
    hasAttribute: () => false,
    closest: selector => (selector === 'select' ? select : null),
  }));
  select.options = options;
  Object.defineProperty(select, 'selectedOptions', {
    get: () => options.filter(option => option.selected),
  });
  const plan = expand('select-options', {
    selector: '#choices',
    optionSelector: 'option[value=b], option[value=c]',
    acknowledge: true,
  });
  const mutation = plan.steps.find(
    step => step.method === 'Runtime.callFunctionOn'
  );
  const fn = runInNewContext(`(${mutation.params.functionDeclaration})`, {
    Event: function Event(type) {
      this.type = type;
      this.isTrusted = false;
    },
    getComputedStyle: () => ({
      display: 'block',
      visibility: 'visible',
      opacity: '1',
    }),
  });
  return {
    select,
    options,
    events,
    invoke: (
      nodeIds = Array.from({ length: count }, (_, i) => i + 1),
      optionSelector = 'option[value=b], option[value=c]'
    ) => fn.call(select, nodeIds, optionSelector),
  };
}

test('multi-select resolves native identity and verifies exact selected options with synthetic event evidence', () => {
  const selected = selectFixture();
  const result = selected.invoke();
  assert.deepEqual(
    selected.options.map(option => option.selected),
    [false, true, true]
  );
  assert.deepEqual(selected.events, [
    { type: 'input', trusted: false },
    { type: 'change', trusted: false },
  ]);
  assert.deepEqual(JSON.parse(JSON.stringify(result.selectedOptions)), [
    { value: 'b', label: 'B' },
    { value: 'c', label: 'C' },
  ]);
  assert.equal(result.verified, true);
  assert.equal(result.trusted, false);
  assert.equal(selected.invoke().changed, false);
  assert.equal(
    selected.events.length,
    2,
    'unchanged selection emits no extra events'
  );
});

test('multi-select wires native node identity through real executor references and refuses zero or ambiguous matches', async () => {
  for (const count of [0, 1, 2]) {
    await fixture(async ({ cdp, sent, read }) => {
      const selected = selectFixture({ count });
      const nodeIds = Array.from({ length: count }, (_, index) => index + 11);
      cdp.send = async (method, params) => {
        sent.push({ method, params });
        if (method === 'DOM.getDocument') return { root: { nodeId: 4 } };
        if (method === 'DOM.querySelectorAll') {
          assert.equal(params.nodeId, 4);
          assert.equal(params.selector, '#choices');
          return { nodeIds };
        }
        if (method === 'DOM.resolveNode' && params.nodeId !== undefined) {
          assert.equal(params.nodeId, nodeIds[0]);
          return { object: { objectId: 'select-object' } };
        }
        if (method === 'Runtime.callFunctionOn') {
          assert.equal(params.objectId, 'select-object');
          assert.deepEqual(params.arguments[0].value, nodeIds);
          return {
            result: {
              value: selected.invoke(
                params.arguments[0].value,
                params.arguments[1].value
              ),
            },
          };
        }
        return snapshotReply(method, params);
      };
      await run(
        cdp,
        expand('select-options', {
          selector: '#choices',
          optionSelector: 'option[value=b], option[value=c]',
          acknowledge: true,
        })
      );
      assert.equal(read('browser-result.json').ok, count === 1);
      if (count === 1) {
        assert.deepEqual(
          selected.options.map(option => option.selected),
          [false, true, true]
        );
        assert.ok(sent.some(row => row.method === 'Runtime.releaseObject'));
        assert.equal(
          read('page-snapshot.json').refs.e1.name,
          'Observed application state'
        );
      } else {
        assert.deepEqual(
          selected.options.map(option => option.selected),
          [true, false, false]
        );
        assert.deepEqual(selected.events, []);
      }
    });
  }
});

test('multi-select validates the whole selection before mutation and detects application rewrites', () => {
  for (const settings of [
    { count: 2 },
    { disabled: true },
    { optionDisabled: true },
    { multiple: false },
  ]) {
    const selected = selectFixture(settings);
    assert.throws(selected.invoke, /ambiguous|disabled|multiple/i);
    assert.deepEqual(
      selected.options.map(option => option.selected),
      [true, false, false]
    );
    assert.deepEqual(selected.events, []);
  }
  assert.throws(
    selectFixture({ changeSelection: true }).invoke,
    /VERIFY_MISMATCH/
  );
});

test('multi-select binds native lookup to an inline frame and leaves the final snapshot at target root', async () => {
  await fixture(async ({ cdp, sent, read }) => {
    cdp.targetInfo.url = 'https://fixture/parent';
    const parent = selectFixture();
    const child = selectFixture();
    cdp.send = async (method, params) => {
      sent.push({ method, params });
      if (method === 'DOM.getDocument') return { root: { nodeId: 1 } };
      if (method === 'DOM.querySelectorAll') {
        if (params.selector === '#frame') {
          assert.equal(params.nodeId, 1);
          return { nodeIds: [2] };
        }
        assert.equal(
          params.nodeId,
          42,
          'select lookup must not use the parent document'
        );
        return { nodeIds: [7] };
      }
      if (method === 'DOM.describeNode')
        return params.nodeId === 2
          ? { node: { frameId: 'child' } }
          : { node: { nodeId: 42, nodeType: 9 } };
      if (method === 'Page.getFrameTree')
        return {
          frameTree: {
            frame: { id: 'parent' },
            childFrames: [
              { frame: { id: 'child', url: 'https://fixture/child' } },
            ],
          },
        };
      if (method === 'Page.createIsolatedWorld')
        return { executionContextId: 61 };
      if (method === 'Runtime.evaluate') {
        if (params.expression === 'document') {
          assert.equal(params.contextId, 61);
          return { result: { objectId: 'child-document' } };
        }
        assert.equal(
          params.contextId,
          undefined,
          'final snapshot observes the target root'
        );
      }
      if (method === 'DOM.requestNode') {
        assert.equal(params.objectId, 'child-document');
        return { nodeId: 42 };
      }
      if (method === 'DOM.resolveNode' && params.nodeId !== undefined) {
        assert.equal(params.nodeId, 7);
        assert.equal(params.executionContextId, 61);
        return { object: { objectId: 'child-select' } };
      }
      if (method === 'Runtime.callFunctionOn') {
        assert.equal(params.objectId, 'child-select');
        return {
          result: {
            value: child.invoke(
              params.arguments[0].value,
              params.arguments[1].value
            ),
          },
        };
      }
      if (method === 'Accessibility.getFullAXTree')
        assert.equal(params.frameId, undefined);
      return snapshotReply(method, params);
    };
    const plan = expand('select-options', {
      selector: '#choices',
      optionSelector: 'option[value=b], option[value=c]',
      acknowledge: true,
    });
    plan.steps = plan.steps.map(step =>
      step.op === 'snapshot'
        ? step
        : {
            ...step,
            frame: { selector: '#frame' },
          }
    );
    await run(cdp, plan);
    assert.equal(read('browser-result.json').ok, true);
    assert.deepEqual(
      parent.options.map(option => option.selected),
      [true, false, false]
    );
    assert.deepEqual(
      child.options.map(option => option.selected),
      [false, true, true]
    );
    assert.deepEqual(read('cdp-4.json').result.value.selectedOptions, [
      { value: 'b', label: 'B' },
      { value: 'c', label: 'C' },
    ]);
    assert.equal(read('page-snapshot.json').url, 'https://fixture/parent');
    assert.equal(
      read('page-snapshot.json').refs.e1.name,
      'Observed application state'
    );
  });
});
