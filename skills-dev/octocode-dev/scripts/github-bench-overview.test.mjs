import { summarizeAdditional } from '../../../packages/octocode-benchmark/scripts/release-report.mjs';
import { createHash } from 'node:crypto';

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { renderOverview } from '../../../packages/octocode-benchmark/scripts/overview.mjs';

test('published charts match the session, workflow and timing records', () => {
  const doc = readFileSync(
    new URL('../../../docs/GH_CLI_VS_OCTOCODE_V20.md', import.meta.url),
    'utf8'
  );
  assert.equal(doc.match(/^# /gm)?.length, 1);
  const [overview] = doc.split('## Evidence and methods');
  assert.doesNotMatch(overview, /peak memory|chart:memory/i);
  assert.match(overview, /^### GitHub read times$/m);
  for (const marker of [
    '<!-- local-benchmark -->',
    '<!-- paid-study -->',
    '<!-- release-benchmark -->',
    '<!-- chart:uncached -->',
    '## Workflow results',
    '## Paired v20 timing',
  ]) {
    assert.equal(doc.split(marker).length, 2, marker);
  }
  assert.equal(
    doc.match(/^<details>$/gm)?.length,
    doc.match(/^<\/details>$/gm)?.length
  );
  const local = doc
    .split('<!-- local-benchmark -->')[1]
    .split('<!-- /local-benchmark -->')[0];
  const packaged = doc
    .split('<!-- release-benchmark -->')[1]
    .split('<!-- /release-benchmark -->')[0];
  assert.match(local, /results\/release-[^/]+\/README\.md/);
  assert.match(local, /HARNESS\.md#measure-a-local-development-build/);
  assert.match(packaged, /\(#production-readiness\)/);
  assert.match(packaged, /HARNESS\.md#refresh-the-release-benchmark/);
  assert.equal(renderOverview(doc), doc);
  for (const [, chart] of doc.matchAll(/```text\n([^`]+)```/g)) {
    const starts = chart
      .trimEnd()
      .split('\n')
      .map(row => row.indexOf('█'));
    assert(
      starts[0] > 0 && starts.every(n => n === starts[0]),
      'Unaligned bars'
    );
  }
  const marker = '<!-- chart:reads -->';
  assert.throws(() => renderOverview(doc.replace(marker, '')), /reads/);
  assert.throws(() => renderOverview(doc + marker), /reads/);
  assert.throws(
    () =>
      renderOverview(
        doc.replace(marker + '\n\n```text', marker + '\n\n```other')
      ),
    /Malformed chart reads/
  );
});

test('the tree and reference schedule rejects skipped rounds, swapped arms and stale hashes', () => {
  const file = name =>
    readFileSync(
      new URL(
        '../../../packages/octocode-benchmark/results/tool-efficiency/local-build/' +
          name,
        import.meta.url
      ),
      'utf8'
    );
  const csv = file('local-tools.csv'),
    meta = JSON.parse(file('local-tools.json')),
    manifest = file('performance.json');
  assert.throws(() => summarizeAdditional(csv, meta, manifest + ' '));
  for (const bad of [
    csv.trimEnd().split('\n').slice(1).join('\n'),
    csv.replace('tree,1,1,v19,', 'tree,1,2,v19,'),
    csv.replace('refs,1,1,v19,first', 'refs,1,1,v19,repeat'),
  ]) {
    assert.notEqual(bad, csv);
    assert.throws(() =>
      summarizeAdditional(
        bad,
        {
          ...meta,
          sha256: {
            ...meta.sha256,
            csv: createHash('sha256').update(bad).digest('hex'),
          },
        },
        manifest
      )
    );
  }
});

test('visual comparisons stay in sync with the results and the Markdown report', async () => {
  const { renderFigures } =
    await import('../../../packages/octocode-benchmark/scripts/overview.mjs');
  const docs = new URL('../../../docs/', import.meta.url);
  const md = readFileSync(new URL('GH_CLI_VS_OCTOCODE_V20.md', docs), 'utf8');
  const figures = renderFigures();
  assert.equal(Object.keys(figures).length, 2);
  for (const [name, svg] of Object.entries(figures)) {
    assert.equal(readFileSync(new URL(name, docs), 'utf8'), svg);
    assert(md.includes('](' + name + ')'));
    assert.match(svg, /<title>[^<]+<\/title>/);
    assert.match(svg, /<desc>[^<]+<\/desc>/);
    assert.doesNotMatch(
      svg,
      /NaN|undefined|<script|<foreignObject|href=|peak memory/i
    );
  }
});
