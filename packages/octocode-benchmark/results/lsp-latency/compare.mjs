// Compare the complete hover to a checked reference. Diagnostic metadata
// can arrive after the first hover, so also report exact whole-reply matches.
import fs from 'node:fs';
import path from 'node:path';
import { isDeepStrictEqual } from 'node:util';
import { containsSymbol, workloads } from './repositories.mjs';

// The first controls predate workload IDs. Never infer future workloads by size.
const legacy = new Map([
  [16, '--repos'],
  [20, '--scale'],
  [24, '--stress'],
]);
const nonnegative = value => Number.isFinite(value) && value >= 0;

function read(file) {
  const run = JSON.parse(fs.readFileSync(file, 'utf8'));
  const old = !Object.hasOwn(run, 'workload') && !Object.hasOwn(run, 'anchors');
  const workload = old ? legacy.get(run.agents) : run.workload;
  const targets = workloads.get(workload);
  if (
    !targets ||
    run.agents !== targets.length ||
    (!old && !isDeepStrictEqual(run.anchors, targets))
  )
    throw new Error(`Invalid workload or anchors in ${file}`);
  if (
    !Number.isSafeInteger(run.load) ||
    run.load < 0 ||
    (run.servers !== undefined &&
      run.servers !== 0 &&
      run.servers !== new Set(targets.map(([repo]) => repo)).size) ||
    (run.reference === true && (!run.servers || run.load !== 0)) ||
    (run.byRepo !== undefined && (run.byRepo !== true || !run.independent)) ||
    (run.independent !== undefined &&
      (run.independent !== true ||
        run.servers !== 0 ||
        workload !== '--fleet' ||
        run.reference !== false)) ||
    run.repeats !== 0 ||
    !nonnegative(run.startLoad) ||
    !nonnegative(run.wallMs) ||
    !Array.isArray(run.samples) ||
    run.samples.length !== targets.length * 2
  )
    throw new Error(`Invalid round in ${file}`);
  const keys = new Set();
  const coldEnd = new Map();
  const repeatStart = new Map();
  for (const { stage, i, ms, endMs, result } of run.samples) {
    const key = `${stage}-${i}`;
    if (
      !['cold', 'repeat'].includes(stage) ||
      !Number.isInteger(i) ||
      !targets[i] ||
      keys.has(key) ||
      !result ||
      typeof result !== 'object' ||
      Array.isArray(result) ||
      (result.results !== undefined &&
        (!Array.isArray(result.results) ||
          result.results.length !== 1 ||
          result.data !== undefined)) ||
      !nonnegative(ms) ||
      ms > run.wallMs + 0.5 ||
      (old
        ? endMs !== undefined
        : !nonnegative(endMs) || endMs < ms || endMs > run.wallMs + 0.5)
    )
      throw new Error(`Unexpected sample in ${file}: ${key}`);
    keys.add(key);
    if (!old) {
      const batch = run.independent ? i : 0;
      if (stage === 'cold')
        coldEnd.set(batch, Math.max(coldEnd.get(batch) ?? 0, endMs));
      else
        repeatStart.set(
          batch,
          Math.min(repeatStart.get(batch) ?? Infinity, endMs - ms)
        );
    }
  }
  // Sample times round to tenths of a millisecond, wall time to milliseconds.
  for (const [batch, end] of coldEnd) {
    if (repeatStart.get(batch) + 0.2 < end)
      throw new Error(`Overlapping batches in ${file}`);
  }
  if (run.byRepo) {
    const last = new Map();
    const pairs = new Map(run.samples.map(s => [s.stage + s.i, s]));
    for (const [i, [repo]] of targets.entries()) {
      const { endMs, ms } = pairs.get('cold' + i);
      if (endMs - ms + 0.2 < (last.get(repo) ?? 0))
        throw new Error(`Overlapping private sessions for ${repo} in ${file}`);
      last.set(repo, pairs.get('repeat' + i).endMs);
    }
  }
  return { ...run, targets };
}

const dataOf = result => result.data ?? result.results?.[0]?.data ?? result;

