import test from 'node:test';
import assert from 'node:assert/strict';
import vm from 'node:vm';
import { runStep } from '../../dist/engine/cdp-checks/dom-act.mjs';
import {
  readDomConfig,
  readSteps,
} from '../../dist/engine/cdp-checks/dom-config.mjs';
import { performTrusted } from '../../dist/engine/cdp-checks/dom-pointer.mjs';
import { coreBodyJs } from '../../dist/engine/cdp-checks/dom-page-scripts.mjs';
import { frameScope } from '../../dist/engine/cdp-checks/plan-scopes.mjs';
import { actionabilityReason } from '../../dist/engine/cdp-checks/dom-failure.mjs';
import {
  locateAndCheck,
  locateWhenReady,
} from '../../dist/engine/cdp-checks/dom-locate.mjs';

// Execute the actual page scripts in a minimal native-select realm. Events may let the app
// change selection synchronously, which must be observed by the subsequent verification.
function selectRealm(
  options,
  onChange = () => {},
  overrides = {},
  nativeFocus
) {
  const document = { body: {}, documentElement: {}, activeElement: null };
  const handlers = new Map();
  const registrations = [];
  document.addEventListener = (type, handler) => {
    registrations.push(type);
    handlers.set(type, handler);
  };
  document.removeEventListener = type => handlers.delete(type);
  const rect = { x: 0, y: 0, left: 0, top: 0, width: 100, height: 20 };
  const element = {
    localName: 'select',
    nodeType: 1,
    id: 'choice',
    parentElement: null,
    isConnected: true,
    ownerDocument: document,
    options,
    selectedIndex: 0,
    get selectedOptions() {
      return [options[this.selectedIndex]];
    },
    get value() {
      return options[this.selectedIndex].value;
    },
    getRootNode: () => document,
    getBoundingClientRect: () => rect,
    getAttribute: () => null,
    hasAttribute: () => false,
    matches: () => false,
    closest: () => null,
    contains: node => node === element,
    scrollIntoView() {},
    focus() {
      document.activeElement = element;
    },
    dispatchEvent(event) {
      if (event.type === 'change') onChange(element);
    },
    ...overrides,
  };
  document.querySelectorAll = selector =>
    selector === '#choice' ? [element] : [];
  document.elementFromPoint = () => element;
  const realm = vm.createContext({
    document,
    location: { href: 'https://fixture.test' },
    scrollY: 0,
    performance: { timeOrigin: 0 },
    Node: { ELEMENT_NODE: 1 },
    ShadowRoot: function ShadowRoot() {
      this.host = null;
    },
    getComputedStyle: () => ({
      display: 'block',
      visibility: 'visible',
      opacity: '1',
    }),
    MutationObserver: class {
      observe() {}
    },
    Event: function Event(type) {
      this.type = type;
    },
    setTimeout,
  });
  const sent = [];
  const cdp = {
    send: async (method, params) => {
      sent.push({ method, params });
      if (method === 'Runtime.evaluate') {
        const value = await vm.runInContext(params.expression, realm);
        return {
          result:
            value === element
              ? { objectId: 'choice' }
              : value === document
                ? { objectId: 'document' }
                : { value },
        };
      }
      if (method === 'Runtime.callFunctionOn') {
        const fn = vm.runInContext(`(${params.functionDeclaration})`, realm);
        return {
          result: {
            value: await fn.call(
              element,
              ...(params.arguments ?? []).map(arg =>
                arg.objectId ? element : arg.value
              )
            ),
          },
        };
      }
      if (method === 'DOM.getContentQuads')
        return { quads: [[0, 0, 100, 0, 100, 20, 0, 20]] };
      if (method === 'DOM.getDocument') return { root: { nodeId: 1 } };
      if (method === 'DOM.querySelectorAll')
        return { nodeIds: params.selector === '#choice' ? [7] : [] };
      if (method === 'DOM.getNodeForLocation') return { backendNodeId: 7 };
      if (method === 'DOM.resolveNode')
        return { object: { objectId: 'choice' } };
      if (method === 'DOM.scrollIntoViewIfNeeded') return {};
      if (method === 'Runtime.releaseObject') return {};
      if (method === 'DOM.focus') {
        if (nativeFocus) nativeFocus(element, document);
        else element.focus();
        return {};
      }
      if (method.startsWith('Input.')) return {};
      if (method === 'DOM.setFileInputFiles') {
        element.files = params.files.map(file => ({
          name: file.split('/').pop(),
        }));
        return {};
      }
      throw new Error(`Unexpected method ${method}`);
    },
  };
  return { cdp, element, document, sent, handlers, realm, registrations };
}

const options = rows =>
  rows.map(([value, label], index) => {
    const option = {
      value,
      label,
      index,
      matches: () => Boolean(option.disabled || option.parentElement?.disabled),
      getAttribute: () => null,
      closest: () => null,
    };
    return option;
  });
async function select(cdp, value, settings = {}) {
  return actInRealm(cdp, { action: 'select', value }, settings);
}

async function actInRealm(cdp, step, settings = {}) {
  const input = {
    steps: [{ selector: '#choice', ...step }],
    stabilityMs: 0,
    settleMs: 0,
    ...settings,
  };
  return runStep(
    cdp,
    readSteps(input, '')[0],
    { navigatedTo: null, dialog: null, popup: null },
    {
      cfg: readDomConfig(input),
      log() {},
    }
  );
}

for (const action of ['focus', 'press'])
  test(`${action} uses native DOM focus on the resolved object without invoking page focus`, async () => {
    const { cdp, sent } = selectRealm(
      options([['', 'Choose']]),
      undefined,
      {
        localName: 'input',
        focus() {
          throw new Error('Page focus must not run');
        },
      },
      (element, document) => {
        document.activeElement = element;
      }
    );
    const { details } = await actInRealm(cdp, { action, key: 'a' });
    assert.equal(details.acted, true);
    assert.deepEqual(
      sent.filter(row => row.method === 'DOM.focus').map(row => row.params),
      [{ objectId: 'choice' }]
    );
    assert.equal(
      sent.some(row => row.method === 'Runtime.evaluate'),
      false,
      'ordinary CSS lookup must use native DOM commands'
    );
    const focusIndex = sent.findIndex(row => row.method === 'DOM.focus');
    assert.equal(
      sent.slice(focusIndex).some(row => row.method === 'Runtime.evaluate'),
      false
    );
  });

