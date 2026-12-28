// Regenerate only the measured release section. Private provider replies never leave the ledger.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { TIERS } from '../../../skills-dev/octocode-dev/scripts/e2e.mjs';
import { summarize } from '../../../skills-dev/octocode-dev/scripts/e2e/harness.mjs';
import { validateLedger } from './tool-ratings.mjs';

const root = resolve(import.meta.dirname, '../../..');
const results = localBuild =>
  'packages/octocode-benchmark/results/tool-efficiency/' +
  (localBuild ? 'local-build' : 'latest');
const document = join(root, 'docs/GH_CLI_VS_OCTOCODE_V20.md');
const digest = bytes => createHash('sha256').update(bytes).digest('hex');
const read = path => readFileSync(path, 'utf8');
const arms = ['v19', 'v20', 'gh'];
const sum = values => values.reduce((a, b) => a + b, 0);
export function median(values) {
  const sorted = values.toSorted((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  return (sorted[mid] + sorted[Math.floor((sorted.length - 1) / 2)]) / 2;
}

// Both benchmark CSV writers emit only identifiers and numbers, never quoted fields.
export function rows(text) {
  const [header, ...lines] = text.trimEnd().split('\n');
  const keys = header.split(',');
  assert.equal(new Set(keys).size, keys.length);
  return lines.map(line => {
    const values = line.split(',');
    assert.equal(values.length, keys.length, 'Incomplete benchmark row');
    return Object.fromEntries(keys.map((key, i) => [key, values[i]]));
  });
}

export function summarizePerformance(csv, meta) {
  assert.equal(digest(csv), meta.sha256.csv, 'Timing CSV digest mismatch');
  assert.equal(meta.rounds, 12);
  assert.equal(meta.validatedReads, meta.rounds * arms.length * 2);
  const samples = rows(csv).filter(
    r => r.workload === 'github' && arms.includes(r.arm)
  );
  assert.equal(samples.length, meta.rounds * 8);
  const orders = new Map();
  const totals = { v19: [], v20: [], gh: [] };
  for (let round = 1; round <= meta.rounds; round++) {
    const order = [];
    for (const arm of arms) {
      const phases = samples.filter(
        r => r.arm === arm && Number(r.round) === round
      );
      assert.deepEqual(
        phases.map(r => r.phase),
        arm === 'gh' ? ['first', 'repeat'] : ['startup', 'first', 'repeat']
      );
      const pos = Number(phases[0].position);
      assert([1, 2, 3].includes(pos) && !order[pos - 1], 'Invalid arm order');
      order[pos - 1] = arm;
      for (const row of phases) {
        assert.equal(row.workload, 'github');
        assert.equal(Number(row.position), pos);
        for (const key of [
          'wallMs',
          'cpuMs',
          'sumPeakBytes',
          'processCount',
          ...(arm === 'gh' ? [] : ['footprintBytes']),
        ]) {
          assert(Number.isFinite(+row[key]) && +row[key] > 0, `Invalid ${key}`);
        }
      }
      const peaks = phases.map(r => +r.sumPeakBytes);
      const peak = Math.max(...peaks);
      assert(
        peak >= Math.max(...phases.map(r => +r.footprintBytes)),
        'Peak below observed footprint'
      );
      totals[arm].push({
        startup: arm === 'gh' ? null : +phases[0].wallMs,
        first: sum(phases.slice(0, -1).map(r => +r.wallMs)),
        repeat: +phases.at(-1).wallMs,
        wall: sum(phases.map(r => +r.wallMs)),
        cpu: sum(phases.map(r => +r.cpuMs)),
        peak: peak / 1e6,
      });
    }
    const key = order.join();
    orders.set(key, (orders.get(key) ?? 0) + 1);
  }
  assert.equal(orders.size, 6, 'Missing launch order');
  assert(
    [...orders.values()].every(n => n === 2),
    'Unbalanced launch orders'
  );
  return Object.fromEntries(
    arms.map(arm => {
      const runs = totals[arm];
      return [
        arm,
        Object.fromEntries(
          Object.keys(runs[0]).map(k => [
            k,
            runs[0][k] === null ? null : median(runs.map(r => r[k])),
          ])
        ),
      ];
    })
  );
}

function phases(samples, workload, arm, round, position) {
  const found = samples.filter(
    r => r.workload === workload && r.arm === arm && +r.round === round
  );
  const cached = arm === 'gh-cache';
  assert.deepEqual(
    found.map(r => r.phase),
    cached ? ['first', 'repeat'] : ['startup', 'first', 'repeat']
  );
  for (const r of found) {
    assert.equal(+r.position, position);
    for (const key of [
      'wallMs',
      'cpuMs',
      'processCount',
      'sumPeakBytes',
      ...(cached ? [] : ['footprintBytes']),
    ])
      assert(Number.isFinite(+r[key]) && +r[key] > 0, `Invalid ${key}`);
  }
  return found;
}

function localResults(samples, rounds, workloads) {
  const out = {};
  for (const workload of workloads) {
    out[workload] = {};
    for (const [i, arm] of ['v19', 'v20'].entries()) {
      const runs = rounds.map(n =>
        phases(samples, workload, arm, n, n % 2 === 1 ? i + 1 : 2 - i)
      );
      const summary = {};
      for (const [j, phase] of ['first', 'repeat'].entries()) {
        const values = k => median(runs.map(series => +series[j + 1][k]));
        summary[phase] = {
          wall: values('wallMs'),
          cpu: values('cpuMs'),
          footprint: values('footprintBytes') / 1e6,
        };
      }
      out[workload][arm] = summary;
    }
  }
  return out;
}

export function summarizeControls(csv, meta) {
  assert.equal(digest(csv), meta.sha256.csv);
  assert.equal(meta.rounds, 12);
  assert.equal(meta.cachedControlReads, meta.rounds * 2);
  assert.equal(meta.validatedLocalCalls, meta.rounds * 8);
  const samples = rows(csv);
  assert.equal(samples.length, meta.rounds * 22);
  const rounds = Array.from({ length: meta.rounds }, (_, i) => i + 1);
  const pairs = rounds.map(n => phases(samples, 'github', 'gh-cache', n, 1));
  const cached = {
    wall: median(pairs.map(pair => sum(pair.map(r => +r.wallMs)))),
    cpu: median(pairs.map(pair => sum(pair.map(r => +r.cpuMs)))),
    peak:
      median(pairs.map(pair => Math.max(...pair.map(r => +r.sumPeakBytes)))) /
      1e6,
  };
  return { cached, ...localResults(samples, rounds, ['read', 'search']) };
}

export function summarizeAdditional(csv, meta, manifest) {
  assert.equal(
    meta.sha256.manifest,
    digest(manifest),
    'Local build manifest mismatch'
  );
  assert.equal(meta.sha256.csv, digest(csv), 'Additional timing CSV mismatch');
  const original = JSON.parse(manifest);
  assert.equal(meta.rounds, original.rounds);
  assert.equal(meta.host, original.host);
  assert.equal(meta.node, original.versions.node);
  const samples = rows(csv);
  const workloads = ['tree', 'refs'];
  assert.equal(samples.length, meta.rounds * workloads.length * 2 * 3);
  return localResults(
    samples,
    Array.from({ length: meta.rounds }, (_, i) => i + 1),
    workloads
  );
}

export function updateReport(text, section, localBuild = false) {
  const tag = localBuild ? 'local-benchmark' : 'release-benchmark';
  const start = `<!-- ${tag} -->`,
    end = `<!-- /${tag} -->`;
  const [prefix, rest, ...extra] = text.split(start);
  assert(
    rest && !extra.length && !prefix.includes(end),
    'Missing or duplicate release section'
  );
  const [, suffix, ...other] = rest.split(end);
  assert(
    suffix !== undefined && !other.length,
    'Missing or duplicate release end'
  );
  return `${prefix + start}\n${section.trim()}\n${end}${suffix}`;
}

const files = [
  'performance.csv',
  'performance.json',
  'tools.csv',
  'reads.json',
];
const scripts = ['performance.py', 'read-benchmark.mjs', 'tool-ratings.mjs'];
function hashes(raw, archived = false) {
  return Object.fromEntries([
    ...files.map(name => [name, digest(raw[name])]),
    [
      'plan-reads.mjs',
      digest(
        readFileSync(
          join(root, 'skills/octocode-research/scripts/plan-reads.mjs')
        )
      ),
    ],
    ...scripts.map(name => [
      name,
      digest(
        readFileSync(
          archived && name === 'performance.py'
            ? join(root, results(false), 'performance.py.txt')
            : join(import.meta.dirname, name)
        )
      ),
    ]),
  ]);
}

function ledgerTotals(ledger) {
  const actual = summarize(ledger.cases);
  assert.deepEqual(actual, ledger.summary, 'Stale test summary');
  assert.equal(actual.failed + actual.unverified, 0);
  assert(ledger.cleanup.mcpExitedOnClose && ledger.cleanup.warmServerDrained);
  assert(ledger.cases.every(c => Object.keys(c.checks).length > 0));
  return Object.fromEntries(
    ['cases', 'checks', 'calls'].map(k => [k, sum(actual.rows.map(r => r[k]))])
  );
}

function collect(offline, live, raw, native) {
  const entries = validateLedger(offline, {
    sha256: native,
    version: offline.binary.version,
  });
  const tools = rows(raw['tools.csv']);
  assert.deepEqual(
    tools.map(r => [r.tool, +r.calls, +r.checksTotal]),
    entries.map(r => [r.tool, r.calls, r.checks])
  );
  assert.equal(live.tier, 'github');
  assert.equal(live.providers, 'live');
  assert.equal(live.binary.sha256, native);
  assert.equal(live.binary.version, offline.binary.version);
  assert.deepEqual(
    live.cases.map(c => [c.tool, c.id]),
    TIERS.github.map(([tool, id]) => [tool, id])
  );
  return {
    native,
    sha256: hashes(raw),
    recorded: offline.providers.recorded,
    full: ledgerTotals(offline),
    live: ledgerTotals(live),
  };
}

export function render(raw, run, pin, localBuild = false) {
  const meta = JSON.parse(raw['performance.json']);
  assert.deepEqual(
    hashes(raw, !localBuild && !meta.sampler),
    run.sha256,
    'Stale benchmark data or measurement scripts'
  );
  const reads = JSON.parse(raw['reads.json']);
  const tools = rows(raw['tools.csv']);
  assert.equal(run.native, pin, 'Native build changed');
  assert.equal(pin, meta.sha256.native);
  assert.equal(pin, reads.nativeSha256);
  assert.equal(reads.version, meta.versions.v20);
  assert.equal(reads.source.ref, meta.commit);
  assert.equal(meta.versions.v19, '19.1.0');
  assert.match(meta.versions.v20, /^20\.[\d.]+\+[a-f0-9]+$/);
  const gh = /^gh version ([\d.]+)/.exec(meta.versions.gh)?.[1];
  assert(gh, 'Missing gh version');
  assert.equal(new Set(tools.map(t => t.tool)).size, tools.length);
  assert.equal(sum(tools.map(t => +t.calls)), run.full.calls);
  assert(
    tools.length &&
      tools.every(
        t =>
          t.nativeSha256 === pin &&
          t.build === reads.version &&
          t.rating === 'Pass' &&
          +t.checksTotal > 0 &&
          t.checksPassed === t.checksTotal &&
          +t.invalidTotal > 0 &&
          t.invalidTotal === t.rejectedInvalid
      )
  );
  const perf = summarizePerformance(raw['performance.csv'], meta);
  const controls = summarizeControls(raw['performance.csv'], meta);
  const cached = controls.cached;
  const local = Object.entries({
    read: 'Read 120 lines',
    search: 'Search 100 files',
  })
    .flatMap(([key, name]) =>
      ['first', 'repeat'].map(phase => {
        const pair = k =>
          ['v19', 'v20']
            .map(arm => controls[key][arm][phase][k].toFixed(1))
            .join(' → ');
        return `| ${name} | ${phase} | ${pair('wall')} | ${pair('cpu')} | ${pair('footprint')} |`;
      })
    )
    .join('\n');
  const f = value =>
    value.toLocaleString('en-US', { maximumFractionDigits: 1 });
  const labels = {
    v19: 'v19.1.0',
    v20: `v${reads.version.split('+')[0]}`,
    gh: `GitHub CLI ${gh}`,
  };
  const timing = arms
    .map(arm => {
      const row = perf[arm];
      return `| ${labels[arm]} | ${[
        'startup',
        'first',
        'repeat',
        'wall',
        'cpu',
        'peak',
      ]
        .map(k => row[k]?.toFixed(1) ?? 'Included')
        .join(' | ')} |`;
    })
    .join('\n');
  const batch = ['cli', 'mcp']
    .map(key => {
      const { separate, grouped } = reads[key];
      for (const r of [separate, grouped]) {
        assert.equal(r.coveredLines, 11);
        assert.equal(r.returnedLines, 9);
        assert(
          ['inputBytes', 'replyBytes', 'elapsedMs', 'calls'].every(
            k => Number.isFinite(r[k]) && r[k] > 0
          )
        );
      }
      const delta = k => `${f(separate[k])} → ${f(grouped[k])}`;
      return `| ${key.toUpperCase()} | ${[
        'calls',
        'inputBytes',
        'replyBytes',
        'elapsedMs',
      ]
        .map(delta)
        .join(' | ')} |`;
    })
    .join('\n');
  const link = `../${results(localBuild)}`;
  function cpu(base) {
    const pct = 100 * (perf.v20.cpu / perf[base].cpu - 1);
    return `${Math.abs(pct).toFixed(1)}% ${pct < 0 ? 'less' : 'more'}`;
  }
  const invalid = sum(tools.map(t => +t.invalidTotal));
  const host = meta.host.replace(
    /^macOS-([\d.]+)-(arm64|x86_64)-.*$/,
    'macOS $1 ($2)'
  );
  const targets = [
    ['startup', 80, 'ms'],
    ['cpu', 90, 'ms'],
    ['peak', 25, 'MB'],
  ].map(([key, limit, unit]) => {
    const actual = perf.v20[key];
    return `${key === 'cpu' ? 'CPU' : key} ${actual <= limit ? 'met' : 'exceeded'} the ${limit} ${unit} target`;
  });
  const readiness = localBuild
    ? `../packages/octocode-benchmark/results/release-${reads.version.split('+')[0]}/README.md`
    : '#production-readiness';
  const rerun = localBuild
    ? 'measure-a-local-development-build'
    : 'refresh-the-release-benchmark';
  const study = localBuild
    ? '#latest-paid-comparison'
    : '#paid-results-compared-with-the-last-v20-build';
  const heading = localBuild ? 'Local build check' : 'Packaged release check';
  const suite = localBuild
    ? `local suite (${reads.version}, SHA-256 ${pin.slice(0, 12)})`
    : 'packaged suite';
  return `## ${heading}

**${meta.started.slice(0, 10)} · ${tools.length}/${tools.length} tools passed the ${suite}** on ${host}. For two GitHub reads, v20 used ${cpu('v19')} CPU time than v19 and ${cpu('gh')} than GitHub CLI. These measurements cover tool execution. See [the model study](${study}) for research costs and [production readiness](${readiness}) for platform coverage.

| Setup | Startup ms | One read ms | Repeat ms | Two reads ms | CPU ms | Peak MB |
|---|---:|---:|---:|---:|---:|---:|
${timing}

Medians cover ${meta.rounds} rounds per setup, with each launch order used twice. All ${meta.validatedReads} reads matched the [pinned license](https://github.com/BurntSushi/ripgrep/blob/${meta.commit}/LICENSE-MIT). Startup is counted once. The peak is the largest sum of process lifetime peaks observed at a response. Short-lived helpers can disappear between samples.

Against the v20 performance goals, ${targets[0]}, ${targets[1]} and ${targets[2]}. These are engineering targets for this fixture.

The separate GitHub CLI cache control used a fresh cache and environment authentication for each pair. All ${meta.cachedControlReads} reads matched. Its two-read medians were ${cached.wall.toFixed(1)} ms elapsed, ${cached.cpu.toFixed(1)} ms CPU and ${cached.peak.toFixed(1)} MB peak memory.

| Local fixture | Call | Elapsed ms, v19 → v20 | CPU ms, v19 → v20 | Footprint MB, v19 → v20 |
|---|---|---:|---:|---:|
${local}

All ${meta.validatedLocalCalls} local calls matched the [100,000-line fixture](#local-speed-and-efficiency). Each workload alternated version order over ${meta.rounds} rounds. The table excludes startup and shows memory at the reply. Timings include contention on a shared host.

| Separate spans → grouped read | Calls | Input bytes | Reply bytes | Elapsed ms |
|---|---:|---:|---:|---:|
${batch}

Both methods returned all nine missing lines. Two lines verified before timing completed the 11-line request. These are single observations, with separate reads first. CLI times include process launches. MCP uses one open session. [Fixture and byte counts](#optimization-checks)

The offline run passed ${f(run.full.checks)} checks in ${run.full.calls} calls using ${run.recorded} recorded responses. The live subset repeated ${run.live.checks} checks in ${run.live.calls} calls. All ${invalid} extra malformed requests were rejected.

### ${localBuild ? 'Local build' : 'Packaged'} tool ratings

A pass requires every check in the tool's group and rejection of all malformed requests. Both graph tools share one check group. The overall total also includes cross-tool checks. Calls count valid and invalid scenarios from the behavior suite. The last column counts separate probes.

| Tool | Rating | Calls | Group checks passed | Invalid requests rejected |
|---|---|---:|---:|---:|
${tools.map(t => `| ${t.tool} | ${t.rating} | ${t.calls} | ${t.checksPassed}/${t.checksTotal} | ${t.rejectedInvalid}/${t.invalidTotal} |`).join('\n')}

[Raw times](${link}/performance.csv) · [Build hashes](${link}/performance.json) · [Tool ratings](${link}/tools.csv) · [Read grouping](${link}/reads.json) · [Verification](${link}/run.json) · [Rerun](../packages/octocode-benchmark/HARNESS.md#${rerun})`;
}

if (import.meta.main) {
  const { values: opts } = parseArgs({
    options: {
      bin: { type: 'string' },
      local: { type: 'boolean' },
      from: { type: 'string' },
      offline: { type: 'string' },
      live: { type: 'string' },
      write: { type: 'boolean' },
      check: { type: 'boolean' },
    },
  });
  assert(
    opts.bin && !!opts.write !== !!opts.check,
    'Supply --bin and one of --check or --write'
  );
  const output = join(root, results(opts.local));
  const directory = opts.write ? resolve(opts.from) : output;
  const raw = Object.fromEntries(
    files.map(name => [name, read(join(directory, name))])
  );
  const bin = digest(readFileSync(opts.bin));
  const run = opts.write
    ? collect(
        JSON.parse(read(opts.offline)),
        JSON.parse(read(opts.live)),
        raw,
        bin
      )
    : JSON.parse(read(join(output, 'run.json')));
  const doc = read(document);
  const next = updateReport(doc, render(raw, run, bin, opts.local), opts.local);
  if (opts.write) {
    mkdirSync(output, { recursive: true });
    for (const key of files) writeFileSync(join(output, key), raw[key]);
    writeFileSync(
      join(output, 'run.json'),
      `${JSON.stringify(run, null, 2)}\n`
    );
    writeFileSync(document, next);
  } else if (doc !== next) throw Error('Benchmark document is stale');
  console.log(
    `${opts.local ? 'Local' : 'Release'} benchmark verified for ${bin}`
  );
}
