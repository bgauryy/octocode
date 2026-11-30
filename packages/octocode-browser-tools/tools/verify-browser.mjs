#!/usr/bin/env node
// Runs the existing node:test browser cases; no second browser transport or profile manager.
import { spawn } from 'node:child_process';
import { statSync } from 'node:fs';
import { createInterface } from 'node:readline';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { browserCases } from './browser-verification-cases.mjs';

const root = resolve(import.meta.dirname, '..');
export function selectCases(ids = []) {
  const wanted = new Set(ids.length ? ids : browserCases.map(row => row.id));
  for (const id of wanted)
    if (!browserCases.some(row => row.id === id))
      throw new Error(`Unknown browser scenario: ${id}`);
  return browserCases.filter(row => wanted.has(row.id));
}

export function checkInventory(cases = browserCases) {
  const seen = new Set();
  for (const row of cases) {
    if (seen.has(row.id) || !row.outcome || !row.limits || !row.files.length)
      throw new Error(`Invalid browser scenario: ${row.id}`);
    seen.add(row.id);
    for (const file of row.files)
      if (
        !/^tests\/unit\/[\w-]+\.test\.mjs$/.test(file) ||
        !statSync(join(root, file)).isFile()
      )
        throw new Error(`Missing browser scenario test: ${file}`);
  }
  return [...new Set(cases.flatMap(row => row.files))];
}

export function readSummaryLine(summary, line) {
  const match = /^# (tests|pass|fail|cancelled|skipped|todo) (\d+)$/.exec(line);
  if (match) summary[match[1]] = Number(match[2]);
}

export function requireRunnerEnvironment(env = process.env) {
  // Options can filter, shard, preload code or change test isolation. Require a
  // standalone, explicitly selected runner instead of maintaining a partial denylist.
  for (const name of ['NODE_OPTIONS', 'NODE_TEST_CONTEXT'])
    if (env[name]?.trim())
      throw new Error(
        `Browser proof requires ${name} unset; inherited Node runner configuration can omit required scenarios`
      );
}

export function requireProof(summary, code, env = process.env) {
  requireRunnerEnvironment(env);
  if (
    code !== 0 ||
    !summary.tests ||
    summary.pass !== summary.tests ||
    summary.fail !== 0 ||
    summary.cancelled !== 0 ||
    summary.skipped !== 0 ||
    summary.todo !== 0
  )
    throw new Error(
      `Browser proof incomplete: ${JSON.stringify({ code, ...summary })}`
    );
}

async function handshake() {
  if (process.platform === 'linux' && process.getuid?.() === 0)
    throw new Error(
      'Run browser proof as a non-root user with the Chrome sandbox enabled'
    );
  const { skip, withSite } =
    await import('../tests/unit/tool-depth-fixture.mjs');
  if (skip) throw new Error(skip);
  await withSite(async ({ connection, ok, read }) => {
    const reply = await ok('cdp', { connection, method: 'Browser.getVersion' });
    const row = reply.flow?.steps?.[0];
    const version = row?.data?.next?.query?.file
      ? JSON.parse(read(row.data.next.query.file))
      : row?.data;
    if (!version?.product || !version.protocolVersion)
      throw new Error(
        'Chrome did not return a valid Browser.getVersion handshake'
      );
    process.stdout.write(
      `Chrome handshake: ${version.product}; protocol ${version.protocolVersion}\n`
    );
  });
}

async function child(command, args, options = {}) {
  const { observe, ...spawnOptions } = options;
  const active = spawn(command, args, { cwd: root, ...spawnOptions });
  const forward = signal => active.kill(signal);
  const interrupt = () => forward('SIGINT');
  const terminate = () => forward('SIGTERM');
  process.on('SIGINT', interrupt);
  process.on('SIGTERM', terminate);
  try {
    return await new Promise((done, reject) => {
      active.once('error', reject);
      active.once('close', code => done(code));
      observe?.(active);
    });
  } finally {
    process.off('SIGINT', interrupt);
    process.off('SIGTERM', terminate);
  }
}

export async function main(args = process.argv.slice(2)) {
  const [mode = '--check', ...ids] = args;
  if (!['--check', '--list', '--run'].includes(mode))
    throw new Error(
      'Usage: node tools/verify-browser.mjs --check|--list|--run [scenario ...]'
    );
  const cases = selectCases(ids);
  const files = checkInventory(cases);
  if (mode !== '--run') {
    process.stdout.write(
      `${JSON.stringify({ mode, cases, files }, null, 2)}\n`
    );
    return;
  }
  requireRunnerEnvironment();
  // The established wrapper owns task temp, child cleanup and signal handling.
  if (process.env.OCTOCODE_BROWSER_PROOF_CHILD !== '1') {
    const code = await child(
      process.execPath,
      [
        resolve(root, '../../scripts/test-tmp.mjs'),
        process.execPath,
        join(import.meta.dirname, 'verify-browser.mjs'),
        ...args,
      ],
      {
        stdio: 'inherit',
        env: { ...process.env, OCTOCODE_BROWSER_PROOF_CHILD: '1' },
      }
    );
    if (code !== 0) throw new Error(`Browser proof runner exited ${code}`);
    return;
  }
  await handshake();
  const summary = {};
  const code = await child(
    process.execPath,
    ['--test', '--test-concurrency=1', '--test-reporter=tap', ...files],
    {
      stdio: ['ignore', 'pipe', 'inherit'],
      observe(active) {
        const lines = createInterface({ input: active.stdout });
        lines.on('line', line => {
          process.stdout.write(`${line}\n`);
          readSummaryLine(summary, line);
        });
      },
    }
  );
  requireProof(summary, code);
  process.stdout.write(
    `Verified ${summary.tests} tests for ${cases.map(row => row.id).join(', ')}; zero skipped.\n`
  );
}

if (
  process.argv[1] &&
  import.meta.url === pathToFileURL(resolve(process.argv[1])).href
)
  main().catch(error => {
    process.stderr.write(`${error.message}\n`);
    process.exitCode = 1;
  });