const locate = (cdp, action = 'inspect', selector = '#choice') => {
  const input = { steps: [{ action, selector }], stabilityMs: 0 };
  return locateAndCheck(cdp, readSteps(input, '')[0], {
    cfg: readDomConfig(input),
    log() {},
  });
};

test('native selector identity preserves missing targets, duplicate rejection and first-match inspect', async () => {
  for (const [count, action] of [
    [0, 'click'],
    [1, 'inspect'],
    [2, 'click'],
    [2, 'inspect'],
  ]) {
    const { cdp, sent, document } = selectRealm(options([['', 'Choose']]));
    document.querySelectorAll = () => {
      throw new Error('Page selector implementation must not run');
    };
    const send = cdp.send;
    cdp.send = (method, params) => {
      if (method === 'DOM.querySelectorAll') {
        sent.push({ method, params });
        assert.equal(params.nodeId, 1);
        assert.equal(params.selector, '#choice');
        return Promise.resolve({
          nodeIds: Array.from({ length: count }, (_, i) => i + 7),
        });
      }
      return send(method, params);
    };
    const result = await locate(cdp, action);
    const usable = count > 0 && (count === 1 || action === 'inspect');
    assert.equal(result.details.found, usable);
    assert.equal(
      Boolean(result.details.ambiguous),
      count > 1 && action !== 'inspect'
    );
    assert.equal(result.details.selector, '#choice');
    const resolved = sent.filter(row => row.method === 'DOM.resolveNode');
    assert.equal(resolved.length, usable ? 1 : 0);
    if (usable) assert.equal(resolved[0].params.nodeId, 7);
    assert.equal(
      sent.some(row => row.method === 'Runtime.evaluate'),
      false
    );
    assert.equal(
      sent.some(row => row.method.startsWith('Input.')),
      false
    );
  }
});

test('native selector protocol and transport failures preserve their cause before resolving or dispatching', async () => {
  for (const invalid of [true, false]) {
    const { cdp, sent } = selectRealm(options([['', 'Choose']]));
    const send = cdp.send;
    const error = invalid
      ? Object.assign(
          new Error('CDP error [-32000]: DOM Error while querying'),
          {
            protocolError: {
              code: -32000,
              message: 'DOM Error while querying',
            },
          }
        )
      : new Error('CDP timeout while querying');
    cdp.send = (method, params) =>
      method === 'DOM.querySelectorAll'
        ? Promise.reject(error)
        : send(method, params);
    await assert.rejects(locate(cdp, 'click', '['), actual => actual === error);
    assert.equal(
      sent.some(row => row.method === 'DOM.resolveNode'),
      false
    );
    assert.equal(
      sent.some(row => row.method.startsWith('Input.')),
      false
    );
  }
});

test('a failed actionability read releases its resolved selector object', async () => {
  const { cdp, sent } = selectRealm(options([['', 'Choose']]));
  const send = cdp.send;
  cdp.send = (method, params) =>
    method === 'Runtime.callFunctionOn' &&
    params.functionDeclaration.includes('checkElement(this')
      ? Promise.reject(new Error('Context destroyed during actionability'))
      : send(method, params);
  await assert.rejects(locate(cdp), /Context destroyed/);
  assert.deepEqual(
    sent
      .filter(row => row.method === 'Runtime.releaseObject')
      .map(row => row.params.objectId),
    ['choice']
  );
});

test('locator polling releases superseded objects and keeps the returned target alive', async () => {
  const sent = [];
  let checked = 0;
  const cdp = {
    send: async (method, params) => {
      sent.push({ method, params });
      if (method === 'DOM.getDocument') return { root: { nodeId: 1 } };
      if (method === 'DOM.querySelectorAll') return { nodeIds: [7] };
      if (method === 'DOM.resolveNode')
        return { object: { objectId: `choice-${checked}` } };
      if (method === 'Runtime.callFunctionOn')
        return {
          result: {
            value:
              ++checked === 1
                ? {
                    found: true,
                    visible: true,
                    operation: 'blocked-by-actionability',
                  }
                : { found: true, visible: true, pending: true },
          },
        };
      return {};
    },
  };
  const input = {
    steps: [{ action: 'click', selector: '#choice' }],
    waitMs: 1000,
    stabilityMs: 0,
  };
  const result = await locateWhenReady(cdp, readSteps(input, '')[0], {
    cfg: readDomConfig(input),
    log() {},
  });
  assert.equal(result.objectId, 'choice-1');
  assert.deepEqual(
    sent
      .filter(row => row.method === 'Runtime.releaseObject')
      .map(row => row.params.objectId),
    ['choice-0']
  );
});

test('native scroll uses the resolved object before checking actionability', async () => {
  const { cdp, sent } = selectRealm(options([['', 'Choose']]), undefined, {
    scrollIntoView() {
      throw new Error('Page scrollIntoView must not run');
    },
  });
  const { details } = await actInRealm(cdp, { action: 'inspect' });
  assert.equal(details.operation, 'inspected');
  const scrollIndex = sent.findIndex(
    row => row.method === 'DOM.scrollIntoViewIfNeeded'
  );
  assert.deepEqual(sent[scrollIndex].params, { objectId: 'choice' });
  assert.equal(
    sent
      .slice(scrollIndex + 1)
      .some(
        row =>
          row.method === 'Runtime.callFunctionOn' &&
          row.params.functionDeclaration.includes('checkElement(this')
      ),
    true
  );
});

