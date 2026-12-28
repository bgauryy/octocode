import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import {
  CROSS_TARGETS,
  finishRun,
  pruneRuns,
  RUNS,
  STAGES,
  startRun,
} from './gates.mjs';
import { ROOT } from './lib/workspaces.mjs';

const DEV = fileURLToPath(new URL('./dev.mjs', import.meta.url));
const gates = STAGES.flat();

test('the build runs first, and a failed build stops the rest', () => {
  assert.equal(STAGES[0][0].name, 'build:dev');
  assert.equal(STAGES[0][0].stops, true);
  assert.deepEqual(
    gates.filter(gate => gate.stops),
    [STAGES[0][0]]
  );
});

const stageOf = name =>
  STAGES.findIndex(stage => stage.some(gate => gate.name === name));

test('the core gates run beside the build alone, never beside the Rust suite', () => {
  const core = gates.filter(gate => gate.needs);
  assert.ok(core.length > 0);
  assert.deepEqual(STAGES[0].slice(1), core);
});

test('the Rust suite has the machine to itself', () => {
  assert.equal(STAGES[stageOf('test:rust')].length, 1);
});

test('the local e2e tier runs beside the static check, on the host build of the first stage', () => {
  const e2e = gates.find(gate => gate.name === 'e2e local');
  assert.ok(e2e, 'the gate set runs the local e2e tier');
  // No --bin: the run reads the staged host binary that build:dev just made; no GitHub tier.
  assert.deepEqual(e2e.run, ['node', [DEV, 'e2e', '--tier', 'local']]);
  assert.ok(stageOf(e2e.name) > stageOf('build:dev'));
  assert.deepEqual(
    STAGES[stageOf(e2e.name)].map(gate => gate.name),
    ['check', 'e2e local']
  );
  // Its summary fact counts the failed and unverified checks of a finished run.
  const log =
    'FAIL localSearch · a · b\n     x\nUNVERIFIED clasify · c · d: no key\n\nledger: /x/ledger.json\n';
  assert.equal(e2e.fact(log), '1 failed, 1 unverified checks');
  assert.equal(e2e.fact('e2e: did not start'), undefined);
});

test('every gate has its own name, so each writes its own log', () => {
  const names = gates.map(gate => gate.name.replace(/[^a-z0-9]+/gi, '-'));
  assert.equal(new Set(names).size, names.length);
});

test('every dev task a gate runs is a task the runner lists', () => {
  const { stdout } = spawnSync('node', [DEV, '--help'], { encoding: 'utf8' });
  const tasks = new Set(
    [...stdout.matchAll(/^ {2}(\S+) {2}/gm)].map(match => match[1])
  );
  assert.ok(tasks.has('gates'), 'the runner lists the gate set itself');
  for (const {
    name,
    run: [command, args],
  } of gates) {
    if (command === 'node' && args[0] === DEV)
      assert.ok(tasks.has(args[1]), `${name}: ${args[1]}`);
  }
});

test('heavy target/-locking Cargo writers run in disjoint stages instead of contending on .cargo-lock', () => {
  const stages = ['build:dev', 'docs:rust', 'check', 'test:rust'].map(stageOf);
  assert.equal(new Set(stages).size, stages.length);
});

test('check:cross type-checks a Windows and a Linux target that PLATFORMS defines, in target dirs no other gate writes', () => {
  const { PLATFORMS } = createRequire(import.meta.url)(
    path.join(ROOT, 'packages', 'octocode-native', 'bin', 'platform.cjs')
  );
  const cross = gates.find(gate => gate.name === 'check:cross');
  assert.ok(cross, 'the gate set type-checks the cross targets');
  const [command, [script, ...args]] = cross.run;
  assert.equal(command, 'node');
  assert.equal(
    script,
    path.join(
      ROOT,
      'packages',
      'octocode-native',
      'scripts',
      'build-native.cjs'
    )
  );
  assert.deepEqual(args, [
    '--check',
    ...CROSS_TARGETS.flatMap(target => ['--target', target]),
  ]);
  for (const target of CROSS_TARGETS) assert.ok(PLATFORMS[target], target);
  assert.deepEqual(
    CROSS_TARGETS.map(target => PLATFORMS[target].os).toSorted(),
    ['linux', 'win32'],
    'one target outside unix, one unix target other than macOS'
  );
  // build-native gives each --target its own target/platforms/<platform>/ dir; no other gate passes one.
  for (const other of gates.filter(gate => gate !== cross)) {
    assert.ok(!other.run[1].includes('--target'), other.name);
  }
  assert.notEqual(stageOf(cross.name), stageOf('test:rust'));
  assert.ok(
    !cross.needs,
    'a missing cross tool fails the gate, never skips it'
  );
});

