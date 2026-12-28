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
  // Preserve version identifiers and SVG coordinates, round visible measurements only.
  const extraDigits = /(?<![\w.])\d[\d,]*\.\d{2,}(?!\d|\.\d)/;
  assert.doesNotMatch(md, extraDigits);
  const overview = figures['benchmark-comparison.svg'];
  const reads = figures['benchmark-reads.svg'];
  const measures = [
    overview.match(/([\d.]+%) (?:less|more) uncached input vs GitHub CLI/)[1],
    overview.match(/v20 used ([\d.]+% (?:less|more)) uncached input/)[1],
    reads.match(/([\d.]+% (?:less|more)) time/)[1],
    reads.match(/([\d.]+% (?:less|more)) CPU time/)[1],
  ];
  const checkSummary = content => {
    assert.doesNotMatch(content, extraDigits);
    for (const metric of measures) assert(content.includes(metric), metric);
  };
  assert.doesNotMatch(md, extraDigits);
  checkSummary(md.split('## Evidence and methods')[0]);
  assert.deepEqual(Object.keys(figures).sort(), [
    'benchmark-comparison.svg',
    'benchmark-local.svg',
    'benchmark-reads.svg',
    'benchmark-workflows.svg',
  ]);
  for (const file of ['README.md', 'packages/octocode-mcp/README.md']) {
    const page = readFileSync(new URL('../' + file, docs), 'utf8');
    checkSummary(page.split('## Benchmark')[1].split('\n## ')[0]);
    assert.match(page, /!\[.+?\]\([^)]*docs\/benchmark-comparison\.svg\)/);
    assert.match(page, /docs\/GH_CLI_VS_OCTOCODE_V20\.md/);
  }
  for (const [name, svg] of Object.entries(figures)) {
    assert.equal(readFileSync(new URL(name, docs), 'utf8'), svg);
    assert(md.includes('](' + name + ')'));
    assert.doesNotMatch(svg.replace(/<[^>]*>/g, ''), extraDigits);
    assert.match(svg, /<title>[^<]+<\/title>/);
    assert.match(svg, /<desc>[^<]+<\/desc>/);
    assert.doesNotMatch(
      svg,
      /NaN|undefined|<script|<foreignObject|href=|peak memory/i
    );
  }
});

test('the comparison preserves distinct v20 quality scores on the two panels', async () => {
  const { comparisonFigure } =
    await import('../../../packages/octocode-benchmark/scripts/benchmark-figures.mjs');
  const svg = comparisonFigure({
    build: 'test',
    calls: [
      { arm: 'v19', workflow: 'read', replyTokens: '100' },
      { arm: 'v20', workflow: 'read', replyTokens: '65' },
    ],
    questions: [
      { question: 'Q1', v20Uncached: 3, ghUncached: 5 },
      { question: 'Q2', v20Uncached: 7, ghUncached: 2 },
    ],
    clock: String,
    timing: () => ({ v20: 2, v19: 3, gh: 1, cached: 1 }),
    session: key => ({
      v20:
        key === 'uncachedInput' ? 10 : key === 'ghPanelQuality' ? 9.125 : 9.875,
      v19: 8,
      gh: 7,
    }),
  });
  assert.match(svg, /9\.1 \/ 10/);
  assert.match(svg, /9\.9 \/ 10/);
  assert.equal(svg.match(/ \/ 10</g).length, 4);
  assert.match(svg, /35\.0%/);
  assert.match(svg, /42\.9% more uncached input vs GitHub CLI/);
  assert.match(svg, /Excluding Q1/);
  assert.match(svg, /250\.0% more uncached input/);
});