test('fill uses native focus before selecting text and dispatching insertText', async () => {
  const { cdp, sent } = selectRealm(
    options([['', 'Choose']]),
    undefined,
    {
      localName: 'input',
      type: 'text',
      select() {},
      focus() {
        throw new Error('Page focus must not run');
      },
    },
    (element, document) => {
      document.activeElement = element;
    }
  );
  const { details } = await actInRealm(cdp, { action: 'fill', value: 'text' });
  assert.equal(details.acted, true);
  const focusIndex = sent.findIndex(row => row.method === 'DOM.focus');
  const insertIndex = sent.findIndex(row => row.method === 'Input.insertText');
  assert.ok(focusIndex >= 0 && insertIndex > focusIndex);
  assert.deepEqual(sent[focusIndex].params, { objectId: 'choice' });
});

function textInputRealm({
  cancelSelection = false,
  redirectSelection = false,
  rejectType,
} = {}) {
  let selected = false;
  const field = selectRealm(options([['', 'Choose']]), undefined, {
    localName: 'input',
    type: 'text',
    value: 'original',
    select() {
      selected = true;
    },
  });
  const send = field.cdp.send;
  field.cdp.send = async (method, params) => {
    const result = await send(method, params);
    if (method === 'Input.dispatchKeyEvent') {
      if (params.commands?.includes('selectAll')) {
        if (rejectType === params.type)
          throw new Error('Native selection acknowledgment failed');
        if (!cancelSelection) selected = true;
        if (redirectSelection)
          field.document.activeElement = {
            localName: 'input',
            ownerDocument: field.document,
            getAttribute: () => null,
          };
      } else if (
        params.type === 'keyUp' &&
        params.key === undefined &&
        rejectType === 'keyUp'
      ) {
        throw new Error('Native selection release acknowledgment failed');
      } else if (params.key === 'Delete' && params.type === 'rawKeyDown') {
        field.element.value = selected ? '' : field.element.value.slice(0, -1);
        selected = false;
      } else if (params.text && params.type === 'keyDown') {
        field.element.value += params.text;
      }
    } else if (method === 'Input.insertText')
      field.element.value += params.text;
    return result;
  };
  return field;
}

for (const action of ['fill', 'type'])
  test(`${action} uses native selectAll and verifies complete replacement without page selection mutation`, async () => {
    const field = textInputRealm();
    field.element.select = () => {
      throw new Error('Page select must not run');
    };
    field.element.setSelectionRange = () => {
      throw new Error('Page selection range must not run');
    };
    const { details } = await actInRealm(field.cdp, { action, value: 'new' });
    assert.equal(details.acted, true);
    assert.equal(details.verified, true);
    assert.equal(details.after.state.value, 'new');
    const calls = field.sent;
    const focus = calls.findIndex(row => row.method === 'DOM.focus');
    const selectAll = calls.findIndex(row =>
      row.params?.commands?.includes('selectAll')
    );
    const deletion = calls.findIndex(row => row.params?.key === 'Delete');
    assert.ok(focus >= 0 && selectAll > focus && deletion > selectAll);
    assert.deepEqual(calls[selectAll].params, {
      type: 'rawKeyDown',
      commands: ['selectAll'],
    });
    assert.deepEqual(calls[selectAll + 1].params, { type: 'keyUp' });
    assert.ok(
      calls
        .slice(selectAll + 2, deletion)
        .some(
          row =>
            row.method === 'Runtime.callFunctionOn' &&
            row.params.functionDeclaration.includes('isFocused')
        )
    );
    assert.ok(
      !calls.some(row =>
        row.params?.functionDeclaration?.includes('selectNodeContents')
      )
    );
  });

for (const rejectType of ['rawKeyDown', 'keyUp'])
  test(`native selection ${rejectType} acknowledgment failure prevents delete and insertion`, async () => {
    const field = textInputRealm({ rejectType });
    const { details } = await actInRealm(field.cdp, {
      action: 'fill',
      value: 'new',
    });
    assert.equal(details.operation, 'input-failed');
    assert.match(details.error, /Native selection.*acknowledgment failed/);
    assert.equal(details.outcomeUncertain, true);
    assert.equal(field.element.value, 'original');
    assert.ok(
      !field.sent.some(
        row => row.params?.key === 'Delete' || row.method === 'Input.insertText'
      )
    );
  });

test('a native selection event that redirects focus prevents replacement input', async () => {
  const field = textInputRealm({ redirectSelection: true });
  const { details } = await actInRealm(field.cdp, {
    action: 'fill',
    value: 'new',
  });
  assert.equal(details.operation, 'not-focused');
  assert.equal(field.element.value, 'original');
  assert.ok(
    !field.sent.some(
      row => row.params?.key === 'Delete' || row.method === 'Input.insertText'
    )
  );
});

test('page cancellation of native selection remains visible as exact-value verification failure', async () => {
  const field = textInputRealm({ cancelSelection: true });
  const { details } = await actInRealm(field.cdp, {
    action: 'fill',
    value: 'new',
  });
  assert.equal(details.verified, false);
  assert.deepEqual(details.expected, { value: 'new', got: 'originanew' });
  assert.equal(
    field.sent.filter(row => row.params?.commands?.includes('selectAll'))
      .length,
    1,
    'selection is not retried'
  );
  assert.equal(
    field.sent.filter(row => row.method === 'Input.insertText').length,
    1,
    'insertion is not retried'
  );
});

for (const action of ['fill', 'type'])
  for (const readonly of ['input', 'textarea', 'aria'])
    test(`${action} waits on ${readonly} readonly state without sending input`, async () => {
      const field = textInputRealm();
      if (readonly === 'aria') {
        field.element.localName = 'div';
        field.element.isContentEditable = true;
        field.element.innerText = 'original';
        field.element.getAttribute = name =>
          name === 'aria-readonly' ? 'true' : null;
      } else {
        field.element.localName = readonly;
        field.element.readOnly = true;
      }
      const { details } = await actInRealm(
        field.cdp,
        { action, value: 'new' },
        { waitMs: 1 }
      );
      assert.equal(details.operation, 'blocked-by-actionability');
      assert.equal(details.readOnly, true);
      assert.equal(details.before.value, 'original');
      assert.equal(details.acted, false);
      assert.match(details.error, /read-only/);
      assert.match(actionabilityReason(details), /read-only/);
      assert.equal(field.element.value, 'original');
      assert.ok(!field.sent.some(row => row.method.startsWith('Input.')));
    });