test("check:cross's summary names each failed platform with its first error line", () => {
  const { fact } = gates.find(gate => gate.name === 'check:cross');
  const table = [
    'platform        result  seconds  first error',
    'win32-x64-msvc  failed  41.3     error[E0425]: cannot find value `x` (crates/a/src/b.rs:3:5)',
    'linux-x64-gnu   failed  0.1      cargo-zigbuild is missing: cargo install --locked cargo-zigbuild',
    'build-native: 2 of 2 platform(s) failed in 41.4s',
  ].join('\n');
  const note = fact(`[win32-x64-msvc] failed: cargo exited 101\n\n${table}\n`);
  assert.match(
    note,
    /win32-x64-msvc · failed · 41\.3 · error\[E0425\].*crates\/a\/src\/b\.rs:3:5/
  );
  assert.match(
    note,
    /linux-x64-gnu · failed · 0\.1 · cargo-zigbuild is missing: cargo install --locked cargo-zigbuild/
  );
  assert.equal(
    fact(
      'platform  result\nlinux-x64-gnu  ok  9.0\nbuild-native: 2 platform(s) ok in 9.1s\n'
    ),
    'build-native: 2 platform(s) ok in 9.1s'
  );
});

test('mcp tests run in stage 2 right after config tests', () => {
  const stage2Names = STAGES[1].map(gate => gate.name);
  const configIdx = stage2Names.indexOf('config tests');
  const mcpIdx = stage2Names.indexOf('mcp tests');
  assert.ok(configIdx >= 0);
  assert.equal(mcpIdx, configIdx + 1);
  assert.deepEqual(STAGES[1][mcpIdx].run, [
    'yarn',
    ['workspace', '@octocodeai/octocode-mcp', 'test'],
  ]);
});

test('graph package tests use the build from the first stage', () => {
  assert.equal(stageOf('graph tests'), 1);
  assert.deepEqual(gates.find(gate => gate.name === 'graph tests').run, [
    'yarn',
    ['workspace', '@octocodeai/octocode-graph', 'test:run'],
  ]);
});

test('contract regeneration is one locked run that typechecks core before anything else', async () => {
  const { STEPS } = await import('./contracts-regen.mjs');
  assert.equal(STEPS[0][0], 'core typecheck');
  assert.deepEqual(STEPS.map(([what]) => what).slice(1), [
    'core build',
    'install pinned dependencies',
    'graph contract typecheck',
    'generate the tool contract',
    'generate the config contract',
    'tool-flow route table',
  ]);
  const { stdout } = spawnSync('node', [DEV, '--help'], { encoding: 'utf8' });
  assert.match(
    stdout,
    /contracts:regen\s+Regenerate the tool contract, one run at a time/
  );
});

test('gate logs live in the repository scratch space, never the OS temp dir', () => {
  assert.equal(RUNS, path.join(ROOT, '.octocode', 'tmp', 'gates'));
});

test('a new run keeps only itself and the runs a live process still writes', t => {
  const runs = fs.mkdtempSync(path.join(os.tmpdir(), 'gates-runs-'));
  t.after(() => fs.rmSync(runs, { recursive: true, force: true }));
  const live = 4242,
    dead = 4343;
  const at = minute => ({ now: new Date(Date.UTC(2026, 0, 1, 0, minute)) });
  const finished = startRun(runs, { ...at(0), pid: live });
  finishRun(finished);
  const interrupted = startRun(runs, { ...at(1), pid: dead });
  const writing = startRun(runs, { ...at(2), pid: live });
  const current = startRun(runs, at(3));
  fs.writeFileSync(path.join(current, 'build-dev.log'), 'log');
  pruneRuns(runs, current, pid => pid === live || pid === process.pid);
  const left = fs
    .readdirSync(runs)
    .map(name => path.join(runs, name))
    .toSorted();
  assert.deepEqual(left, [writing, current].toSorted());
  assert.ok(fs.existsSync(path.join(current, 'build-dev.log')));
  assert.ok(!fs.existsSync(finished) && !fs.existsSync(interrupted));
  assert.ok(
    path.basename(current).startsWith('2026-01-01T00-03-00-000Z-'),
    'run folders sort by start time'
  );
});
