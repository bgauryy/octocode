import test from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import {
  createSourceMapResolver,
  originalPositionFor,
  parseSourceMap,
  resolveAndParseSourceMap,
} from '../../dist/engine/sourcemap-resolver.mjs';
import { encodeMappings } from './source-map-fixture.mjs';

const flat = (source, mappings = 'AAAA', extra = {}) => ({
  version: 3,
  sources: [source],
  names: [],
  mappings,
  ...extra,
});
const section = (line, column, map) => ({ offset: { line, column }, map });
const indexed = sections => ({ version: 3, sections });
const parse = map =>
  parseSourceMap(JSON.stringify(map), 'https://fixture.test/maps/app.js.map');

test('indexed sections rebase positions, names and distinct source/content indexes', () => {
  const parsed = parse(
    indexed([
      section(
        0,
        3,
        flat('same.ts', 'AAAAA', {
          sourceRoot: '../first',
          names: ['first'],
          sourcesContent: ['first body'],
        })
      ),
      section(
        2,
        7,
        flat(
          'same.ts',
          encodeMappings([[[1, 0, 4, 6, 0]], [[2, 0, 5, 8, 0]]]),
          {
            sourceRoot: '../second',
            names: ['second'],
            sourcesContent: ['second body'],
          }
        )
      ),
    ])
  );
  assert.deepEqual(parsed.sources, ['../first/same.ts', '../second/same.ts']);
  assert.deepEqual(parsed.sourceUrls, [
    'https://fixture.test/first/same.ts',
    'https://fixture.test/second/same.ts',
  ]);
  assert.deepEqual(parsed.sourcesContent, ['first body', 'second body']);
  assert.deepEqual(parsed.names, ['first', 'second']);
  assert.equal(originalPositionFor(parsed, 0, 2), null);
  assert.equal(originalPositionFor(parsed, 0, 3).name, 'first');
  assert.equal(originalPositionFor(parsed, 2, 7), null);
  assert.deepEqual(originalPositionFor(parsed, 2, 8), {
    sourceIndex: 1,
    source: '../second/same.ts',
    line: 5,
    col: 6,
    name: 'second',
  });
  assert.equal(originalPositionFor(parsed, 3, 1), null);
  assert.equal(originalPositionFor(parsed, 3, 2).line, 6);
});

test('nested section offsets compose first-line columns without inheriting parent map fields', () => {
  const parsed = parse({
    ...indexed([
      section(
        3,
        11,
        indexed([
          section(0, 7, flat('a.ts', 'AAAA')),
          section(2, 5, flat('b.ts', 'AAAA;AACA')),
        ])
      ),
    ]),
    sourceRoot: '/must-not-inherit',
    sourcesContent: ['must-not-inherit'],
    names: ['unused'],
  });
  assert.equal(originalPositionFor(parsed, 3, 17), null);
  assert.equal(originalPositionFor(parsed, 3, 18).source, 'a.ts');
  assert.equal(originalPositionFor(parsed, 5, 4), null);
  assert.equal(originalPositionFor(parsed, 5, 5).source, 'b.ts');
  assert.equal(originalPositionFor(parsed, 6, 0).line, 2);
  assert.deepEqual(parsed.sourceUrls, [
    'https://fixture.test/maps/a.ts',
    'https://fixture.test/maps/b.ts',
  ]);
  assert.deepEqual(parsed.sourcesContent, [null, null]);
  assert.deepEqual(parsed.names, []);
});

test('section boundaries and explicit unmapped segments stop earlier mappings in gaps', () => {
  const parsed = parse(
    indexed([
      section(0, 0, flat('a.ts')),
      section(0, 10, flat('b.ts', 'KAAA,K,KAAA')),
      section(0, 30, indexed([])),
      section(0, 40, indexed([section(0, 5, flat('c.ts'))])),
    ])
  );
  const at = column => originalPositionFor(parsed, 0, column)?.source ?? null;
  assert.deepEqual(
    [9, 10, 14, 15, 19, 20, 24, 25, 29, 30, 40, 44, 45].map(at),
    [
      'a.ts',
      null,
      null,
      'b.ts',
      'b.ts',
      null,
      null,
      'b.ts',
      'b.ts',
      null,
      null,
      null,
      'c.ts',
    ]
  );
});

