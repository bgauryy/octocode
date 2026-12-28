import test from 'node:test';
import assert from 'node:assert/strict';
import { run } from '../../dist/engine/cdp-checks/browser-execute.mjs';
import { fixture } from './plan-fixture.mjs';

const failureOf = async (cdp, read, plan) => {
  await run(cdp, plan);
  return read('browser-result.json').failure;
};

// A wait's stated time is the time it waited. A DOM wait ends before its step's timeoutMs (the step keeps
// time to report), or early when the page shows why the target cannot appear; stating the configured
// timeout claimed a wait that never happened.
const stepRun = async (cdp, read, plan) => {
  await run(cdp, plan);
  const result = read('browser-result.json');
  const [row] = result.steps;
  return {
    result,
    stepMs: Date.parse(row.finishedAt) - Date.parse(row.startedAt),
  };
};
const statedWaitMs = error => {
  const stated = error.match(/WAIT_TIMEOUT .* appeared within (\d+)ms/s);
  assert.ok(stated, error);
  return Number(stated[1]);
};

// A page whose action target reports the given read-back state; the wanted text never appears.
const pageReporting = (cdp, state) => {
  const target = {
    found: true,
    visible: true,
    canOperate: true,
    location: 'https://fixture/',
    url: 'https://fixture/',
    mutations: 0,
    ...state,
  };
  cdp.send = async (method, params) => {
    if (method === 'DOM.getDocument') return { root: { nodeId: 1 } };
    if (method === 'DOM.querySelectorAll')
      return { nodeIds: target.found ? [2] : [] };
    if (method === 'DOM.resolveNode') return { object: { objectId: 'target' } };
    if (params?.expression?.includes('const matches ='))
      return {
        result: target.found ? { objectId: 'target' } : { value: null },
      };
    if (
      `${params?.expression}${params?.functionDeclaration}`.includes(
        'const texts'
      )
    )
      return { result: { value: null } };
    if (method === 'Runtime.callFunctionOn' || params?.awaitPromise)
      return { result: { value: { ...target } } };
    return { result: { value: { ready: 'complete', content: true } } };
  };
};

test('a request cut short by the step budget names the budget, not a tiny CDP timeout', async () =>
  fixture(async ({ cdp, read }) => {
    const sends = cdp.send;
    cdp.send = async (method, params, sessionId, options) => {
      if (method !== 'Runtime.evaluate')
        return sends(method, params, sessionId);
      await new Promise(resolve => setTimeout(resolve, options.timeoutMs));
      throw new Error(`CDP timeout (${options.timeoutMs}ms) for: ${method}`);
    };
    const failure = await failureOf(cdp, read, {
      commandMs: 5000,
      steps: [
        {
          op: 'cdp',
          method: 'Runtime.evaluate',
          params: {},
          acknowledge: true,
          timeoutMs: 40,
        },
      ],
    });
    assert.match(failure.error, /step budget exhausted/);
    assert.match(failure.error, /raise timeoutMs/);
    assert.match(failure.error, /Runtime\.evaluate/);
    assert.doesNotMatch(failure.error, /CDP timeout \(\d+ms\)/);
    assert.equal(failure.outcomeUncertain, true);
  }));

test('a request that times out within the step budget keeps its CDP timeout message', async () =>
  fixture(async ({ cdp, read }) => {
    cdp.send = async (method, params, sessionId, options) => {
      throw new Error(`CDP timeout (${options.timeoutMs}ms) for: ${method}`);
    };
    const failure = await failureOf(cdp, read, {
      commandMs: 20,
      steps: [
        {
          op: 'cdp',
          method: 'Runtime.evaluate',
          params: {},
          acknowledge: true,
          timeoutMs: 5000,
        },
      ],
    });
    assert.match(failure.error, /CDP timeout \(20ms\) for: Runtime\.evaluate/);
  }));