test('text replacement waits for readonly to clear and still verifies the final value', async () => {
  const field = textInputRealm();
  field.element.readOnly = true;
  const send = field.cdp.send;
  let checks = 0;
  field.cdp.send = async (method, params) => {
    if (
      method === 'Runtime.callFunctionOn' &&
      params.functionDeclaration.includes('checkElement(this')
    ) {
      if (++checks === 2) field.element.readOnly = false;
    }
    if (method.startsWith('Input.'))
      assert.equal(field.element.readOnly, false);
    return send(method, params);
  };
  const { details } = await actInRealm(field.cdp, {
    action: 'fill',
    value: 'new',
  });
  assert.equal(checks, 2);
  assert.equal(details.readOnly, false);
  assert.equal(details.verified, true);
  assert.equal(field.element.value, 'new');
});

test('readonly controls remain eligible for focus and pointer actions', async () => {
  const field = textInputRealm();
  field.element.readOnly = true;
  for (const action of ['focus', 'click']) {
    const { details } = await actInRealm(field.cdp, { action });
    assert.equal(details.canOperate, true);
    assert.equal(details.acted, true);
  }
});

test('a native focus redirected by a focus trap sends no keyboard input', async () => {
  const { cdp, sent } = selectRealm(
    options([['', 'Choose']]),
    undefined,
    { localName: 'input' },
    (_element, document) => {
      document.activeElement = {
        ownerDocument: document,
        localName: 'input',
        getAttribute: () => null,
      };
    }
  );
  const { details } = await actInRealm(cdp, { action: 'press', key: 'Enter' });
  assert.equal(details.operation, 'not-focused');
  assert.equal(
    sent.some(row => row.method.startsWith('Input.')),
    false
  );
});

for (const visible of [false, true])
  test(`native scroll failure preserves hidden-target state but surfaces visible-target failure (visible=${visible})`, async () => {
    const { cdp } = selectRealm(options([['', 'Choose']]), undefined, {
      getBoundingClientRect: () => ({
        x: 0,
        y: 0,
        left: 0,
        top: 0,
        width: visible ? 100 : 0,
        height: 20,
      }),
    });
    const send = cdp.send;
    cdp.send = (method, params) => {
      if (method === 'DOM.scrollIntoViewIfNeeded')
        return Promise.reject(new Error('Native scroll failed'));
      return send(method, params);
    };
    const operation = actInRealm(cdp, { action: 'inspect' });
    if (visible) await assert.rejects(operation, /Native scroll failed/);
    else assert.equal((await operation).details.visible, false);
  });

test('selector focus and scroll retain the inline-frame object and evaluation realm', async () => {
  const { cdp, sent } = selectRealm(options([['', 'Choose']]));
  cdp.targetInfo = { id: 'page', type: 'page' };
  const send = cdp.send;
  cdp.send = (method, params) => {
    if (method === 'DOM.enable' || method === 'Page.enable')
      return Promise.resolve({});
    if (method === 'DOM.getDocument')
      return Promise.resolve({ root: { nodeId: 1 } });
    if (method === 'DOM.querySelectorAll') {
      if (params.selector === '#frame')
        return Promise.resolve({ nodeIds: [2] });
      assert.equal(
        params.nodeId,
        3,
        'control lookup must use the inline document'
      );
      return send(method, params);
    }
    if (method === 'DOM.requestNode') {
      assert.equal(params.objectId, 'document');
      return Promise.resolve({ nodeId: 3 });
    }
    if (method === 'DOM.describeNode')
      return Promise.resolve({
        node:
          params.nodeId === 3
            ? { nodeId: 3, nodeType: 9 }
            : { frameId: 'inline' },
      });
    if (method === 'Page.getFrameTree')
      return Promise.resolve({
        frameTree: {
          frame: { id: 'page' },
          childFrames: [{ frame: { id: 'inline' } }],
        },
      });
    if (method === 'Page.createIsolatedWorld')
      return Promise.resolve({ executionContextId: 42 });
    return send(method, params);
  };
  const scope = await frameScope(
    cdp,
    { selector: '#frame' },
    {
      timeoutMs: 100,
      scopes: new Map(),
      log() {},
    }
  );
  const { details } = await actInRealm(scope, { action: 'focus' });
  assert.equal(details.acted, true);
  assert.deepEqual(
    sent
      .filter(row => row.method === 'Runtime.evaluate')
      .map(row => row.params.contextId),
    [42]
  );
  assert.deepEqual(
    sent
      .filter(row =>
        ['DOM.scrollIntoViewIfNeeded', 'DOM.focus'].includes(row.method)
      )
      .map(row => [row.method, row.params.objectId]),
    [
      ['DOM.scrollIntoViewIfNeeded', 'choice'],
      ['DOM.focus', 'choice'],
    ]
  );
});

for (const action of ['focus', 'press'])
  test(`${action} refuses a target that did not acquire focus`, async () => {
    const { cdp, document, sent } = selectRealm(
      options([['', 'Choose']]),
      undefined,
      {
        localName: 'div',
        focus() {},
      }
    );
    document.activeElement = {
      ownerDocument: document,
      localName: 'input',
      id: 'other',
      getAttribute: () => null,
    };
    const { details } = await actInRealm(cdp, { action, key: 'a' });
    assert.equal(
      sent.filter(row => row.method === 'Input.dispatchKeyEvent').length,
      0
    );
    assert.equal(details.acted, false);
    assert.equal(details.operation, 'not-focused');
  });

for (const blockedBy of ['disabled', 'inert'])
  test(`upload refuses a ${blockedBy} file control before setting files`, async () => {
    const { cdp, sent } = selectRealm(options([['', 'Choose']]), undefined, {
      localName: 'input',
      type: 'file',
      matches: () => blockedBy === 'disabled',
      closest: () => (blockedBy === 'inert' ? {} : null),
      hasAttribute: name => blockedBy === 'inert' && name === 'inert',
    });
    const { details } = await actInRealm(
      cdp,
      { action: 'upload', value: '/fixture.txt' },
      { waitMs: 1 }
    );
    assert.equal(
      sent.filter(row => row.method === 'DOM.setFileInputFiles').length,
      0
    );
    assert.equal(details.acted, false);
  });