test('empty indexed maps are valid and equal section boundaries retain last-match lookup', () => {
  assert.deepEqual(parse(indexed([])).sources, []);
  const parsed = parse(
    indexed([section(0, 0, flat('a.ts')), section(0, 0, flat('b.ts'))])
  );
  assert.deepEqual(parsed.sources, ['a.ts', 'b.ts']);
  assert.equal(originalPositionFor(parsed, 0, 0).source, 'b.ts');
});

test('malformed sections, unsorted offsets, overlap and unsafe offset sums are refused', () => {
  const cases = [
    { version: 3, sections: {} },
    indexed([null]),
    indexed([{ map: flat('a.ts') }]),
    indexed([{ offset: { line: 0, column: 0 } }]),
    indexed([section(-1, 0, flat('a.ts'))]),
    indexed([section(0, 0.5, flat('a.ts'))]),
    indexed([section(Number.MAX_SAFE_INTEGER + 1, 0, flat('a.ts'))]),
    indexed([section(1, 0, flat('a.ts')), section(0, 1, flat('b.ts'))]),
    indexed([
      section(0, 0, flat('a.ts', 'AAAA,UAAA')),
      section(0, 9, flat('b.ts')),
    ]),
    indexed([
      section(0, 0, flat('a.ts', 'AAAA;;;AAAA')),
      section(2, 0, indexed([])),
    ]),
    indexed([section(Number.MAX_SAFE_INTEGER, 0, flat('a.ts', ';AAAA'))]),
    indexed([section(0, Number.MAX_SAFE_INTEGER, flat('a.ts', 'CAAA'))]),
    indexed([section(0, 0, { version: 3, sources: ['a.ts'] })]),
  ];
  for (const map of cases)
    assert.throws(() => parse(map), /Malformed/, JSON.stringify(map));
});

test('external section URLs remain explicit unsupported instead of being fetched or ignored', () => {
  for (const extra of [{}, { map: flat('a.ts') }])
    assert.throws(
      () =>
        parse(
          indexed([
            { offset: { line: 0, column: 0 }, url: 'part.map', ...extra },
          ])
        ),
      /URL sections.*not supported/i
    );
});

test('the replayed-script resolver accepts embedded indexed maps', async () => {
  const cdp = new EventEmitter();
  const map = indexed([section(1, 5, flat('source.ts'))]);
  cdp.send = async method => {
    if (method === 'Debugger.enable')
      cdp.emit('Debugger.scriptParsed', {
        scriptId: 'indexed',
        url: 'https://fixture.test/app.js',
        sourceMapURL: `data:application/json,${encodeURIComponent(JSON.stringify(map))}`,
      });
    return {};
  };
  const resolver = await createSourceMapResolver(cdp);
  await resolver.settle();
  assert.equal(resolver.hasMap('indexed'), true);
  assert.equal(resolver.resolve('indexed', 1, 5).source, 'source.ts');
});

