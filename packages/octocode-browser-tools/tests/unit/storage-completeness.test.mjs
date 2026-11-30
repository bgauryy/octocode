import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { runInNewContext } from 'node:vm';
import { run } from '../../dist/engine/cdp-checks/storage-dump-check.mjs';
import { dumpIndexedDb } from '../../dist/engine/cdp-checks/storage-idb.mjs';

async function dump(overrides, check) {
  const outputDir = mkdtempSync(join(tmpdir(), 'storage-completeness-'));
  const handlers = new Map();
  const previousExit = process.exitCode;
  const cdp = {
    outputDir,
    targetInfo: { id: 'page' },
    on(event, handler) {
      handlers.set(event, handler);
    },
    off(event) {
      handlers.delete(event);
    },
    async send(method, params) {
      const changed = await overrides(method, params, handlers);
      if (changed !== undefined) return changed;
      if (method === 'Page.getFrameTree')
        return {
          frameTree: {
            frame: {
              id: 'root',
              url: 'https://app.test/',
              securityOrigin: 'https://app.test',
            },
          },
        };
      if (method === 'Storage.getStorageKeyForFrame')
        return { storageKey: 'https://app.test/' };
      if (method === 'DOMStorage.getDOMStorageItems') return { entries: [] };
      if (method === 'IndexedDB.requestDatabaseNames')
        return { databaseNames: [] };
      if (method === 'CacheStorage.requestCacheNames')
        return { caches: [{ cacheId: 'c', cacheName: 'assets' }] };
      if (method === 'CacheStorage.requestEntries')
        return { cacheDataEntries: [], returnCount: 0 };
      if (method === 'Network.getCookies') return { cookies: [] };
      if (method === 'Runtime.evaluate')
        return {
          result: { value: { origin: 'https://app.test', registrations: [] } },
        };
      return {};
    },
  };
  try {
    await run(cdp);
    await check(
      JSON.parse(readFileSync(join(outputDir, 'storage-dump.json'), 'utf8')),
      handlers
    );
  } finally {
    process.exitCode = previousExit;
    rmSync(outputDir, { recursive: true, force: true });
  }
}

test('cache inventory uses returnCount to walk all provider pages', async () => {
  let expected;
  const offsets = [];
  await dump(
    (method, params) => {
      if (method !== 'CacheStorage.requestEntries') return undefined;
      expected ??= params.pageSize + 1;
      offsets.push(params.skipCount);
      const size = Math.min(params.pageSize, expected - params.skipCount);
      return {
        returnCount: expected,
        cacheDataEntries: Array.from({ length: size }, (_, i) => ({
          requestURL: `https://app.test/${params.skipCount + i}`,
          requestMethod: 'GET',
        })),
      };
    },
    result => {
      assert.equal(result.cacheStorage[0].entries.length, expected);
      assert.equal(offsets.length, 2);
      assert.equal(result.complete, true);
    }
  );
});

test('empty cache page before returnCount is an incomplete capture', async () =>
  dump(
    method =>
      method === 'CacheStorage.requestEntries'
        ? { cacheDataEntries: [], returnCount: 1 }
        : undefined,
    result => {
      assert.equal(result.complete, false);
      assert.match(result.errors[0].error, /progress/);
    }
  ));

test('service-worker registrations use exact origins and release listeners', async () =>
  dump(
    (method, _params, handlers) => {
      if (method === 'ServiceWorker.enable')
        handlers.get('ServiceWorker.workerRegistrationUpdated')?.({
          registrations: [
            { registrationId: 'mine', scopeURL: 'https://app.test/path' },
            {
              registrationId: 'other',
              scopeURL: 'https://app.test.attacker.test/',
            },
            { registrationId: 'invalid', scopeURL: 'not a URL' },
          ],
        });
      if (method === 'Runtime.evaluate')
        return {
          result: {
            value: {
              origin: 'https://app.test',
              registrations: [
                { scopeURL: 'https://app.test/path', versions: [] },
                { scopeURL: 'https://app.test.attacker.test/', versions: [] },
                { scopeURL: 'not a URL', versions: [] },
              ],
            },
          },
        };
      return undefined;
    },
    (result, handlers) => {
      assert.deepEqual(
        result.serviceWorkers.map(r => r.scopeURL),
        ['https://app.test/path']
      );
      assert.equal(
        result.serviceWorkers[0].registrationId,
        null,
        'same scope without page ownership is not enough to identify a storage partition'
      );
      assert.equal(handlers.size, 0);
    }
  ));

test('worker inventory awaits the page storage-partition API without requiring CDP replay', async () =>
  dump(
    async (method, params) => {
      if (method !== 'Runtime.evaluate') return undefined;
      assert.equal(params.awaitPromise, true);
      const active = {
        scriptURL: 'https://app.test/sw.js',
        state: 'activated',
      };
      const value = await runInNewContext(params.expression, {
        location: { origin: 'https://app.test' },
        navigator: {
          serviceWorker: {
            getRegistrations: async () => {
              await new Promise(setImmediate);
              return [
                {
                  scope: 'https://app.test/',
                  active,
                  waiting: null,
                  installing: null,
                },
              ];
            },
          },
        },
      });
      return { result: { value } };
    },
    result => {
      assert.equal(result.complete, true);
      assert.deepEqual(result.serviceWorkers, [
        {
          scopeURL: 'https://app.test/',
          registrationId: null,
          versions: [
            {
              scriptURL: 'https://app.test/sw.js',
              status: 'activated',
              runningStatus: null,
              role: 'active',
            },
          ],
        },
      ]);
    }
  ));