test('upload still supports an enabled hidden native file control', async () => {
  const { cdp, sent } = selectRealm(options([['', 'Choose']]), undefined, {
    localName: 'input',
    type: 'file',
    getBoundingClientRect: () => ({
      x: 0,
      y: 0,
      left: 0,
      top: 0,
      width: 0,
      height: 0,
    }),
  });
  const { details } = await actInRealm(cdp, {
    action: 'upload',
    value: '/fixture.txt',
  });
  assert.equal(
    sent.filter(row => row.method === 'DOM.setFileInputFiles').length,
    1
  );
  assert.equal(details.acted, true);
  assert.equal(details.verified, true);
});

for (const placement of ['shadow', 'slot'])
  test(`upload respects an inert composed ancestor across a ${placement} boundary`, async () => {
    const { cdp, element, document, sent } = selectRealm(
      options([['', 'Choose']]),
      undefined,
      {
        localName: 'input',
        type: 'file',
        getBoundingClientRect: () => ({
          x: 0,
          y: 0,
          left: 0,
          top: 0,
          width: 0,
          height: 0,
        }),
      }
    );
    const inert = {
      hasAttribute: name => name === 'inert',
      getRootNode: () => document,
    };
    if (placement === 'shadow') {
      const root = { host: inert };
      element.parentNode = root;
      element.getRootNode = () => root;
    } else {
      element.assignedSlot = { parentNode: inert };
      element.parentNode = {};
    }
    const { details } = await actInRealm(
      cdp,
      { action: 'upload', value: '/fixture.txt' },
      { waitMs: 1 }
    );
    assert.equal(details.disabled, true);
    assert.equal(
      sent.filter(row => row.method === 'DOM.setFileInputFiles').length,
      0
    );
    assert.equal(details.acted, false);
  });

test('focus and keyboard press verify the active element in the target document or shadow root', async () => {
  for (const shadow of [false, true]) {
    for (const action of ['focus', 'press']) {
      const { cdp, element, document, sent } = selectRealm(
        options([['', 'Choose']]),
        undefined,
        { localName: 'input', type: 'text' }
      );
      if (shadow) {
        const host = {
          ownerDocument: document,
          localName: 'x-field',
          getAttribute: () => null,
        };
        const root = { host, activeElement: null };
        element.getRootNode = () => root;
        element.focus = () => {
          root.activeElement = element;
          document.activeElement = host;
        };
      }
      const { details } = await actInRealm(cdp, { action, key: 'a' });
      assert.equal(details.acted, true, `${action}, shadow=${shadow}`);
      assert.equal(
        sent.filter(row => row.method === 'Input.dispatchKeyEvent').length,
        action === 'press' ? 2 : 0
      );
    }
  }
});

test('scoped user-event tracing covers supported families exactly once without input payloads', async () => {
  const { element, handlers, realm, registrations } = selectRealm(
    options([['', 'Choose']])
  );
  const checkElement = vm.runInContext(
    `(() => { ${coreBodyJs(true)}; return checkElement; })()`,
    realm
  );
  await checkElement(element, 'inspect', '', 0, 'trusted', 'Enter');
  assert.equal(new Set(registrations).size, registrations.length);
  for (const type of [
    'pointermove',
    'pointercancel',
    'gotpointercapture',
    'lostpointercapture',
    'mouseover',
    'mouseenter',
    'mouseleave',
    'auxclick',
    'contextmenu',
    'wheel',
    'scroll',
    'focusin',
    'focusout',
    'dragenter',
    'dragover',
    'dragleave',
    'dragend',
    'touchstart',
    'touchmove',
    'touchend',
    'touchcancel',
    'compositionupdate',
    'copy',
    'cut',
    'paste',
    'submit',
    'reset',
  ])
    assert.ok(handlers.has(type), type);
  for (const [type, handler] of handlers) {
    const event = {
      type,
      isTrusted: true,
      timeStamp: 1,
      composedPath: () => [element],
      inputType: null,
    };
    for (const key of ['key', 'data', 'value', 'clipboardData', 'dataTransfer'])
      Object.defineProperty(event, key, {
        get() {
          throw new Error(`Input payload ${key} must not be read`);
        },
      });
    handler(event);
  }
  const events = vm.runInContext('globalThis.__octoTrace.stop()', realm);
  assert.equal(events.length, registrations.length);
  for (const event of events)
    assert.deepEqual(
      Object.keys(event).sort(),
      [
        'type',
        'trusted',
        'at',
        'wallTime',
        'frameURL',
        'target',
        'inputType',
      ].sort()
    );
  assert.equal(handlers.size, 0);
});

test('initial actionability accepts a slotted descendant of an interactive shadow wrapper', async () => {
  const { cdp, element, document } = selectRealm(
    options([['', 'Choose']]),
    undefined,
    { localName: 'button' }
  );
  const host = { getRootNode: () => document };
  const root = { host };
  const child = {
    nodeType: 1,
    localName: 'span',
    id: 'slotted',
    parentNode: host,
    parentElement: null,
    assignedSlot: { parentNode: element },
    contains: () => false,
    getRootNode: () => document,
    getAttribute: () => null,
  };
  element.getRootNode = () => root;
  document.elementFromPoint = () => child;
  const { details } = await actInRealm(cdp, { action: 'inspect' });
  assert.equal(details.covered, false);
});

test('ARIA menuitemradio uses the same checked-state action path as other radio controls', async () => {
  const { element, realm } = selectRealm(options([['', 'Choose']]), undefined, {
    localName: 'div',
    getAttribute: name =>
      name === 'role'
        ? 'menuitemradio'
        : name === 'aria-checked'
          ? 'false'
          : null,
    hasAttribute: name => name === 'aria-checked',
  });
  const checkElement = vm.runInContext(
    `(() => { ${coreBodyJs(false)}; return checkElement; })()`,
    realm
  );
  const details = await checkElement(
    element,
    'check',
    '',
    0,
    'trusted',
    'Enter'
  );
  assert.equal(details.before.checked, false);
  assert.equal(details.pending, true);
  assert.equal(details.operation, null);
});

