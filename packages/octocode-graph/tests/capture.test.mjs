import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL, fileURLToPath } from 'node:url';
import test from 'node:test';
import { enrichExport, writeManifest } from '../src/enrich.ts';
import { runQuery, formatResult } from '../src/runtime/query.ts';
import { tempDir } from './test-tmp.mjs';

const cli = fileURLToPath(
  new URL('../bin/octocode-graph.mjs', import.meta.url)
);
const run = (...args) =>
  spawnSync(process.execPath, [cli, 'capture', ...args], { encoding: 'utf8' });

test('V8 file coverage needs a positive count and a mapped local file, never invents lines', async () => {
  const dir = tempDir('v8-');
  const [base, input, manifest, output] = [
    'data',
    'run',
    'manifest',
    'measured',
  ].map(k => join(dir, `${k}.json`));
  const files = ['a file.mjs', 'never.mjs'].map(id => ({ id }));
  writeFileSync(base, JSON.stringify({ section: dir, files }));
  const script = (name, count) => ({
    url: pathToFileURL(join(dir, name)).href,
    functions: [{ ranges: [{ startOffset: 0, endOffset: 12, count }] }],
  });
  const provider = {
    format: 'v8-coverage',
    file: input,
    workload: 'feature on',
  };
  const result = [
    script('a file.mjs', 1),
    script('never.mjs', 0),
    script('../elsewhere.mjs', 1),
    { url: 'node:fs' },
  ];
  writeFileSync(input, JSON.stringify({ result }));
  await writeManifest(base, manifest, {
    revision: 'case-1',
    providers: [provider],
  });
  await enrichExport(base, manifest, output);
  const graph = JSON.parse(readFileSync(output, 'utf8'));
  const r = runQuery(graph, 'evidence "a file.mjs"');
  assert.equal(r.stats.status, 'observed');
  assert.equal(r.rows[0].source, 'workload:feature on');
  assert.equal(r.rows[0].loc.line, null);
  assert.match(formatResult(r), /V8/);
  assert.doesNotMatch(formatResult(r), /0 covered lines/);
  assert.deepEqual(
    runQuery(graph, r.rows[0].query).rows.map(x => x.endpoint),
    ['a file.mjs']
  );
  assert.equal(runQuery(graph, 'evidence never.mjs').stats.status, 'noMatch');
  assert.equal(graph.enrichment.providers[0].unmappedScripts, 1);
  writeFileSync(input, JSON.stringify({ result: [script('a file.mjs', -1)] }));
  const invalid = join(dir, 'invalid.json');
  await writeManifest(base, invalid, {
    revision: 'case-1',
    providers: [provider],
  });
  await assert.rejects(
    enrichExport(base, invalid, join(dir, 'invalid-result.json')),
    /count/
  );
});

test('capture requires an explicit local Node entry and rejects invalid options before execution', () => {
  assert.equal(run('--help').status, 0);
  const dir = tempDir('capture-'),
    out = join(dir, 'out'),
    marker = join(dir, 'marker'),
    entry = join(dir, 'app.mjs');
  writeFileSync(
    entry,
    `import {writeFileSync} from 'node:fs';writeFileSync(${JSON.stringify(marker)},'ran');`
  );
  for (const args of [
    [entry],
    ['--mode', 'shell', '--', entry],
    ['--timeout-ms', '0', '--', entry],
    ['--', '-e', 'console.log(1)'],
  ]) {
    const r = run(dir, '--out', out, ...args);
    assert.notEqual(r.status, 0);
    assert.match(r.stderr, /entry|mode|timeout|Usage/);
  }
  mkdirSync(out);
  const exists = run(dir, '--out', out, '--', entry);
  assert.notEqual(exists.status, 0);
  assert.equal(existsSync(marker), false);
});

test('a profile keeps the named workload and an ambiguous artifact cannot claim one', () => {
  const provider = {
    format: 'cpuprofile',
    file: 'p.cpuprofile',
    workload: 'example',
  };
  const relation = {
    relation: 'SAMPLED',
    path: 'a.mjs',
    target: 'a.mjs',
    source: 'profile:p.cpuprofile',
    lines: [1],
    artifact: provider.file,
    details: { level: 'file', unit: 'us', self: 3, total: 8 },
  };
  function answer(providers) {
    return runQuery(
      {
        files: [{ id: 'a.mjs' }],
        enrichment: { providers, relations: [relation] },
      },
      'evidence a.mjs'
    );
  }
  const result = answer([provider]);
  assert.equal(result.rows[0].workload, 'example');
  assert.match(formatResult(result), /example/);
  assert.equal(
    answer([provider, { ...provider, workload: 'other' }]).rows[0].workload,
    undefined
  );
});
