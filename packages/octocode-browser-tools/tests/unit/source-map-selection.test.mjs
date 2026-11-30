import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const engine = resolve(import.meta.dirname, '../../dist/engine');
const sourceMapURL = source =>
  `data:application/json,${encodeURIComponent(
    JSON.stringify({
      version: 3,
      sources: [source],
      sourcesContent: [`source ${source}`],
      names: [],
      mappings: 'AAAA',
    })
  )}`;
const sharedUrl = 'https://fixture.test/app.js';
const sameUrlScripts = ['main', 'child'].map((scriptId, index) => ({
  scriptId,
  url: sharedUrl,
  sourceMapURL: sourceMapURL(`${scriptId}-original.ts`),
  executionContextId: index + 1,
  executionContextAuxData: { frameId: `${scriptId}-frame` },
}));

function capture(scripts, query, verify) {
  const dir = mkdtempSync(join(tmpdir(), 'source-map-selection-'));
  try {
    const result = spawnSync(
      process.execPath,
      [
        '--input-type=module',
        '-e',
        `
      import { EventEmitter } from 'node:events';
      import { run } from ${JSON.stringify(join(engine, 'cdp-checks/source-map-check.mjs'))};
      import { attachSaveArtifact } from ${JSON.stringify(join(engine, 'cdp-runner-session.mjs'))};
      const cdp = attachSaveArtifact(Object.assign(new EventEmitter(), {
        outputDir: process.env.OUT,
        skillScriptsDir: ${JSON.stringify(engine)},
      }), line => console.log(line));
      cdp.send = async method => {
        if (method === 'Debugger.enable') for (const script of JSON.parse(process.env.SCRIPTS))
          cdp.emit('Debugger.scriptParsed', script);
        return {};
      };
      await run(cdp);
    `,
      ],
      {
        encoding: 'utf8',
        env: {
          ...process.env,
          OUT: dir,
          SCRIPTS: JSON.stringify(scripts),
          SOURCEMAP_SCRIPT: query,
          SOURCEMAP_POSITIONS: '1:0',
          SOURCEMAP_LIST_SOURCES: '',
          SOURCEMAP_SAVE_SOURCES: '',
        },
        timeout: 10000,
      }
    );
    verify({ result, dir });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

test('a URL shared by concurrently parsed scripts requires their exact script identity', () => {
  capture(sameUrlScripts, sharedUrl, ({ result, dir }) => {
    assert.equal(result.status, 1, result.stdout + result.stderr);
    assert.match(result.stdout, /SOURCEMAP_SCRIPT_AMBIGUOUS/);
    assert.match(result.stdout, /scriptId/);
    assert.equal(existsSync(join(dir, 'source-map-index.json')), false);
    const rows = JSON.parse(
      readFileSync(join(dir, 'source-map-candidates.json'), 'utf8')
    );
    assert.deepEqual(
      rows.map(row => [row.scriptId, row.frameId, row.executionContextId]),
      [
        ['main', 'main-frame', 1],
        ['child', 'child-frame', 2],
      ]
    );
  });
});

test('ambiguous source-map candidates are fully reachable through the emitted continuation', () => {
  const scripts = Array.from({ length: 40 }, (_, index) => ({
    scriptId: String(index),
    url: `https://fixture.test/app-${index}-${'x'.repeat(256)}.js`,
    sourceMapURL: sourceMapURL(`original-${index}.ts`),
  }));
  capture(scripts, '/app-', ({ result }) => {
    assert.equal(result.status, 1, result.stdout + result.stderr);
    const emitted = /^\[NEXT\] (.+)$/m.exec(result.stdout);
    assert.ok(emitted, result.stdout);
    let next = JSON.parse(emitted[1]).continue;
    const pages = [];
    while (next) {
      const reply = spawnSync(next.command, next.args, {
        encoding: 'utf8',
        timeout: 10000,
      });
      assert.equal(reply.status, 0, reply.stderr);
      const page = JSON.parse(reply.stdout);
      pages.push(page.content);
      next = page.next?.continue;
    }
    assert.ok(pages.length > 1);
    assert.deepEqual(
      JSON.parse(pages.join('')).map(row => [row.scriptId, row.url]),
      scripts.map(row => [row.scriptId, row.url])
    );
  });
});

test('an exact script id disambiguates shared URLs and preserves its frame and original source', () => {
  capture(sameUrlScripts, 'main', ({ result, dir }) => {
    assert.equal(result.status, 0, result.stdout + result.stderr);
    const index = JSON.parse(
      readFileSync(join(dir, 'source-map-index.json'), 'utf8')
    );
    assert.equal(index.scriptId, 'main');
    assert.equal(index.frameId, 'main-frame');
    assert.equal(index.positions[0].original.source, 'main-original.ts');
  });
});

test('a unique exact script URL still wins over broader substring matches', () => {
  capture(
    [sameUrlScripts[0], { ...sameUrlScripts[1], url: `${sharedUrl}.extra` }],
    sharedUrl,
    ({ result, dir }) => {
      assert.equal(result.status, 0, result.stdout + result.stderr);
      assert.equal(
        JSON.parse(readFileSync(join(dir, 'source-map-index.json'), 'utf8'))
          .scriptId,
        'main'
      );
    }
  );
});