test('selection verifies the option resolved by value or label', async () => {
  for (const requested of ['GB', 'United Kingdom', 'united kingdom']) {
    const { cdp, element } = selectRealm(
      options([
        ['', 'Choose'],
        ['GB', 'United Kingdom'],
      ])
    );
    const { details } = await select(cdp, requested);
    assert.equal(element.value, 'GB');
    assert.equal(details.verified, true, requested);
  }
});

test('selection does not accept a different option with a containing label', async () => {
  const { cdp } = selectRealm(
    options([
      ['', 'Choose'],
      ['on', 'Active'],
      ['off', 'Inactive'],
    ]),
    el => {
      el.selectedIndex = 2;
    }
  );
  const { details } = await select(cdp, 'Active');
  assert.equal(details.verified, false);
});

for (const disabledBy of ['option', 'optgroup'])
  test(`selection refuses an option disabled by its ${disabledBy}`, async () => {
    const choices = options([
      ['', 'Choose'],
      ['GB', 'United Kingdom'],
    ]);
    if (disabledBy === 'option') choices[1].disabled = true;
    else choices[1].parentElement = { localName: 'optgroup', disabled: true };
    let changes = 0;
    const { cdp, element } = selectRealm(choices, () => changes++);
    const { details } = await select(cdp, 'GB', { waitMs: 1 });
    assert.equal(element.selectedIndex, 0);
    assert.equal(changes, 0);
    assert.equal(details.acted, false);
    assert.match(details.error ?? '', /disabled/i);
  });

test('an ambiguous drag destination refuses before any pointer press', async () => {
  const sent = [];
  const cdp = {
    on() {},
    off() {},
    send: async (method, params) => {
      sent.push({ method, params });
      if (method === 'DOM.getContentQuads')
        return { quads: [[0, 0, 100, 0, 100, 20, 0, 20]] };
      if (method === 'DOM.getDocument') return { root: { nodeId: 1 } };
      if (method === 'DOM.querySelector') return { nodeId: 2 };
      if (method === 'DOM.querySelectorAll') return { nodeIds: [2, 3] };
      return {};
    },
  };
  const step = readSteps(
    {
      steps: [
        { action: 'drag', selector: '#source', toSelector: '.destination' },
      ],
    },
    ''
  )[0];
  let error;
  try {
    await performTrusted(cdp, step, {}, 'source', Date.now());
  } catch (caught) {
    error = caught;
  }
  assert.equal(
    sent.filter(
      row =>
        row.method === 'Input.dispatchMouseEvent' &&
        row.params.type === 'mousePressed'
    ).length,
    0
  );
  assert.match(error?.message ?? '', /Ambiguous drag destination.*2/);
});

test('a covered target never receives a pointer press after re-aiming', async () => {
  const sent = [];
  const cdp = {
    send: async (method, params) => {
      sent.push({ method, params });
      if (method === 'DOM.getContentQuads')
        return { quads: [[0, 0, 100, 0, 100, 20, 0, 20]] };
      if (method === 'DOM.getNodeForLocation') return { backendNodeId: 2 };
      if (method === 'DOM.resolveNode')
        return { object: { objectId: 'cover' } };
      if (method === 'Runtime.callFunctionOn')
        return { result: { value: false } };
      return {};
    },
  };
  const step = readSteps(
    { steps: [{ action: 'click', selector: '#choice' }] },
    ''
  )[0];
  let error;
  try {
    await performTrusted(cdp, step, {}, 'choice', Date.now());
  } catch (caught) {
    error = caught;
  }
  assert.equal(
    sent.filter(
      row =>
        row.method === 'Input.dispatchMouseEvent' &&
        row.params.type === 'mousePressed'
    ).length,
    0
  );
  assert.match(error?.message ?? '', /covered|intercept|target/i);
});

test('hover can reveal a covering menu without requiring a subsequent click target', async () => {
  const sent = [];
  const cdp = {
    send: async (method, params) => {
      sent.push({ method, params });
      if (method === 'DOM.getContentQuads')
        return { quads: [[0, 0, 100, 0, 100, 20, 0, 20]] };
      return {};
    },
  };
  const step = readSteps(
    { steps: [{ action: 'hover', selector: '#menu' }] },
    ''
  )[0];
  const operation = await performTrusted(cdp, step, {}, 'menu', Date.now());
  assert.equal(operation, 'hovered');
  const input = sent.filter(row => row.method === 'Input.dispatchMouseEvent');
  assert.deepEqual(
    input.map(row => row.params.type),
    ['mouseMoved']
  );
  assert.equal(
    sent.some(row => row.method === 'Runtime.evaluate'),
    false,
    'pointer dispatch must not write unused state into the page'
  );
});

test('failed hit-test reads cannot authorize a click', async () => {
  const sent = [];
  const cdp = {
    send: async (method, params) => {
      sent.push({ method, params });
      if (method === 'DOM.getContentQuads')
        return { quads: [[0, 0, 100, 0, 100, 20, 0, 20]] };
      if (method === 'DOM.getNodeForLocation')
        throw new Error('target detached during hit test');
      return {};
    },
  };
  const step = readSteps(
    { steps: [{ action: 'click', selector: '#choice' }] },
    ''
  )[0];
  let error;
  try {
    await performTrusted(cdp, step, {}, 'choice', Date.now());
  } catch (caught) {
    error = caught;
  }
  assert.equal(
    sent.filter(
      row =>
        row.method === 'Input.dispatchMouseEvent' &&
        row.params.type === 'mousePressed'
    ).length,
    0
  );
  assert.match(error?.message ?? '', /hit|target/i);
});