test('a missed text wait names the text it waited for', async () =>
  fixture(async ({ cdp, read }) => {
    pageReporting(cdp, {});
    const failure = await failureOf(cdp, read, {
      steps: [{ op: 'wait', value: 'Prompt cache ready', timeoutMs: 200 }],
    });
    assert.match(failure.error, /WAIT_TIMEOUT/);
    assert.match(failure.error, /Prompt cache ready/);
    // The stated wait is the time waited: the step keeps part of its timeoutMs to report.
    assert.ok(statedWaitMs(failure.error) < 200, failure.error);
  }));

// A selector wait whose setup reads are slow: the wait loop starts late, so measured from its own start it would
// run past the step deadline and the first read after it fails as a generic deadline error.
test('a selector wait on a slow page fails with WAIT_TIMEOUT naming the target, not the step deadline', async () =>
  fixture(async ({ cdp, read }) => {
    pageReporting(cdp, { found: false, visible: false, canOperate: false });
    const reads = cdp.send;
    cdp.send = async (...args) => {
      await new Promise(resolve => setTimeout(resolve, 40));
      return reads(...args);
    };
    const failure = await failureOf(cdp, read, {
      steps: [{ op: 'wait', selector: '#never', timeoutMs: 300 }],
    });
    assert.match(failure.error, /WAIT_TIMEOUT/);
    assert.match(failure.error, /#never/);
    assert.doesNotMatch(failure.error, /step deadline/);
  }));

test('a step deadline hit before a click finds its target still names the deadline', async () =>
  fixture(async ({ cdp, read }) => {
    pageReporting(cdp, { found: false, visible: false, canOperate: false });
    const reads = cdp.send;
    cdp.send = async (...args) => {
      await new Promise(resolve => setTimeout(resolve, 120));
      return reads(...args);
    };
    const failure = await failureOf(cdp, read, {
      steps: [
        { op: 'act', action: 'click', selector: '#never', timeoutMs: 100 },
      ],
    });
    assert.match(failure.error, /step deadline|step budget/);
  }));

/** @type {Array<[string, object, object, RegExp, RegExp]>} */
const causeCases = [
  [
    'a verify mismatch',
    { op: 'act', action: 'select', selector: '#status', value: 'In progress' },
    {
      operation: 'selected',
      selectedOption: { value: 'doing', label: 'In progress' },
      state: {
        selected: 'To do',
        selectedOptions: [{ value: 'todo', label: 'To do' }],
      },
    },
    /VERIFY_MISMATCH.*inspect the actual and expected state/s,
    /DOM_ACTION|DOM_INPUT|action:"type"|retry/i,
  ],
  [
    'a click with no visible effect and a missed after.text',
    {
      op: 'act',
      action: 'click',
      selector: '#go',
      after: { text: 'Route: #route-a' },
      timeoutMs: 200,
    },
    { operation: 'clicked' },
    /NO_VISIBLE_EFFECT.*after\.text.*timeoutMs/s,
    /DOM_WAIT_TEXT|DOM_SETTLE_MS/,
  ],
];

for (const [name, step, details, cause, forbidden] of causeCases)
  test(`${name} reports its cause with step fields, not env vars`, async () =>
    fixture(async ({ cdp, read }) => {
      pageReporting(cdp, details);
      const failure = await failureOf(cdp, read, { steps: [step] });
      assert.match(failure.error, cause);
      assert.doesNotMatch(failure.error, forbidden);
      if (step.action === 'select') {
        const expected = JSON.parse(
          failure.error.match(/expected=(\{.*\}) —/s)[1]
        );
        assert.deepEqual(expected.selectedOptions, [details.selectedOption]);
        assert.deepEqual(expected.got, details.state.selectedOptions);
      }
    }));

// The rating's case: `act` on a selector that matches nothing. The one-line error names the target and
// why it failed, so the caller does not need the saved dom-step file to learn which step target missed.
test('an act step whose selector matches nothing names the selector and the cause', async () =>
  fixture(async ({ cdp, read }) => {
    pageReporting(cdp, { found: false, visible: false, canOperate: false });
    const result = await failureOf(cdp, read, {
      steps: [
        {
          op: 'act',
          action: 'click',
          selector: '#no-such-button',
          timeoutMs: 300,
        },
      ],
    });
    assert.match(result.error, /"selector:#no-such-button"/);
    assert.match(result.error, /not found/);
    assert.match(result.error, /not found within \d+ms/);
    assert.doesNotMatch(result.error, /DOM action or wait failed/);
    assert.doesNotMatch(result.error, /\n/);
  }));

// A target found but refused for its kind reports that refusal, again naming the target.
test('an act step refused for the target kind names the target and the refusal', async () =>
  fixture(async ({ cdp, read }) => {
    pageReporting(cdp, { operation: 'not-checkable', role: 'button' });
    const result = await failureOf(cdp, read, {
      steps: [{ op: 'act', action: 'check', selector: '#go', timeoutMs: 300 }],
    });
    assert.match(result.error, /"selector:#go"/);
    assert.match(result.error, /DOM_NOT_CHECKABLE button/);
    assert.doesNotMatch(result.error, /DOM action or wait failed/);
  }));

test('a missed selector wait states the time it waited, never more than the step took', async () =>
  fixture(async ({ cdp, read }) => {
    pageReporting(cdp, { found: false, visible: false, canOperate: false });
    const { result, stepMs } = await stepRun(cdp, read, {
      steps: [{ op: 'wait', selector: '#never', timeoutMs: 600 }],
    });
    const waited = statedWaitMs(result.failure.error);
    assert.ok(waited > 0, result.failure.error);
    assert.ok(waited <= stepMs, `${waited}ms stated, step took ${stepMs}ms`);
  }));

test('a selector wait stopped early by the page states the time it waited and why', async () =>
  fixture(async ({ cdp, read }) => {
    pageReporting(cdp, { found: false, visible: false, canOperate: false });
    const reads = cdp.send;
    const reason = 'target is inside a closed <dialog>';
    cdp.send = async (method, params, ...rest) =>
      params?.expression?.includes('dialog:not([open])')
        ? { result: { value: { bodyLen: 12, reason } } }
        : reads(method, params, ...rest);
    const { result, stepMs } = await stepRun(cdp, read, {
      steps: [{ op: 'wait', selector: '#in-dialog', timeoutMs: 3000 }],
    });
    const waited = statedWaitMs(result.failure.error);
    assert.ok(result.failure.error.includes(reason), result.failure.error);
    assert.ok(waited > 0, result.failure.error);
    assert.ok(waited <= stepMs, `${waited}ms stated, step took ${stepMs}ms`);
  }));

test('a missed after.text states the time it waited, never more than the step took', async () =>
  fixture(async ({ cdp, read }) => {
    pageReporting(cdp, { operation: 'clicked' });
    const { result, stepMs } = await stepRun(cdp, read, {
      steps: [
        {
          op: 'act',
          action: 'click',
          selector: '#go',
          after: { text: 'Saved' },
          timeoutMs: 600,
        },
      ],
    });
    const waited = statedWaitMs(result.failure.error);
    assert.ok(waited > 0, result.failure.error);
    assert.ok(waited <= stepMs, `${waited}ms stated, step took ${stepMs}ms`);
  }));

test('a found selector wait saves how long it waited', async () =>
  fixture(async ({ cdp, read }) => {
    pageReporting(cdp, { waitTextMatches: true });
    const { result, stepMs } = await stepRun(cdp, read, {
      steps: [{ op: 'wait', selector: '#ready', timeoutMs: 600 }],
    });
    assert.equal(result.ok, true, JSON.stringify(result.failure));
    const saved = read('dom-step-1.json');
    assert.equal(saved.found, true);
    assert.ok(Number.isSafeInteger(saved.ms), JSON.stringify(saved));
    assert.ok(saved.ms <= stepMs, `${saved.ms}ms saved, step took ${stepMs}ms`);
  }));
