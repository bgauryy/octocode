import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Simulator } from '../src/engine.mjs';
import { scenario } from '../src/scenarios.mjs';
import { assess, sweep, runChecks } from '../src/workbench.mjs';
import { composeFlow } from '../src/flows.mjs';

test('assessment handles large bounded histories without spread-stack overflow', () => {
  const s = new Simulator(scenario());
  s.contextSamples = Array.from({ length: 20000 }, () => ({
    time: 0,
    values: Array.from({ length: 32 }, () => ({
      tokens: 1500,
      reserve: 500,
      window: 4000,
    })),
  }));
  assert.equal(assess(s).peak, 0.5);
});
test('policy sweep retains fixed work and excludes blocked cheaper runs from frontier', () => {
  const flow = scenario('research');
  const original = JSON.stringify(flow);
  const runs = sweep(flow);
  assert.equal(JSON.stringify(flow), original);
  assert.equal(runs.length, 11);
  for (const run of runs.filter(r => r.eligible))
    assert.deepEqual(run.verified, runs[0].verified);
  assert.ok(runs.some(r => r.frontier));
  const failed = sweep({
    ...flow,
    policies: { ...flow.policies, artifactCap: 1 },
  });
  assert.ok(failed.every(r => !r.frontier));
});
test('failure suite distinguishes correctly blocked runs from success', () => {
  const results = runChecks(scenario('research'));
  assert.ok(results.every(r => r.status === 'pass'));
  const lost = results.find(r => r.name === 'Lost artifacts');
  assert.match(lost.actual, /blocked/);
});
test('modular graphs namespace local tasks and wire explicit endpoints', () => {
  const f = composeFlow({
    name: 'Two modules',
    agents: [{ id: 'a' }],
    modules: [
      {
        id: 'collect',
        nodes: [
          {
            id: 'read',
            type: 'tool',
            agent: 'a',
            tokens: 500,
            evidence: ['fact'],
          },
        ],
      },
      {
        id: 'verify',
        nodes: [{ id: 'read', type: 'verify', agent: 'a', requires: ['fact'] }],
      },
    ],
    links: [
      {
        from: { module: 'collect', task: 'read' },
        to: { module: 'verify', task: 'read' },
      },
    ],
  });
  assert.deepEqual(f.nodes[1].after, ['collect__read']);
  assert.equal(new Simulator(f).run().status, 'complete');
  assert.throws(
    () =>
      composeFlow({
        name: 'Bad link',
        agents: [{ id: 'a' }],
        modules: [
          { id: 'a', nodes: [{ id: 'read', type: 'llm', agent: 'a' }] },
        ],
        links: [
          {
            from: { module: 'missing', task: 'read' },
            to: { module: 'a', task: 'read' },
          },
        ],
      }),
    /Unknown module endpoint/
  );
});
test('unknown mutation outcome halts instead of retrying a possibly committed write', () => {
  const s = new Simulator({
    version: 1,
    name: 'Unknown commit',
    agents: [{ id: 'a' }],
    nodes: [
      {
        id: 'write',
        type: 'tool',
        agent: 'a',
        readOnly: false,
        failures: 1,
        failureMode: 'unknownOutcome',
      },
    ],
  }).run();
  assert.equal(s.status, 'blocked');
  assert.equal(s.metrics.retries, 0);
  assert.equal(s.metrics.tools, 1);
  assert.equal(s.findings[0].code, 'unknown-outcome');
});

test('CLI evaluates module JSON and rejects unsupported flags with a nonzero exit', async () => {
  const { spawnSync } = await import('node:child_process');
  const cwd = new URL('../', import.meta.url);
  const success = spawnSync(
    process.execPath,
    [
      'tools/evaluate.mjs',
      'examples/research-modules.json',
      '--suite',
      '--sweep',
    ],
    { cwd, encoding: 'utf8' }
  );
  assert.equal(success.status, 0, success.stderr);
  const result = JSON.parse(success.stdout);
  assert.equal(result.status, 'complete');
  assert.equal(result.checks.length, 5);
  assert.equal(result.candidates.length, 11);
  const bad = spawnSync(
    process.execPath,
    ['tools/evaluate.mjs', 'examples/research-modules.json', '--unknown'],
    { cwd, encoding: 'utf8' }
  );
  assert.equal(bad.status, 2);
});

test('cross-module links cannot introduce dependency cycles', () => {
  assert.throws(
    () =>
      composeFlow({
        name: 'Cycle',
        agents: [{ id: 'a' }],
        modules: [
          { id: 'one', nodes: [{ id: 'call', type: 'llm', agent: 'a' }] },
          { id: 'two', nodes: [{ id: 'call', type: 'llm', agent: 'a' }] },
        ],
        links: [
          {
            from: { module: 'one', task: 'call' },
            to: { module: 'two', task: 'call' },
          },
          {
            from: { module: 'two', task: 'call' },
            to: { module: 'one', task: 'call' },
          },
        ],
      }),
    /Cycle/
  );
});