test('a multiline inline target verifies the actual first-fragment hit, not the union center', async () => {
  const child = {};
  const document = {
    elementFromPoint: (x, y) => (x === 25 && y === 5 ? child : null),
  };
  const target = {
    isConnected: true,
    ownerDocument: document,
    getRootNode: () => document,
    getBoundingClientRect: () => ({ left: 0, top: 0, width: 100, height: 60 }),
  };
  child.parentNode = target;
  const sent = [];
  const cdp = {
    send: async (method, params) => {
      sent.push({ method, params });
      if (method === 'DOM.getContentQuads')
        return {
          quads: [
            [0, 0, 50, 0, 50, 10, 0, 10],
            [0, 50, 100, 50, 100, 60, 0, 60],
          ],
        };
      if (method === 'DOM.getNodeForLocation') {
        assert.equal(params.x, 25);
        assert.equal(params.y, 5);
        return { backendNodeId: 7 };
      }
      if (method === 'DOM.resolveNode')
        return { object: { objectId: 'actual-hit' } };
      if (method === 'Runtime.callFunctionOn') {
        const fn = vm.runInNewContext(`(${params.functionDeclaration})`);
        const value = fn.call(target, ...(params.arguments ? [child] : []));
        return { result: { value } };
      }
      return {};
    },
  };
  const step = readSteps(
    { steps: [{ action: 'click', selector: 'a' }] },
    ''
  )[0];
  assert.equal(
    await performTrusted(cdp, step, {}, 'target', Date.now()),
    'clicked'
  );
  assert.equal(
    sent.filter(
      row =>
        row.method === 'Input.dispatchMouseEvent' &&
        row.params.type === 'mousePressed'
    ).length,
    1
  );
});

test('same-process frame scope resolves nodes in its isolated realm while preserving explicit contexts', async () => {
  const sent = [];
  const cdp = {
    targetInfo: { id: 'page', type: 'page' },
    send: async (method, params) => {
      sent.push({ method, params });
      if (method === 'DOM.getDocument') return { root: { nodeId: 1 } };
      if (method === 'DOM.querySelectorAll') return { nodeIds: [2] };
      if (method === 'DOM.describeNode') return { node: { frameId: 'inline' } };
      if (method === 'Page.getFrameTree')
        return {
          frameTree: {
            frame: { id: 'page' },
            childFrames: [{ frame: { id: 'inline' } }],
          },
        };
      if (method === 'Page.createIsolatedWorld')
        return { executionContextId: 42 };
      return {};
    },
  };
  const scope = await frameScope(
    cdp,
    { selector: '#frame' },
    { timeoutMs: 100, scopes: new Map(), log() {} }
  );
  await scope.send('DOM.resolveNode', { backendNodeId: 7 });
  await scope.send('DOM.resolveNode', {
    backendNodeId: 8,
    executionContextId: 99,
  });
  assert.deepEqual(
    sent
      .filter(row => row.method === 'DOM.resolveNode')
      .map(row => row.params.executionContextId),
    [42, 99]
  );
});

for (const selected of ['first', 'second'])
  test(`native document commands use the ${selected} inline frame document, never the page root`, async () => {
    const sent = [];
    const contexts = { first: 42, second: 43 };
    const documents = { 'document-42': 200, 'document-43': 300 };
    const cdp = {
      targetInfo: { id: 'page', type: 'page' },
      async send(method, params = {}) {
        sent.push({ method, params });
        if (method === 'DOM.getDocument') return { root: { nodeId: 100 } };
        if (method === 'DOM.querySelectorAll')
          return {
            nodeIds:
              params.selector === `#${selected}` ? [2] : [params.nodeId + 1],
          };
        if (method === 'DOM.describeNode')
          return {
            node:
              params.nodeId === 2
                ? { frameId: selected }
                : { nodeId: params.nodeId, nodeType: 9, nodeName: '#document' },
          };
        if (method === 'Page.getFrameTree')
          return {
            frameTree: {
              frame: { id: 'page' },
              childFrames: [
                { frame: { id: 'first' } },
                { frame: { id: 'second' } },
              ],
            },
          };
        if (method === 'Page.createIsolatedWorld')
          return { executionContextId: contexts[params.frameId] };
        if (method === 'Runtime.evaluate')
          return { result: { objectId: `document-${params.contextId}` } };
        if (method === 'DOM.requestNode')
          return { nodeId: documents[params.objectId] };
        return {};
      },
    };
    const scope = await frameScope(
      cdp,
      { selector: `#${selected}` },
      {
        timeoutMs: 100,
        scopes: new Map(),
        log() {},
      }
    );
    const { root } = await scope.send('DOM.getDocument', {
      depth: 2,
      pierce: true,
    });
    const { nodeIds } = await scope.send('DOM.querySelectorAll', {
      nodeId: root.nodeId,
      selector: 'select',
    });
    await scope.send('DOM.setAttributeValue', {
      nodeId: nodeIds[0],
      name: 'data-selected',
      value: 'yes',
    });
    const wanted = documents[`document-${contexts[selected]}`];
    assert.equal(root.nodeId, wanted);
    assert.deepEqual(
      sent
        .filter(row => row.method === 'DOM.setAttributeValue')
        .map(row => row.params.nodeId),
      [wanted + 1]
    );
    assert.equal(
      sent.filter(row => row.method === 'DOM.getDocument').length,
      1
    );
    assert.deepEqual(
      sent.find(
        row => row.method === 'DOM.describeNode' && row.params.nodeId === wanted
      )?.params,
      { nodeId: wanted, depth: 2, pierce: true }
    );
    assert.deepEqual(
      sent.find(row => row.method === 'Runtime.releaseObject')?.params,
      { objectId: `document-${contexts[selected]}` }
    );
  });

