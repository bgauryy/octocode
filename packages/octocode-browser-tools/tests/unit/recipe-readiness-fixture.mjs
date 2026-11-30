// One recipe per process: recipe options and the mocked clock cannot leak across tests.
import { mock } from 'node:test';
import { mkdtempSync, readFileSync, rmSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
const [recipe, scenario, moduleDir] = process.argv.slice(2);
const { run } = await import(pathToFileURL(join(moduleDir, `${recipe}.mjs`)));
const outputDir = mkdtempSync(join(tmpdir(), 'recipe-ready-'));
const handlers = new Map();
const clockStart = 100000;
mock.timers.enable({ apis: ['setTimeout', 'Date'], now: clockStart });
const emit = (event, payload) => {
  for (const handler of handlers.get(event) ?? []) handler(payload);
};
const pendingLoads = () =>
  ['Page.loadEventFired', 'Page.lifecycleEvent'].reduce(
    (n, event) => n + (handlers.get(event)?.size ?? 0),
    0
  );
let listenersBeforeUnexpectedLoad = null;
let documentLoaded = scenario === 'same';
let readBeforeDocumentLoad = false;
let navigated = false;
let finishedBeforeDocumentLoad = false;
const cdp = {
  outputDir,
  targetInfo: { id: 'page', url: 'https://fixture.test/' },
  stealthApplied: true,
  on(event, handler) {
    if (!handlers.has(event)) handlers.set(event, new Set());
    handlers.get(event).add(handler);
  },
  off(event, handler) {
    handlers.get(event)?.delete(handler);
  },
  async send(method) {
    if (method === 'Page.navigate') {
      navigated = true;
      if (scenario === 'same') {
        setTimeout(() => {
          listenersBeforeUnexpectedLoad = pendingLoads();
          emit('Page.loadEventFired', {});
        }, 100);
        return { frameId: 'main' };
      }
      emit('Page.loadEventFired', {});
      emit('Page.lifecycleEvent', {
        frameId: 'main',
        loaderId: 'old',
        name: 'load',
      });
      if (scenario === 'stale')
        setTimeout(() => {
          documentLoaded = true;
          emit('Page.lifecycleEvent', {
            frameId: 'main',
            loaderId: 'new',
            name: 'load',
          });
          emit('Page.loadEventFired', {});
        }, 100);
      if (recipe === 'network-conditions-check' && scenario === 'timeout')
        setTimeout(() => {
          documentLoaded = true;
          emit('Page.lifecycleEvent', {
            frameId: 'main',
            loaderId: 'new',
            name: 'load',
          });
        }, 60000);
      return {
        frameId: 'main',
        loaderId: 'new',
        ...(scenario === 'refused'
          ? { errorText: 'net::ERR_NAME_NOT_RESOLVED' }
          : {}),
      };
    }
    if (
      navigated &&
      [
        'Runtime.evaluate',
        'Network.getAllCookies',
        'Profiler.takePreciseCoverage',
        'CSS.stopRuleUsageTracking',
      ].includes(method) &&
      !documentLoaded
    )
      readBeforeDocumentLoad = true;
    if (method === 'Page.getFrameTree')
      return { frameTree: { frame: { id: 'main' } } };
    if (method === 'Page.createIsolatedWorld') return { executionContextId: 1 };
    if (method === 'Network.getAllCookies') return { cookies: [] };
    if (method === 'Profiler.takePreciseCoverage') return { result: [] };
    if (method === 'CSS.stopRuleUsageTracking') return { ruleUsage: [] };
    if (method === 'Runtime.evaluate')
      return {
        result: {
          value: {
            url: 'https://fixture.test/',
            localStorageKeys: [],
            sessionStorageKeys: [],
            webdriver: false,
            userAgent: 'Chrome',
            uaDataPlatform: null,
            worker: null,
            screen: [1, 1],
            outer: [1, 1],
            hasFocus: true,
            pluginCount: 1,
            languageCount: 1,
            chrome: 'object',
            notificationPermission: 'default',
            passed: 0,
            warn: 0,
            failed: 0,
          },
        },
      };
    return {};
  },
};
let completed = false;
let error = null;
const execution = run(cdp)
  .catch(failure => {
    error = failure.message;
  })
  .finally(() => {
    finishedBeforeDocumentLoad = !documentLoaded;
  })
  .then(() => true);
while (!completed) {
  completed = await Promise.race([
    execution,
    new Promise(resolve => setImmediate(() => resolve(false))),
  ]);
  if (!completed) mock.timers.tick(100);
}
// Observe the unrelated load only after completion, if no sampling window advanced to it.
mock.timers.tick(100);
const networkFile = join(outputDir, 'network-conditions.json');
const page = existsSync(networkFile)
  ? JSON.parse(readFileSync(networkFile, 'utf8')).page
  : null;
const result = {
  error,
  pendingLoads: pendingLoads(),
  listenersBeforeUnexpectedLoad,
  readBeforeDocumentLoad,
  finishedBeforeDocumentLoad,
  page,
};
mock.timers.reset();
rmSync(outputDir, { recursive: true, force: true });
process.stdout.write(`\nRECIPE_RESULT ${JSON.stringify(result)}\n`);
process.exit(0);
