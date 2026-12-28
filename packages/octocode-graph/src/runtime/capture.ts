// Explicit local execution only. Neither a build nor an MCP query can launch this.
import { spawn } from 'node:child_process';
import { mkdir, readFile, readdir, realpath, stat } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { materializeExport, writePinnedManifest } from '../enrich.ts';
import { assertAllowedHostPath, safeContainedFile } from './contain.ts';
import { runHeader } from './lib/run-output.ts';
import { sha256 } from './paging/hash.ts';
import { captureCheck } from './refresh.ts';
import type { GraphData } from './types.ts';

const modes = {
  coverage: { format: 'v8-coverage', extension: '.json' },
  cpu: { format: 'cpuprofile', extension: '.cpuprofile' },
  heap: { format: 'heapprofile', extension: '.heapprofile' },
} as const;

async function recordRun(
  entry: string,
  args: string[],
  raw: string,
  mode: keyof typeof modes,
  timeout: number
) {
  const coverage = mode === 'coverage';
  const flags = coverage ? [] : [`--${mode}-prof`, `--${mode}-prof-dir=${raw}`];
  // Keep workload output away from the CLI's JSON response and never buffer it.
  const group = process.platform !== 'win32';
  const child = spawn(process.execPath, [...flags, '--', entry, ...args], {
    shell: false,
    detached: group,
    stdio: ['ignore', 2, 2],
    env: { ...process.env, NODE_V8_COVERAGE: coverage ? raw : '' },
  });
  let failure: string | undefined;
  const stop = (reason: string) => {
    failure ??= reason;
    if (!child.pid || child.exitCode !== null || child.signalCode !== null)
      return;
    if (group) {
      try {
        process.kill(-child.pid, 'SIGKILL');
        return;
      } catch {
        /* group already exited */
      }
    }
    child.kill('SIGKILL');
  };
  const abort = () => stop('Capture interrupted');
  const timer = setTimeout(
    () => stop(`Capture timed out after ${timeout} ms`),
    timeout
  );
  process.once('SIGTERM', abort);
  process.once('SIGINT', abort);
  try {
    await new Promise<void>((done, fail) => {
      child.once('error', fail);
      child.once('close', (code, signal) => {
        if (failure || code !== 0)
          fail(
            new Error(
              failure ?? `Node workload failed (${signal ?? `exit ${code}`})`
            )
          );
        else done();
      });
    });
  } finally {
    clearTimeout(timer);
    process.off('SIGINT', abort);
    process.off('SIGTERM', abort);
  }
}

export async function capture(argv: string[], usage: string) {
  const split = argv.indexOf('--');
  const entry = argv[split + 1];
  if (split < 0 || !entry || entry.startsWith('-')) throw new Error(usage);
  const option = { type: 'string' } as const;
  const { values, positionals } = parseArgs({
    args: argv.slice(0, split),
    allowPositionals: true,
    options: {
      out: option,
      mode: option,
      revision: option,
      workload: option,
      stacks: { type: 'boolean' },
      'comparison-key': option,
      'timeout-ms': option,
    },
  });
  if (
    positionals.length !== 1 ||
    !values.out ||
    values.workload === '' ||
    values.revision === ''
  )
    throw new Error(usage);
  const mode = values.mode ?? 'coverage';
  if (mode !== 'coverage' && mode !== 'cpu' && mode !== 'heap')
    throw new Error('--mode must be coverage, cpu or heap');
  if (
    mode === 'coverage' &&
    (values.stacks || values['comparison-key'] !== undefined)
  )
    throw new Error('--stacks and --comparison-key need --mode cpu or heap');
  if (
    values['comparison-key'] !== undefined &&
    !values['comparison-key'].trim()
  )
    throw new Error('Empty comparison key');
  const timeout = Number(values['timeout-ms'] ?? 60000);
  if (!Number.isInteger(timeout) || timeout < 1 || timeout > 2147483647)
    throw new Error('Invalid --timeout-ms');
  const run = assertAllowedHostPath(positionals[0], 'saved run');
  const out = assertAllowedHostPath(values.out, 'capture output');
  const header = runHeader(run);
  if (typeof header?.root !== 'string')
    throw new Error('Capture requires an explicit saved build directory.');
  const root = assertAllowedHostPath(header.root, 'graph root');
  // Resolve the user's entry from the caller's cwd, never from an action stored in a graph.
  const script = safeContainedFile(
    root,
    await realpath(resolve(entry)),
    'Node entry'
  );
  if (!/\.[cm]?[jt]s$/i.test(script.rel) || !(await stat(script.abs)).isFile())
    throw new Error('Expected a JavaScript or TypeScript entry file');
  const base = join(run, 'data.json');
  const bytes = await readFile(base, 'utf8');
  const graph = JSON.parse(bytes) as GraphData;
  if (
    graph.enrichment ||
    !Array.isArray(graph.files) ||
    !graph.files.some(f => f.id === script.rel && f.kind !== 'package')
  )
    throw new Error('Node entry must belong to the original saved graph scope');
  const check = captureCheck(run, graph, header.root);
  const isPartial = graph.coverage?.isPartial ?? null;
  const digest = sha256(bytes);
  const revision = values.revision ?? `sha256:${digest}`;
  const workload = values.workload ?? script.rel;
  await check('before launch');
  await mkdir(out, { mode: 0o700 });
  const raw = join(out, 'raw');
  await mkdir(raw, { mode: 0o700 });
  await recordRun(script.abs, argv.slice(split + 2), raw, mode, timeout);
  await check('after execution');
  const { format, extension } = modes[mode];
  const providers = (await readdir(raw, { withFileTypes: true }))
    .filter(f => f.isFile() && f.name.endsWith(extension))
    .map(f => f.name)
    .sort()
    .map(name => ({
      format,
      file: join(raw, name),
      sourceRoot: root,
      workload,
      stacks: values.stacks,
      comparisonKey: values['comparison-key'],
    }));
  if (!providers.length) throw new Error(`No ${format} artifacts recorded`);
  const manifest = join(out, 'manifest.json');
  const measured = join(out, 'measured.json');
  await writePinnedManifest(digest, manifest, { revision, providers });
  const records = await materializeExport(base, manifest, measured);
  const sum = (field: string) =>
    records.reduce((n, record) => n + Number(record[field] ?? 0), 0);
  return {
    result: measured,
    manifest,
    mode,
    workload,
    revision,
    baseSha256: digest,
    artifacts: records.length,
    ...(mode === 'coverage' && {
      fileObservations: sum('relations'),
      unmappedScripts: sum('unmappedScripts'),
    }),
    isPartial,
    next: { result: measured, query: `evidence ${JSON.stringify(script.rel)}` },
  };
}
