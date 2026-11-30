import test from 'node:test';
import assert from 'node:assert/strict';
import { pageOps } from '../../dist/engine/cdp-checks/plan-page-ops.mjs';
import { navigateTab } from '../../dist/engine/cdp-runner-targets.mjs';

const OLD = 'https://fixture.test/old';
const NEXT = 'https://fixture.test/next';
const navigation = { frameId: 'main', loaderId: 'new-document' };

function page(onNavigate) {
  const handlers = new Map();
  let url = OLD;
  let reads = 0;
  const target = {
    targetInfo: { id: 'page', url },
    on(event, handler) {
      if (!handlers.has(event)) handlers.set(event, new Set());
      handlers.get(event).add(handler);
    },
    off(event, handler) {
      handlers.get(event)?.delete(handler);
    },
    async send(method) {
      if (method === 'Page.navigate') return onNavigate(control);
      if (method === 'Runtime.evaluate') {
        reads++;
        return { result: { value: methodResult() } };
      }
      return {};
    },
  };
  let methodResult = () => ({ ready: true, url, matched: true });
  const control = {
    target,
    emit(event, params) {
      for (const handler of handlers.get(event) ?? []) handler(params);
    },
    arrive() {
      url = NEXT;
    },
    reads: () => reads,
    readUrl() {
      methodResult = () => url;
    },
    listeners: () =>
      [...handlers.values()].reduce((sum, rows) => sum + rows.size, 0),
  };
  return control;
}

async function goto(control) {
  const row = { startedAt: new Date().toISOString() };
  await pageOps.goto(
    { log() {} },
    {
      target: control.target,
      step: { op: 'goto', url: NEXT },
      timeout: 1000,
      row,
    }
  );
  assert.equal(control.listeners(), 0, 'navigation listeners must be released');
  return row;
}

for (const eventOrder of ['before reply', 'after reply'])
  test(`goto ignores a prior document commit ${eventOrder}`, async () => {
    const control = page(c => {
      const stale = () =>
        c.emit('Page.frameNavigated', {
          frame: { id: 'main', loaderId: 'old-document', url: OLD },
        });
      if (eventOrder === 'before reply') stale();
      else queueMicrotask(stale);
      setImmediate(() => {
        c.arrive();
        c.emit('Page.frameNavigated', {
          frame: { id: 'main', loaderId: navigation.loaderId, url: NEXT },
        });
      });
      return navigation;
    });
    assert.equal((await goto(control)).condition.url, NEXT);
  });

test('goto accepts its own commit before the navigation response', async () => {
  const control = page(c => {
    c.arrive();
    c.emit('Page.frameNavigated', {
      frame: { id: 'main', loaderId: navigation.loaderId, url: NEXT },
    });
    return navigation;
  });
  assert.equal((await goto(control)).condition.url, NEXT);
});

test('open waits for the requested document load instead of an older load event', async () => {
  const control = page(c => {
    c.emit('Page.loadEventFired', {});
    c.emit('Page.lifecycleEvent', {
      frameId: 'main',
      loaderId: 'old-document',
      name: 'load',
    });
    setImmediate(() => {
      c.arrive();
      c.emit('Page.lifecycleEvent', { ...navigation, name: 'load' });
      c.emit('Page.loadEventFired', {});
    });
    return navigation;
  });
  control.readUrl();
  assert.equal(await navigateTab(control.target, NEXT, () => {}), NEXT);
  assert.equal(control.listeners(), 0);
});

test('same-document navigation completes without waiting for a new load event', async () => {
  let readsBeforeUnrelatedLoad;
  const control = page(c => {
    c.arrive();
    setImmediate(() => {
      readsBeforeUnrelatedLoad = c.reads();
      c.emit('Page.loadEventFired', {});
    });
    return { frameId: 'main' };
  });
  control.readUrl();
  await navigateTab(control.target, NEXT, () => {});
  await new Promise(setImmediate);
  assert.equal(
    readsBeforeUnrelatedLoad,
    1,
    'the URL was read without a new load event'
  );
  assert.equal(control.listeners(), 0);
});

test('navigation failure removes event listeners', async () => {
  const control = page(() => ({ ...navigation, errorText: 'net::ERR_FAILED' }));
  await assert.rejects(goto(control), /net::ERR_FAILED/);
  assert.equal(control.listeners(), 0);
  await assert.rejects(
    navigateTab(control.target, NEXT, () => {}),
    /net::ERR_FAILED/
  );
  assert.equal(control.listeners(), 0);
});

