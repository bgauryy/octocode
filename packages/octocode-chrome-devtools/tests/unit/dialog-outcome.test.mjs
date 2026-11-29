import test from 'node:test';
import assert from 'node:assert/strict';
import { createDomOperations } from '../../dist/engine/cdp-checks/dom-operations-check.mjs';
import { fixture } from './plan-fixture.mjs';

test('a rejected dialog response fails the action and never reports accepted', async () => {
  await fixture(async ({ cdp, emit }) => {
    cdp.targetInfo = { id: 'page', type: 'page', url: 'https://fixture.test' };
    cdp.send = async (method, params) => {
      if (method === 'Page.handleJavaScriptDialog')
        throw new Error('dialog response refused');
      if (method === 'DOM.getDocument') return { root: { nodeId: 1 } };
      if (method === 'DOM.querySelectorAll') return { nodeIds: [2] };
      if (method === 'DOM.resolveNode')
        return { object: { objectId: 'button' } };
      if (method === 'Runtime.evaluate') {
        return { result: { value: { ready: 'complete', content: true } } };
      }
      if (method === 'Runtime.callFunctionOn') {
        if (params.functionDeclaration.includes('checkElement(this')) {
          emit('Page.javascriptDialogOpening', {
            type: 'confirm',
            message: 'Continue?',
          });
          return {
            result: {
              value: {
                found: true,
                visible: true,
                operation: 'clicked',
                location: 'https://fixture.test',
              },
            },
          };
        }
        return {
          result: {
            value: {
              url: 'https://fixture.test',
              connected: true,
              mutations: 1,
            },
          },
        };
      }
      return {};
    };
    const result = await createDomOperations({
      input: 'js',
      steps: [{ action: 'click', selector: '#confirm' }],
      dialog: 'accept',
      diff: false,
      settleMs: 0,
    }).run(cdp);
    assert.equal(result.ok, false);
    const details = result.results[0].details;
    assert.notEqual(details.effects.dialog.accepted, true);
    assert.equal(details.outcomeUncertain, true);
    assert.match(details.error, /dialog response refused/);
  });
});