test('resolveAndParseSourceMap loads same-origin URL sections, resolves sources relative to each section URL, and integrates with createSourceMapResolver', async () => {
  const resources = new Map([
    [
      'https://fixture.test/maps/index.js.map',
      JSON.stringify(
        indexed([
          { offset: { line: 0, column: 2 }, url: 'chunks/part-a.js.map' },
          {
            offset: { line: 3, column: 4 },
            url: `data:application/json,${encodeURIComponent(
              JSON.stringify(
                flat('inline.ts', 'AAAAA', {
                  names: ['inlineFn'],
                  sourcesContent: ['const inlineFn = 1;'],
                })
              )
            )}`,
          },
          { offset: { line: 5, column: 0 }, url: 'chunks/nested.js.map' },
        ])
      ),
    ],
    [
      'https://fixture.test/maps/chunks/part-a.js.map',
      JSON.stringify(
        flat('../src/part-a.ts', 'AAAAA', {
          names: ['partA'],
          sourcesContent: ['export const partA = true;'],
        })
      ),
    ],
    [
      'https://fixture.test/maps/chunks/nested.js.map',
      JSON.stringify(
        indexed([{ offset: { line: 1, column: 3 }, url: 'part-a.js.map' }])
      ),
    ],
  ]);
  const requested = [];
  const makeCdp = () => {
    const cdp = new EventEmitter();
    let nextStream = 0;
    const streams = new Map();
    cdp.send = async (method, params) => {
      if (method === 'Page.getFrameTree')
        return { frameTree: { frame: { id: 'main' } } };
      if (method === 'Network.loadNetworkResource') {
        requested.push(params.url);
        const body = resources.get(params.url);
        if (!body) return { resource: { success: false, httpStatusCode: 404 } };
        const id = `s-${++nextStream}`;
        streams.set(id, body);
        return { resource: { success: true, stream: id } };
      }
      if (method === 'IO.read')
        return { data: streams.get(params.handle), eof: true };
      if (method === 'Debugger.enable')
        cdp.emit('Debugger.scriptParsed', {
          scriptId: 'bundle',
          url: 'https://fixture.test/assets/app.js',
          sourceMapURL: '/maps/index.js.map',
        });
      return {};
    };
    return cdp;
  };

  const { parsed } = await resolveAndParseSourceMap(
    makeCdp(),
    '/maps/index.js.map',
    'https://fixture.test/assets/app.js'
  );
  // part-a.js.map is referenced twice (directly and from nested.js.map) and fetched once
  assert.equal(
    requested.filter(
      u => u === 'https://fixture.test/maps/chunks/part-a.js.map'
    ).length,
    1
  );
  assert.deepEqual(parsed.sourceUrls, [
    'https://fixture.test/maps/src/part-a.ts',
    'https://fixture.test/maps/inline.ts',
    'https://fixture.test/maps/src/part-a.ts',
  ]);
  assert.equal(originalPositionFor(parsed, 0, 2).name, 'partA');
  assert.equal(originalPositionFor(parsed, 3, 4).name, 'inlineFn');
  assert.equal(originalPositionFor(parsed, 6, 3).name, 'partA');

  const resolver = await createSourceMapResolver(makeCdp());
  await resolver.settle();
  assert.equal(resolver.hasMap('bundle'), true);
  assert.equal(resolver.resolve('bundle', 6, 3).source, '../src/part-a.ts');
});

test('resolveAndParseSourceMap refuses foreign-origin section URLs, dual url+map sections and cycles', async () => {
  const serve = maps => {
    const cdp = new EventEmitter();
    const streams = new Map();
    let seq = 0;
    cdp.send = async (method, params) => {
      if (method === 'Page.getFrameTree')
        return { frameTree: { frame: { id: 'main' } } };
      if (method === 'Network.loadNetworkResource') {
        const id = `s-${++seq}`;
        streams.set(id, JSON.stringify(maps[params.url]));
        return { resource: { success: true, stream: id } };
      }
      if (method === 'IO.read')
        return { data: streams.get(params.handle), eof: true };
      return {};
    };
    return cdp;
  };

  // Foreign-origin section URL is refused before any network request
  await assert.rejects(
    () =>
      resolveAndParseSourceMap(
        serve({
          'https://fixture.test/app.js.map': indexed([
            {
              offset: { line: 0, column: 0 },
              url: 'https://foreign.example/chunk.map',
            },
          ]),
        }),
        'app.js.map',
        'https://fixture.test/app.js'
      ),
    /Refused: source map origin https:\/\/foreign\.example differs from script origin https:\/\/fixture\.test/
  );

  // ECMA-426 forbids specifying both url and map on a single section
  await assert.rejects(
    () =>
      resolveAndParseSourceMap(
        serve({
          'https://fixture.test/app.js.map': indexed([
            { offset: { line: 0, column: 0 }, url: 'a.map', map: flat('a.ts') },
          ]),
        }),
        'app.js.map',
        'https://fixture.test/app.js'
      ),
    /Malformed source map: section cannot specify both url and map/
  );

  // Cyclic section references fail cleanly instead of looping
  await assert.rejects(
    () =>
      resolveAndParseSourceMap(
        serve({
          'https://fixture.test/a.map': indexed([
            { offset: { line: 0, column: 0 }, url: 'b.map' },
          ]),
          'https://fixture.test/b.map': indexed([
            { offset: { line: 0, column: 0 }, url: 'a.map' },
          ]),
        }),
        'a.map',
        'https://fixture.test/app.js'
      ),
    /Malformed source map: cyclic section url/
  );
});
