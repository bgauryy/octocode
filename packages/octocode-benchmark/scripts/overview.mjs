// Only chart fences and marked tables are generated. Keep the interpretation in GH_CLI_VS_OCTOCODE_V20.md.
import assert from 'node:assert/strict';
import { comparisonFigure, localFigure } from './benchmark-figures.mjs';
import { readFileSync, writeFileSync } from 'node:fs';
import {
  rows,
  summarizeAdditional,
  summarizeControls,
  summarizePerformance,
} from './release-report.mjs';

const doc = new URL('../../../docs/GH_CLI_VS_OCTOCODE_V20.md', import.meta.url);
const data = new URL('../results/tool-efficiency/', import.meta.url);
const read = file => readFileSync(new URL(file, data), 'utf8');
const names = {
  v20: 'Octocode v20',
  v19: 'Octocode v19',
  gh: 'GitHub CLI',
  cached: 'gh (cached)',
};

function bars(values, format) {
  const max = Math.max(...Object.values(values));
  const width = 20;
  return Object.entries(values)
    .map(([arm, value]) => {
      assert(
        Number.isFinite(value) && value > 0,
        'Missing benchmark value for ' + arm
      );
      const eighths = Math.round((width * 8 * value) / max);
      const bar =
        '█'.repeat(Math.floor(eighths / 8)) + ' ▏▎▍▌▋▊▉'[eighths % 8].trim();
      return (
        (names[arm] ?? arm).padEnd(14) + format(value).padStart(11) + '  ' + bar
      );
    })
    .join('\n');
}

function measurements() {
  const sessions = rows(read('paid/octo-carbon-3way-summary.csv'));
  const calls = rows(read('local-build/workflows.csv'));
  const csv = read('local-build/performance.csv');
  const manifest = read('local-build/performance.json');
  const meta = JSON.parse(manifest);
  const { v19, v20, gh } = summarizePerformance(csv, meta);
  const { cached, ...local } = summarizeControls(csv, meta);
  const extra = summarizeAdditional(
    read('local-build/local-tools.csv'),
    JSON.parse(read('local-build/local-tools.json')),
    manifest
  );
  const tasks = [
    ['Read', 'localFetch', '120 lines', local.read],
    ['Search', 'localSearch', '100 files', local.search],
    ['Tree', 'structureSearch', 'directory tree', extra.tree],
    ['Refs', 'lspSearch', 'TypeScript references', extra.refs],
  ];
  const session = key =>
    Object.fromEntries(
      ['v20', 'v19', 'gh'].map(arm => [
        arm,
        +sessions.find(s => s.arm === arm)[key],
      ])
    );
  const timing = key => ({
    v20: v20[key],
    v19: v19[key],
    gh: gh[key],
    cached: cached[key],
  });
  const clock = seconds => {
    const s = Math.round(seconds);
    return Math.floor(s / 60) + 'm ' + String(s % 60).padStart(2, '0') + 's';
  };
  return { session, timing, clock, calls, tasks };
}

export function renderFigures(source = measurements()) {
  return {
    'benchmark-comparison.svg': comparisonFigure(source),
    'benchmark-local.svg': localFigure(source.tasks),
  };
}

export function renderOverview(text, source = measurements()) {
  const { session, timing, clock, calls, tasks } = source;
  const footprint = {};
  const timingRows = [
    '| v20 tool and task | First call | Repeat |',
    '|---|---:|---:|',
  ];
  const resources = [
    '| Tool | First CPU ms | Repeat CPU ms | Repeat MB |',
    '|---|---:|---:|---:|',
  ];
  for (const [label, tool, task, results] of tasks) {
    const versions = ['v19', 'v20'];
    for (const arm of versions)
      footprint[label + ' ' + arm] = results[arm].first.footprint;
    const pair = (phase, key) =>
      versions.map(a => results[a][phase][key].toFixed(2)).join(' → ');
    timingRows.push(
      `| \`${tool}\` · ${task} | ${pair('first', 'wall')} | ${pair('repeat', 'wall')} |`
    );
    resources.push(
      `| \`${tool}\` | ${pair('first', 'cpu')} | ${pair('repeat', 'cpu')} | ${pair('repeat', 'footprint')} |`
    );
  }
  for (const [key, lines] of Object.entries({
    timing: timingRows,
    resources,
  })) {
    const marker = '<!-- local:' + key + ' -->';
    const end = '<!-- /local:' + key + ' -->';
    const parts = text.split(marker);
    assert.equal(parts.length, 2, 'Missing or duplicate ' + key);
    const tail = parts[1].split(end);
    assert.equal(tail.length, 2, 'Missing or duplicate end of ' + key);
    assert(
      tail[0]
        .trim()
        .split('\n')
        .every(row => !row || row.startsWith('|')),
      'Unexpected text in ' + key
    );
    text =
      parts[0] + marker + '\n\n' + lines.join('\n') + '\n\n' + end + tail[1];
  }
  const replies = arm =>
    calls
      .filter(c => c.arm === arm)
      .reduce((n, c) => n + Number(c.replyTokens), 0);
  const number = n => n.toLocaleString('en-US');
  const charts = {
    uncached: bars(session('uncachedInput'), number),
    session: bars(session('sessionWallS'), clock),
    workflow: bars({ v20: replies('v20'), v19: replies('v19') }, number),
    reads: bars(
      timing('wall'),
      n =>
        n.toLocaleString('en-US', {
          minimumFractionDigits: 2,
          maximumFractionDigits: 2,
        }) + ' ms'
    ),
    footprint: bars(footprint, n => n.toFixed(2) + ' MB'),
  };
  for (const [key, chart] of Object.entries(charts)) {
    const marker = '<!-- chart:' + key + ' -->';
    const parts = text.split(marker);
    assert.equal(parts.length, 2, 'Missing or duplicate chart ' + key);
    const tail = parts[1].replace(
      /^\n\n```text\n(?:[^`\n]+\n)+```(?=\n|$)/,
      ''
    );
    assert(!tail.trimStart().startsWith('```'), 'Malformed chart ' + key);
    text = parts[0] + marker + '\n\n```text\n' + chart + '\n```' + tail;
  }
  return text;
}

if (import.meta.main) {
  const current = readFileSync(doc, 'utf8');
  const input = measurements();
  const outputs = new Map([[doc, renderOverview(current, input)]]);
  for (const [file, svg] of Object.entries(renderFigures(input))) {
    outputs.set(new URL(file, doc), svg);
  }
  const mode = process.argv[2];
  assert(['--write', '--check'].includes(mode), 'Use --check or --write');
  for (const [file, contents] of outputs) {
    if (mode === '--write') writeFileSync(file, contents);
    else
      assert(
        readFileSync(file, 'utf8') === contents,
        'Stale benchmark chart in ' + file.pathname
      );
  }
}
