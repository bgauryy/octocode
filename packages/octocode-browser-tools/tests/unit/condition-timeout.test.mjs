import test from 'node:test';
import assert from 'node:assert/strict';
import vm from 'node:vm';
import { waitCondition } from '../../dist/engine/cdp-checks/plan-condition.mjs';

const page = value => ({
  send: async () => ({ result: { value } }),
});

test('a condition timeout names the page URL, title and readiness', async () => {
  await assert.rejects(
    waitCondition(
      page({
        ready: true,
        url: 'https://fixture/login',
        title: 'Sign in',
        matched: false,
      }),
      { selector: '#dashboard' },
      150,
      () => {}
    ),
    error => {
      assert.match(error.message, /Condition timed out/);
      assert.match(error.message, /#dashboard/);
      assert.match(error.message, /"https:\/\/fixture\/login"/);
      assert.match(error.message, /"Sign in"/);
      assert.match(error.message, /ready/);
      return true;
    }
  );
});

test('a condition that holds reports the page state without the title', async () => {
  const result = await waitCondition(
    page({
      ready: true,
      url: 'https://fixture/',
      title: 'Home',
      matched: true,
    }),
    { url: 'https://fixture/' },
    150,
    () => {}
  );
  assert.deepEqual(Object.keys(result).sort(), [
    'elapsedMs',
    'matched',
    'ready',
    'url',
  ]);
});

test('a condition timeout before any page read has no page state to name', async () => {
  await assert.rejects(
    waitCondition(
      { send: async () => undefined },
      { text: 'Done' },
      120,
      () => {}
    ),
    /^Error: Condition timed out: \{"text":"Done"\}$/
  );
});

test('after.url matches exact full URLs and resolves relative paths, queries, and hashes on the same origin', async () => {
  const domMock = href => ({
    send: async (_method, { expression }) => ({
      result: {
        value: vm.runInNewContext(expression, {
          URL,
          location: { href },
          document: {
            readyState: 'complete',
            title: 'Checkout',
            body: { innerText: 'Ready' },
            querySelectorAll: () => [],
          },
          getComputedStyle: () => ({}),
        }),
      },
    }),
  });

  const relMatch = await waitCondition(
    domMock('http://127.0.0.1:4321/step2/confirm'),
    { url: '/step2/confirm' },
    100,
    () => {}
  );
  assert.equal(relMatch.matched, true);

  const hashMatch = await waitCondition(
    domMock('http://127.0.0.1:4321/step2#summary'),
    { url: '#summary' },
    100,
    () => {}
  );
  assert.equal(hashMatch.matched, true);

  const localeSubpathMatch = await waitCondition(
    domMock('https://nodejs.org/en/download'),
    { url: '/download' },
    100,
    () => {}
  );
  assert.equal(localeSubpathMatch.matched, true);

  // Full URLs stay exact and never match cross-origin or partial paths.
  await assert.rejects(
    waitCondition(
      domMock('https://evil.example/?next=https://app.example/step2'),
      { url: 'https://app.example/step2' },
      80,
      () => {}
    ),
    /Condition timed out/
  );
});
