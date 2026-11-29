import test from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { isAbsolute, join, relative, sep } from 'node:path';
import {
  originalPositionFor,
  parseSourceMap,
  readScriptMapText,
  createSourceMapResolver,
} from '../../dist/engine/sourcemap-resolver.mjs';
import {
  confinedPath,
  fileStem,
  sanitizeSourcePath,
} from '../../dist/engine/cdp-checks/script-source-paths.mjs';
import { handMap } from './source-map-fixture.mjs';
import { parsePositions } from '../../dist/engine/cdp-checks/source-map-check.mjs';

test('forward lookup maps known generated positions to known originals', () => {
  const parsed = parseSourceMap(JSON.stringify(handMap));
  // generated line is 0-based here; the recipe passes line - 1.
  assert.deepEqual(originalPositionFor(parsed, 0, 0), {
    sourceIndex: 0,
    source: 'src/a.ts',
    line: 1,
    col: 0,
    name: null,
  });
  assert.deepEqual(originalPositionFor(parsed, 0, 12), {
    sourceIndex: 0,
    source: 'src/a.ts',
    line: 3,
    col: 4,
    name: 'foo',
  });
  assert.deepEqual(originalPositionFor(parsed, 1, 3), {
    sourceIndex: 1,
    source: 'src/b.ts',
    line: 6,
    col: 2,
    name: null,
  });
  assert.equal(originalPositionFor(parsed, 2, 0), null);
});

test('malformed maps are named, not decoded', () => {
  assert.throws(() => parseSourceMap('nope'), /Malformed.*JSON/);
  assert.throws(() => parseSourceMap('{"sources":[]}'), /Malformed/);
  assert.throws(
    () => parseSourceMap('{"sources":["a"],"mappings":"!!"}'),
    /Malformed/
  );
  assert.throws(() => parseSourceMap('{"sections":{}}'), /Malformed/);
});

// A refused or local map never reaches the session.
const noSession = {
  send() {
    throw new Error('session must not be used');
  },
};

test('data: URI maps decode locally; a foreign-origin map is refused without a fetch', async () => {
  const text = JSON.stringify(handMap);
  const b64 = `data:application/json;base64,${Buffer.from(text).toString('base64')}`;
  assert.equal(
    await readScriptMapText(noSession, b64, 'http://127.0.0.1:1/a.js'),
    text
  );
  const plain = `data:application/json,${encodeURIComponent(text)}`;
  assert.equal(await readScriptMapText(noSession, plain, ''), text);
  await assert.rejects(
    readScriptMapText(
      noSession,
      'http://other.invalid/a.map',
      'http://127.0.0.1:1/a.js'
    ),
    /Refused.*origin/
  );
  await assert.rejects(readScriptMapText(noSession, 'a.js.map', ''), /Refused/);
});

test('external maps use the script origin and supplied frame, preserve every streamed byte, and close the handle', async () => {
  const text = JSON.stringify({
    ...handMap,
    sourcesContent: ['Unicode source: 𐐀', 'b'],
  });
  const bytes = Buffer.from(text);
  const split = bytes.indexOf(Buffer.from('𐐀')) + 2;
  const parts = [bytes.subarray(0, split), bytes.subarray(split)];
  const sent = [];
  const cdp = {
    send: async (method, params) => {
      sent.push({ method, params });
      if (method === 'Network.loadNetworkResource')
        return { resource: { success: true, stream: 'map-stream' } };
      if (method === 'IO.read')
        return {
          data: parts.shift().toString('base64'),
          base64Encoded: true,
          eof: parts.length === 0,
        };
      return {};
    },
  };
  assert.equal(
    await readScriptMapText(
      cdp,
      'maps/app.js.map',
      'https://fixture.test/dist/app.js',
      'child-frame'
    ),
    text
  );
  assert.deepEqual(sent[0], {
    method: 'Network.loadNetworkResource',
    params: {
      frameId: 'child-frame',
      url: 'https://fixture.test/dist/maps/app.js.map',
      options: { disableCache: false, includeCredentials: true },
    },
  });
  assert.deepEqual(sent.at(-1), {
    method: 'IO.close',
    params: { handle: 'map-stream' },
  });
});

test('saved source paths can never escape the output dir', () => {
  const root = join('/tmp', 'out', 'sources');
  const hostile = [
    '../../etc/passwd',
    '/etc/passwd',
    'webpack://app/../../../secret',
    'C:\\Windows\\system32\\x',
    '..\\..\\boot.ini',
    'file:///etc/shadow',
    '....//x',
    '',
    '..',
  ];
  hostile.forEach((source, i) => {
    const safe = sanitizeSourcePath(source, i);
    assert.ok(!isAbsolute(safe), safe);
    assert.ok(!safe.split('/').includes('..'), safe);
    const target = confinedPath(root, safe);
    assert.ok(target, safe);
    const rel = relative(root, target);
    assert.ok(!rel.startsWith('..') && !isAbsolute(rel), `${source} -> ${rel}`);
  });
  assert.equal(confinedPath(root, '../x'), null);
  assert.equal(confinedPath(root, '..'), null);
  assert.ok(fileStem('http://h/a/b/app.js?x=1', 'f') === 'app.js');
  assert.ok(!fileStem('../..', 'fb').includes(sep));
});