/** @type {Array<[string, object, RegExp]>} */
const workerFailures = [
  [
    'unavailable API',
    { exceptionDetails: { text: 'Service worker API unavailable' } },
    /API unavailable/,
  ],
  [
    'changed origin',
    { result: { value: { origin: 'https://other.test', registrations: [] } } },
    /origin changed/,
  ],
  [
    'missing inventory',
    { result: { value: { origin: 'https://app.test' } } },
    /inventory/,
  ],
];
for (const [name, response, error] of workerFailures)
  test(`worker ${name} cannot report a complete storage capture`, async () =>
    dump(
      method => (method === 'Runtime.evaluate' ? response : undefined),
      result => {
        assert.equal(result.complete, false);
        assert.equal(result.errors[0].area, 'serviceWorkers');
        assert.match(result.errors[0].error, error);
      }
    ));

function indexedDb(onData, metadata = 5, remote) {
  return {
    async send(method, params) {
      if (method === 'IndexedDB.requestDatabaseNames')
        return { databaseNames: ['db'] };
      if (method === 'IndexedDB.requestDatabase')
        return {
          databaseWithObjectStores: {
            name: 'db',
            objectStores: [{ name: 'store', indexes: [] }],
          },
        };
      if (method === 'IndexedDB.getMetadata') {
        if (metadata === null) throw new Error('unsupported');
        return { entriesCount: metadata };
      }
      if (method === 'IndexedDB.requestData') return onData(params);
      if (method === 'Runtime.callFunctionOn') return remote;
      return {};
    },
  };
}

test('IndexedDB count fallback rejects a page that cannot advance', async () => {
  let calls = 0;
  const cdp = indexedDb(() => {
    if (++calls > 1) throw new Error('test guard: repeated empty page');
    return { objectStoreDataEntries: [], hasMore: true };
  }, null);
  await assert.rejects(dumpIndexedDb(cdp, {}, 0, false), /progress/);
  assert.equal(calls, 1);
});

test('IndexedDB requested records continue over short provider pages', async () => {
  const cdp = indexedDb(({ skipCount }) => ({
    objectStoreDataEntries: [
      { key: { value: skipCount }, value: { value: `row-${skipCount}` } },
    ],
    hasMore: skipCount < 4,
  }));
  const [db] = await dumpIndexedDb(cdp, {}, 5, true);
  assert.deepEqual(
    db.objectStores[0].records.map(r => r.key),
    [0, 1, 2, 3, 4]
  );
});

test('unavailable optional CDP metadata does not hide page registrations', async () =>
  dump(
    method => {
      if (method === 'ServiceWorker.enable')
        throw new Error('CDP domain unavailable');
      if (method === 'Runtime.evaluate')
        return {
          result: {
            value: {
              origin: 'https://app.test',
              registrations: [{ scopeURL: 'https://app.test/', versions: [] }],
            },
          },
        };
      return undefined;
    },
    (result, handlers) => {
      assert.equal(result.complete, true);
      assert.equal(result.serviceWorkers.length, 1);
      assert.equal(result.serviceWorkers[0].registrationId, null);
      assert.equal(handlers.size, 0);
    }
  ));

test('worker CDP enrichment requires a version controlling the selected page', async () =>
  dump(
    (method, _params, handlers) => {
      if (method === 'ServiceWorker.enable') {
        handlers.get('ServiceWorker.workerRegistrationUpdated')?.({
          registrations: [
            { registrationId: 'owned', scopeURL: 'https://app.test/' },
          ],
        });
        handlers.get('ServiceWorker.workerVersionUpdated')?.({
          versions: [
            {
              versionId: 'v',
              registrationId: 'owned',
              controlledClients: ['page'],
              scriptURL: 'https://app.test/sw.js',
              status: 'activated',
              runningStatus: 'running',
            },
          ],
        });
      }
      if (method === 'Runtime.evaluate')
        return {
          result: {
            value: {
              origin: 'https://app.test',
              registrations: [
                {
                  scopeURL: 'https://app.test/',
                  versions: [
                    {
                      scriptURL: 'https://app.test/sw.js',
                      status: 'activated',
                      role: 'active',
                    },
                  ],
                },
              ],
            },
          },
        };
      return undefined;
    },
    result => {
      assert.equal(result.complete, true);
      assert.equal(result.serviceWorkers[0].registrationId, 'owned');
      assert.equal(
        result.serviceWorkers[0].versions[0].runningStatus,
        'running'
      );
    }
  ));

test('unserializable IndexedDB objects fail instead of returning their description as evidence', async () => {
  const cdp = indexedDb(
    () => ({
      objectStoreDataEntries: [
        {
          key: { value: 1 },
          value: { objectId: 'obj', description: 'Object' },
        },
      ],
      hasMore: false,
    }),
    1,
    { exceptionDetails: { text: 'Object could not be returned by value' } }
  );
  await assert.rejects(
    dumpIndexedDb(cdp, {}, 1, true),
    /serializ|returned by value/
  );
});
