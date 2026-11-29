import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, existsSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { tmpdir } from 'node:os';

const recipe = resolve(
  import.meta.dirname,
  '../../dist/engine/cdp-checks/source-map-check.mjs'
);

function capture(map, verify, { external = false, positions = '1:0' } = {}) {
  const dir = mkdtempSync(join(tmpdir(), 'source-map-'));
  try {
    const result = spawnSync(
      process.execPath,
      [
        '--input-type=module',
        '-e',
        `
      import { EventEmitter } from 'node:events';
      import { writeFileSync } from 'node:fs';
      import { join } from 'node:path';
      import { run } from ${JSON.stringify(recipe)};
      const cdp = new EventEmitter();
      cdp.outputDir = process.env.OUT;
      cdp.send = async (method, params) => {
        if (method === 'Debugger.enable')
          cdp.emit('Debugger.scriptParsed', { scriptId: 'script', url: 'https://fixture.test/dist/app.js', sourceMapURL: process.env.MAP_URL || 'data:application/json;base64,' + process.env.MAP, executionContextAuxData: { frameId: 'child-frame' } });
        if (method === 'Page.getFrameTree') return { frameTree: { frame: { id: 'main-frame' } } };
        if (method === 'Network.loadNetworkResource') {
          if (params.frameId !== 'child-frame') throw new Error('source map fetched in the wrong frame');
          return { resource: { success: true, stream: 'source-map' } };
        }
        if (method === 'IO.read') return { data: process.env.MAP, base64Encoded: true, eof: true };
        return {};
      };
      cdp.saveArtifact = (name, value, format) => {
        const file = join(cdp.outputDir, name);
        writeFileSync(file, format === 'text' ? value : JSON.stringify(value));
        console.log('[ARTIFACT] ' + name + ' ' + file);
        return { file };
      };
      await run(cdp);
    `,
      ],
      {
        encoding: 'utf8',
        env: {
          ...process.env,
          OUT: dir,
          MAP: Buffer.from(JSON.stringify(map)).toString('base64'),
          MAP_URL: external ? 'maps/app.js.map' : '',
          SOURCEMAP_SCRIPT: 'script',
          SOURCEMAP_SAVE_SOURCES: '1',
          SOURCEMAP_POSITIONS: positions,
        },
        timeout: 10000,
      }
    );
    assert.equal(result.status, 0, result.stdout + result.stderr);
    verify({
      dir,
      stdout: result.stdout,
      index: JSON.parse(
        readFileSync(join(dir, 'source-map-index.json'), 'utf8')
      ),
    });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

test('source-map saving preserves every embedded source despite sanitized path collisions', () => {
  const sources = ['2-a.ts', 'a.ts', 'a.ts', 'parent', 'parent/child.ts'];
  const contents = sources.map((_, index) => `source ${index}`);
  capture(
    {
      version: 3,
      names: [],
      mappings: 'AAAA',
      sources,
      sourcesContent: contents,
    },
    ({ dir, index }) => {
      assert.equal(
        new Set(index.sources.map(row => row.savedAs)).size,
        sources.length
      );
      assert.deepEqual(
        index.sources.map(row => readFileSync(join(dir, row.savedAs), 'utf8')),
        contents
      );
    }
  );
});

test('a map without embedded content does not advertise a missing sources directory', () => {
  capture(
    { version: 3, names: [], mappings: 'AAAA', sources: ['a.ts'] },
    ({ dir, stdout, index }) => {
      assert.equal(index.sources[0].hasContent, false);
      for (const match of stdout.matchAll(/^\[ARTIFACT\] \S+ (.+)$/gm))
        assert.equal(existsSync(match[1]), true, match[1]);
      assert.equal(existsSync(join(dir, 'sources')), false);
    }
  );
});

test('an inline map records rooted source identity, resolved URL and the exact saved source index', () => {
  capture(
    {
      version: 3,
      names: [],
      mappings: 'AAAA',
      sourceRoot: '../src',
      sources: ['main.ts'],
      sourcesContent: ['export const source = true;'],
    },
    ({ dir, index }) => {
      assert.equal(index.sources[0].source, '../src/main.ts');
      assert.equal(
        index.sources[0].sourceUrl,
        'https://fixture.test/src/main.ts'
      );
      const original = index.positions[0].original;
      assert.equal(original.sourceIndex, index.sources[0].index);
      assert.equal(original.sourceUrl, index.sources[0].sourceUrl);
      assert.equal(
        readFileSync(
          join(dir, index.sources[original.sourceIndex].savedAs),
          'utf8'
        ),
        'export const source = true;'
      );
    }
  );
});

test('an external map uses its actual script frame and its own URL as the source base', () => {
  capture(
    {
      version: 3,
      names: [],
      mappings: 'AAAA',
      sourceRoot: '../src',
      sources: ['main.ts'],
      sourcesContent: ['child frame source'],
    },
    ({ index }) => {
      assert.equal(index.frameId, 'child-frame');
      assert.equal(
        index.sources[0].sourceUrl,
        'https://fixture.test/dist/src/main.ts'
      );
    },
    { external: true }
  );
});

test('indexed recipe preserves every nested source body and maps positions to the exact saved index', () => {
  const leaf = content => ({
    version: 3,
    sources: ['same.ts'],
    sourcesContent: [content],
    sourceRoot: '../src',
    names: ['original'],
    mappings: 'AAAAA',
  });
  const contents = ['first body', 'second body'];
  capture(
    {
      version: 3,
      sections: [
        { offset: { line: 0, column: 3 }, map: leaf(contents[0]) },
        {
          offset: { line: 1, column: 8 },
          map: {
            version: 3,
            sections: [
              { offset: { line: 0, column: 2 }, map: leaf(contents[1]) },
            ],
          },
        },
      ],
    },
    ({ dir, index }) => {
      assert.equal(index.sources.length, contents.length);
      assert.equal(
        new Set(index.sources.map(row => row.savedAs)).size,
        contents.length
      );
      assert.deepEqual(
        index.sources.map(row => readFileSync(join(dir, row.savedAs), 'utf8')),
        contents
      );
      for (const [i, position] of index.positions.entries()) {
        assert.equal(position.original.sourceIndex, i);
        assert.equal(
          position.original.sourceUrl,
          'https://fixture.test/dist/src/same.ts'
        );
        assert.equal(position.original.name, 'original');
        assert.equal(
          readFileSync(
            join(dir, index.sources[position.original.sourceIndex].savedAs),
            'utf8'
          ),
          contents[i]
        );
      }
    },
    { external: true, positions: '1:3,2:10' }
  );
});

test('source-map recipe resolves external section URLs on the script origin and saves their embedded sources', () => {
  const dir = mkdtempSync(join(tmpdir(), 'source-map-url-sec-'));
  const rootMap = {
    version: 3,
    sections: [{ offset: { line: 0, column: 4 }, url: 'chunks/chunk-0.map' }],
  };
  const chunkMap = {
    version: 3,
    sources: ['../src/chunk.ts'],
    sourcesContent: ['export const chunk = 42;\n'],
    names: ['chunk'],
    mappings: 'AAAAA',
  };
  try {
    const result = spawnSync(
      process.execPath,
      [
        '--input-type=module',
        '-e',
        `
      import { EventEmitter } from 'node:events';
      import { writeFileSync } from 'node:fs';
      import { join } from 'node:path';
      import { run } from ${JSON.stringify(recipe)};
      const payloads = new Map([
        ['https://fixture.test/dist/maps/app.js.map', ${JSON.stringify(JSON.stringify(rootMap))}],
        ['https://fixture.test/dist/maps/chunks/chunk-0.map', ${JSON.stringify(JSON.stringify(chunkMap))}],
      ]);
      const cdp = new EventEmitter();
      cdp.outputDir = process.env.OUT;
      cdp.send = async (method, params) => {
        if (method === 'Debugger.enable')
          cdp.emit('Debugger.scriptParsed', { scriptId: 'script', url: 'https://fixture.test/dist/app.js', sourceMapURL: 'maps/app.js.map', executionContextAuxData: { frameId: 'child-frame' } });
        if (method === 'Network.loadNetworkResource') {
          if (params.frameId !== 'child-frame') throw new Error('wrong frame');
          return { resource: { success: payloads.has(params.url), stream: params.url } };
        }
        if (method === 'IO.read') return { data: payloads.get(params.handle), eof: true };
        return {};
      };
      cdp.saveArtifact = (name, value, format) => {
        const file = join(cdp.outputDir, name);
        writeFileSync(file, format === 'text' ? value : JSON.stringify(value));
        console.log('[ARTIFACT] ' + name + ' ' + file);
        return { file };
      };
      await run(cdp);
    `,
      ],
      {
        encoding: 'utf8',
        env: {
          ...process.env,
          OUT: dir,
          SOURCEMAP_SCRIPT: 'script',
          SOURCEMAP_SAVE_SOURCES: '1',
          SOURCEMAP_POSITIONS: '1:4',
        },
        timeout: 10000,
      }
    );
    assert.equal(result.status, 0, result.stdout + result.stderr);
    const index = JSON.parse(
      readFileSync(join(dir, 'source-map-index.json'), 'utf8')
    );
    assert.equal(index.sources.length, 1);
    assert.equal(
      index.sources[0].sourceUrl,
      'https://fixture.test/dist/maps/src/chunk.ts'
    );
    assert.equal(
      readFileSync(join(dir, index.sources[0].savedAs), 'utf8'),
      'export const chunk = 42;\n'
    );
    assert.equal(index.positions[0].original.name, 'chunk');
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