test('position lists parse l:c pairs and report bad entries', () => {
  assert.deepEqual(parsePositions('1:0, 3:14'), {
    ok: [
      { line: 1, column: 0 },
      { line: 3, column: 14 },
    ],
    bad: [],
  });
  assert.deepEqual(parsePositions('0:1,x,2-3').bad, ['0:1', 'x', '2-3']);
  assert.deepEqual(
    parsePositions('1:9007199254740993,9007199254740993:0').bad,
    ['1:9007199254740993', '9007199254740993:0']
  );
});

test('unmapped segments stop an earlier mapping until the next mapped segment', () => {
  const parsed = parseSourceMap(
    JSON.stringify({
      version: 3,
      sources: ['src.ts'],
      names: [],
      mappings: 'AAAA,K,KAAA',
    })
  );
  assert.equal(originalPositionFor(parsed, 0, 4).source, 'src.ts');
  assert.equal(originalPositionFor(parsed, 0, 5), null);
  assert.equal(originalPositionFor(parsed, 0, 9), null);
  assert.equal(originalPositionFor(parsed, 0, 10).source, 'src.ts');
});

test('sourceRoot and map URL retain source identity without treating a URL as a local file', () => {
  const map = {
    version: 3,
    sources: ['main.ts'],
    names: [],
    mappings: 'AAAA',
    sourceRoot: '../src',
  };
  const parsed = parseSourceMap(
    JSON.stringify(map),
    'https://fixture.test/dist/maps/app.js.map'
  );
  assert.equal(parsed.sources[0], '../src/main.ts');
  assert.equal(parsed.sourceUrls[0], 'https://fixture.test/dist/src/main.ts');
  const virtual = parseSourceMap(
    JSON.stringify({ ...map, sourceRoot: 'webpack://app/' })
  );
  assert.equal(virtual.sources[0], 'webpack://app/main.ts');
  assert.equal(virtual.sourceUrls[0], 'webpack://app/main.ts');
});

test('valid signed 32-bit VLQ columns do not wrap through JavaScript bitwise arithmetic', () => {
  const column = 2 ** 30 + 13;
  const alphabet =
    'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
  let bits = BigInt(column) * 2n,
    encoded = '';
  do {
    let digit = Number(bits & 31n);
    bits >>= 5n;
    if (bits) digit |= 32;
    encoded += alphabet[digit];
  } while (bits);
  const parsed = parseSourceMap(
    JSON.stringify({
      version: 3,
      sources: ['a.ts'],
      names: [],
      mappings: `AAA${encoded}`,
    })
  );
  assert.equal(originalPositionFor(parsed, 0, 0).col, column);
});

test('malformed segment arity and out-of-range source indexes are refused', () => {
  for (const mappings of ['AA', 'AAA', 'AAAAAA', 'ACAA', 'DAAA'])
    assert.throws(
      () =>
        parseSourceMap(
          JSON.stringify({ version: 3, sources: ['a.ts'], names: [], mappings })
        ),
      /Malformed/,
      mappings
    );
});

test('source-map resolver observes scripts replayed while enabling the Debugger', async () => {
  const cdp = new EventEmitter();
  cdp.send = async method => {
    if (method === 'Debugger.enable')
      cdp.emit('Debugger.scriptParsed', {
        scriptId: 'existing',
        url: 'https://fixture.test/app.js',
        sourceMapURL: `data:application/json,${encodeURIComponent(JSON.stringify(handMap))}`,
      });
    return {};
  };
  const resolver = await createSourceMapResolver(cdp);
  await resolver.settle();
  assert.equal(resolver.hasMap('existing'), true);
  assert.equal(resolver.resolve('existing', 0, 0).source, 'src/a.ts');
});

test('source-map resolver loads a child-frame map in the frame named by Chrome', async () => {
  const cdp = new EventEmitter();
  let loadedFrame;
  cdp.send = async (method, params) => {
    if (method === 'Page.getFrameTree')
      return { frameTree: { frame: { id: 'main-frame' } } };
    if (method === 'Network.loadNetworkResource') {
      loadedFrame = params.frameId;
      return { resource: { success: true, stream: 'child-map' } };
    }
    if (method === 'IO.read')
      return { data: JSON.stringify(handMap), eof: true };
    return {};
  };
  const resolver = await createSourceMapResolver(cdp);
  cdp.emit('Debugger.scriptParsed', {
    scriptId: 'child',
    url: 'https://fixture.test/child.js',
    sourceMapURL: 'child.js.map',
    executionContextId: 2,
    executionContextAuxData: { frameId: 'child-frame' },
  });
  await resolver.settle();
  assert.equal(loadedFrame, 'child-frame');
  assert.equal(resolver.hasMap('child'), true);
});
