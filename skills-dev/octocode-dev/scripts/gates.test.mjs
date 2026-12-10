import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { finishRun, pruneRuns, RUNS, STAGES, startRun } from './gates.mjs';
import { ROOT } from './lib/workspaces.mjs';

const DEV = fileURLToPath(new URL('./dev.mjs', import.meta.url));
const gates = STAGES.flat();

test('the build runs alone and first, and a failed build stops the rest', () => {
  assert.equal(STAGES[0].length, 1);
  assert.equal(STAGES[0][0].name, 'build:dev');
  assert.equal(STAGES[0][0].stops, true);
  assert.deepEqual(
    gates.filter(gate => gate.stops),
    [STAGES[0][0]]
  );
});

const stageOf = name =>
  STAGES.findIndex(stage => stage.some(gate => gate.name === name));

test('the core gates run in a stage of their own, after the Rust suite', () => {
  const core = gates.filter(gate => gate.needs);
  assert.ok(core.length > 0);
  for (const gate of core) {
    assert.ok(stageOf(gate.name) > stageOf('test:rust'), gate.name);
    assert.ok(
      STAGES[stageOf(gate.name)].every(other => other.needs),
      `${gate.name} shares its stage only with core gates`
    );
  }
});

test('the local e2e tier runs alone and last, on the host build of the first stage', () => {
  const e2e = gates.find(gate => gate.name === 'e2e local');
  assert.ok(e2e, 'the gate set runs the local e2e tier');
  // No --bin: the run reads the staged host binary that build:dev just made; no GitHub tier.
  assert.deepEqual(e2e.run, ['node', [DEV, 'e2e', '--tier', 'local']]);
  assert.equal(stageOf(e2e.name), STAGES.length - 1);
  assert.deepEqual(STAGES.at(-1), [e2e]);
  assert.ok(stageOf(e2e.name) > stageOf('build:dev'));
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

test('contract regeneration is one locked run that typechecks core before anything else', async () => {
  const { STEPS } = await import('./contracts-regen.mjs');
  assert.equal(STEPS[0][0], 'core typecheck');
  assert.deepEqual(STEPS.map(([what]) => what).slice(1), [
    'core build',
    'install pinned dependencies',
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