function issue(result) {
  const data = dataOf(result);
  if (data.errorCode) return data.errorCode;
  if (data.error || result.error || result.results?.[0]?.status === 'error')
    return 'error';
  if (!data.hover) return 'missing';
  if (
    data.lsp?.fellBackFrom ||
    (data.lsp?.level && data.lsp.level !== 'server')
  )
    return 'fallback';
  if (data.isPartial || data.partialReasons?.length) return 'partial';
  if (data.lsp?.analysisContext?.anchorErrorCount) return 'anchorError';
  return undefined;
}

// Replay only. Decide from the first response, without looking at the reference
// or the retry. The transport distinguishes activity from idle in the error
// message. A generic retry hint appears on both and cannot establish progress.
function retrySignal(data) {
  if (data.partialReasons?.includes('languageServerIndexing'))
    return 'indexing';
  if (
    data.errorCode === 'timeout' &&
    data.retryable === true &&
    typeof data.error === 'string' &&
    data.error.includes('the server was still working when the wait ended')
  )
    return 'busyTimeout';
  return 'none';
}

const audit = process.argv[2] === '--retry-audit';
const [reference, ...files] = process.argv.slice(audit ? 3 : 2);
if (!files.length)
  throw new Error(
    'Usage: node compare.mjs [--retry-audit] reference.json run.json ...'
  );
const ref = read(reference);
const repositories = ref.targets;
// Retain the original CSV format for archived comparisons. Current rounds
// also expose server sharing and time to the answer including the cold wait.
const detailed = ref.servers !== undefined;
const expected = repositories.map(([repo, , line, name], i) => {
  const [cold, repeat] = ['cold', 'repeat'].map(
    stage =>
      ref.samples.find(sample => sample.i === i && sample.stage === stage)
        .result
  );
  const hover = dataOf(cold).hover;
  if (
    issue(cold) ||
    issue(repeat) ||
    hover?.line !== line ||
    !containsSymbol(hover.contents?.value, name) ||
    !isDeepStrictEqual(hover, dataOf(repeat).hover)
  )
    throw new Error(`Check reference for ${repo}/${name} at line ${line}`);
  return { cold, repeat, hover };
});
const showSchedule = ref.workload === '--fleet';
const rows = [
  [
    'label',
    'load',
    'startload',
    'wallMs',
    'stage',
    'i',
    'repo',
    'name',
    'ms',
    'outcome',
    'exact',
    'diagnostics',
    'errors',
    ...(detailed ? ['servers', 'endMs', 'cargoOffline'] : []),
    ...(audit ? ['retrySignal', 'resultBytes'] : []),
    ...(showSchedule ? ['schedule'] : []),
  ],
];
for (const file of files) {
  const {
    load,
    startLoad,
    wallMs,
    samples,
    targets,
    servers,
    cargoOffline,
    independent,
    byRepo,
  } = read(file);
  if (targets !== repositories)
    throw new Error(`Different workloads in ${file} and ${reference}`);
  const label = path.parse(file).name;
  for (const { stage, i, ms, endMs, result } of samples) {
    const [repo, , , name] = repositories[i];
    const original = expected[i][stage];
    const data = dataOf(result);
    const outcome =
      issue(result) ??
      (isDeepStrictEqual(data.hover, expected[i].hover) ? 'ok' : 'mismatch');
    const diag = data.lsp?.analysisContext;
    rows.push([
      label,
      load,
      startLoad.toFixed(2),
      wallMs,
      stage,
      i,
      repo,
      name,
      ms,
      outcome,
      isDeepStrictEqual(result, original),
      diag?.diagnostics ?? 'none',
      diag?.errorCount ?? '',
      ...(detailed ? [servers ?? '', endMs ?? '', cargoOffline ?? ''] : []),
      ...(audit
        ? [
            stage === 'cold' ? retrySignal(data) : '',
            Buffer.byteLength(JSON.stringify(result)),
          ]
        : []),
      ...(showSchedule
        ? [byRepo ? 'byRepo' : independent ? 'independent' : 'barrier']
        : []),
    ]);
  }
}
for (const row of rows) {
  const fields = row.map(value =>
    typeof value === 'string' && /[",\r\n]/.test(value)
      ? `"${value.replaceAll('"', '""')}"`
      : value
  );
  process.stdout.write(`${fields.join(',')}\n`);
}