for (const response of [{}, { nodeId: 0 }, { nodeId: -1 }])
  test(`unbound inline document refuses before native lookup: ${JSON.stringify(response)}`, async () => {
    const sent = [];
    const cdp = {
      targetInfo: { id: 'page', type: 'page' },
      async send(method, params) {
        sent.push({ method, params });
        if (method === 'DOM.getDocument') return { root: { nodeId: 1 } };
        if (method === 'DOM.querySelectorAll') return { nodeIds: [2] };
        if (method === 'DOM.describeNode')
          return { node: { frameId: 'inline' } };
        if (method === 'Page.getFrameTree')
          return {
            frameTree: {
              frame: { id: 'page' },
              childFrames: [{ frame: { id: 'inline' } }],
            },
          };
        if (method === 'Page.createIsolatedWorld')
          return { executionContextId: 42 };
        if (method === 'Runtime.evaluate')
          return { result: { objectId: 'frame-document' } };
        if (method === 'DOM.requestNode') return response;
        return {};
      },
    };
    const scope = await frameScope(
      cdp,
      { selector: '#frame' },
      {
        timeoutMs: 100,
        scopes: new Map(),
        log() {},
      }
    );
    await assert.rejects(
      scope.send('DOM.getDocument'),
      /frame document|node identity/i
    );
    assert.equal(
      sent.filter(row => row.method === 'DOM.querySelectorAll').length,
      1
    );
    assert.equal(
      sent.filter(row => row.method === 'Runtime.releaseObject').length,
      1
    );
    for (const method of ['DOM.getFlattenedDocument', 'DOM.performSearch'])
      await assert.rejects(scope.send(method), /inline frame/i);
  });

for (const placement of ['document', 'shadow', 'slot'])
  test(`a frame hit through ${placement} ancestry is verified in its own realm`, async () => {
    const child = {};
    const document = { elementFromPoint: () => child };
    const target = {
      isConnected: true,
      ownerDocument: document,
      getRootNode: () => document,
      getBoundingClientRect: () => ({
        left: 0,
        top: 0,
        width: 100,
        height: 20,
      }),
      contains: node => placement === 'document' && node === child,
    };
    child.parentNode =
      placement === 'document'
        ? target
        : placement === 'shadow'
          ? { host: target }
          : {};
    if (placement === 'slot') child.assignedSlot = { parentNode: target };
    const sent = [];
    const cdp = {
      targetInfo: { id: 'page', type: 'page' },
      send: async (method, params) => {
        sent.push({ method, params });
        if (method === 'DOM.getDocument') return { root: { nodeId: 1 } };
        if (method === 'DOM.querySelectorAll') return { nodeIds: [2] };
        if (method === 'DOM.describeNode')
          return { node: { frameId: 'inline' } };
        if (method === 'Page.getFrameTree')
          return {
            frameTree: {
              frame: { id: 'page' },
              childFrames: [{ frame: { id: 'inline' } }],
            },
          };
        if (method === 'Page.createIsolatedWorld')
          return { executionContextId: 42 };
        if (method === 'DOM.getContentQuads')
          return { quads: [[200, 100, 300, 100, 300, 120, 200, 120]] };
        if (method === 'DOM.getNodeForLocation') {
          assert.equal(params.x, 250);
          assert.equal(params.y, 110);
          return { backendNodeId: 2 };
        }
        if (method === 'DOM.resolveNode') {
          assert.equal(params.executionContextId, 42);
          return { object: { objectId: 'isolated-world-hit' } };
        }
        if (method === 'Runtime.callFunctionOn') {
          assert.equal(params.objectId, 'isolated-world-target');
          assert.equal(params.arguments[0].objectId, 'isolated-world-hit');
          const hit = vm
            .runInNewContext(`(${params.functionDeclaration})`)
            .call(target, child);
          assert.equal(hit, true);
          return { result: { value: hit } };
        }
        return {};
      },
    };
    const step = readSteps(
      { steps: [{ action: 'click', selector: '#choice' }] },
      ''
    )[0];
    const scoped = await frameScope(
      cdp,
      { selector: '#frame' },
      { timeoutMs: 100, scopes: new Map(), log() {} }
    );
    const operation = await performTrusted(
      scoped,
      step,
      {},
      'isolated-world-target',
      Date.now()
    );
    assert.equal(operation, 'clicked');
    assert.equal(
      sent.filter(
        row =>
          row.method === 'Input.dispatchMouseEvent' &&
          row.params.type === 'mousePressed'
      ).length,
      1
    );
    assert.equal(
      sent.filter(row => row.method === 'Runtime.releaseObject').length,
      1
    );
  });

test('scrolled viewport offsets DOM.getNodeForLocation while keeping mouse dispatch in viewport coords', async () => {
  const sent = [];
  const target = { isConnected: true };
  const cdp = {
    send: async (method, params) => {
      sent.push({ method, params });
      if (method === 'DOM.getContentQuads')
        return { quads: [[430, 592, 510, 592, 510, 612, 430, 612]] };
      if (method === 'Page.getLayoutMetrics')
        return { cssVisualViewport: { pageX: 0, pageY: 517 } };
      if (method === 'DOM.getNodeForLocation') {
        assert.equal(params.x, 470);
        assert.equal(params.y, 1119);
        return { backendNodeId: 19 };
      }
      if (method === 'DOM.resolveNode')
        return { object: { objectId: 'next-btn' } };
      if (method === 'Runtime.callFunctionOn') {
        const fn = vm.runInNewContext(`(${params.functionDeclaration})`);
        return { result: { value: fn.call(target, target) } };
      }
      return {};
    },
  };
  const step = readSteps(
    { steps: [{ action: 'click', selector: '#next-btn' }] },
    ''
  )[0];
  assert.equal(
    await performTrusted(cdp, step, {}, 'next-btn', Date.now() + 2000),
    'clicked'
  );
  const press = sent.find(
    row =>
      row.method === 'Input.dispatchMouseEvent' &&
      row.params.type === 'mousePressed'
  );
  assert.equal(press.params.x, 470);
  assert.equal(press.params.y, 602);
});

test('untargeted press dispatches page-level key events without requiring a selector', async () => {
  const sent = [];
  const cdp = {
    send: async (method, params) => {
      sent.push({ method, params });
      return {};
    },
  };
  const step = readSteps(
    { steps: [{ action: 'press', key: 'Escape' }] },
    ''
  )[0];
  assert.equal(step.selector, '');
  assert.equal(
    await performTrusted(cdp, step, {}, null, Date.now() + 1000),
    'pressed'
  );
  assert.ok(
    sent.some(
      row =>
        row.method === 'Input.dispatchKeyEvent' && row.params.key === 'Escape'
    )
  );
});