// Script collection must not leave a load listener or timeout behind when it only
// reads the current document, or when navigation fails.
const { loadAndSettle } =
  await import('../../dist/engine/cdp-checks/script-collect.mjs');
const { navigateAndWait } =
  await import('../../dist/engine/cdp-checks/evidence-io.mjs');

test('script collection without navigation leaves no pending page listener', async () => {
  const control = page(() => {
    throw new Error('unexpected navigation');
  });
  try {
    await loadAndSettle(control.target, {}, new Map());
    assert.equal(control.listeners(), 0);
  } finally {
    control.emit('Page.loadEventFired', {});
  }
});

test('script collection reports a refused navigation and releases listeners', async () => {
  const control = page(c => {
    setImmediate(() => c.emit('Page.loadEventFired', {}));
    return { ...navigation, errorText: 'net::ERR_NAME_NOT_RESOLVED' };
  });
  try {
    await assert.rejects(
      loadAndSettle(control.target, { url: NEXT }, new Map()),
      /ERR_NAME_NOT_RESOLVED/
    );
    assert.equal(control.listeners(), 0);
  } finally {
    control.emit('Page.loadEventFired', {});
  }
});

test('same-document script navigation preserves scripts already replayed by Debugger.enable', async () => {
  const control = page(c => {
    c.arrive();
    setImmediate(() => c.emit('Page.loadEventFired', {}));
    return { frameId: 'main' };
  });
  const scripts = new Map([['script-1', { scriptId: 'script-1' }]]);
  try {
    await loadAndSettle(control.target, { url: NEXT }, scripts);
    assert.equal(scripts.has('script-1'), true);
    assert.equal(control.listeners(), 0);
  } finally {
    control.emit('Page.loadEventFired', {});
  }
});

test('script load timeout is a failed readiness check', async () => {
  const control = page(() => navigation);
  try {
    await assert.rejects(
      loadAndSettle(control.target, { url: NEXT }, new Map(), 0),
      /load.*timeout/i
    );
    assert.equal(control.listeners(), 0);
  } finally {
    control.emit('Page.loadEventFired', {});
  }
});

test('evidence capture waits for its document rather than an older load', async () => {
  let loadedCurrent = false;
  const control = page(c => {
    c.emit('Page.loadEventFired', {});
    c.emit('Page.lifecycleEvent', {
      frameId: 'main',
      loaderId: 'old-document',
      name: 'load',
    });
    setImmediate(() => {
      loadedCurrent = true;
      c.emit('Page.lifecycleEvent', { ...navigation, name: 'load' });
    });
    return navigation;
  });
  assert.deepEqual(await navigateAndWait(control.target, NEXT), {
    loaded: true,
  });
  assert.equal(loadedCurrent, true);
  assert.equal(control.listeners(), 0);
});

test('reload script capture ignores the old document load and replaces its scripts', async () => {
  const control = page(() => {
    throw new Error('unexpected navigate');
  });
  const send = control.target.send;
  const scripts = new Map([['old-script', { scriptId: 'old-script' }]]);
  control.target.send = async method => {
    if (method === 'Page.getFrameTree')
      return { frameTree: { frame: { id: 'main', loaderId: 'old-document' } } };
    if (method === 'Page.reload') {
      control.emit('Page.lifecycleEvent', {
        frameId: 'main',
        loaderId: 'old-document',
        name: 'load',
      });
      setImmediate(() => {
        scripts.set('new-script', { scriptId: 'new-script' });
        control.emit('Page.lifecycleEvent', { ...navigation, name: 'load' });
        control.emit('Page.loadEventFired', {});
      });
      return {};
    }
    return send(method);
  };
  await loadAndSettle(control.target, { reload: true }, scripts);
  assert.deepEqual([...scripts.keys()], ['new-script']);
  assert.equal(control.listeners(), 0);
});

test('an unconfirmed goto marks the mutation outcome uncertain', async () => {
  const control = page(() => navigation);
  await assert.rejects(
    pageOps.goto(
      { log() {} },
      {
        target: control.target,
        step: { op: 'goto', url: NEXT },
        timeout: 0,
        row: { startedAt: new Date().toISOString() },
      }
    ),
    error => {
      assert.match(error.message, /did not commit/);
      assert.equal(error.outcomeUncertain, true);
      return true;
    }
  );
  assert.equal(control.listeners(), 0);
});
