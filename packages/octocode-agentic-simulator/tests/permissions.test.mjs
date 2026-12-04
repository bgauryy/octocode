import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Simulator } from '../src/engine.mjs';
import { permissionScenario } from '../src/permissions.mjs';
const flow = (nodes, extra = {}) => ({
  version: 1,
  name: 'Boundary test',
  agents: [
    { id: 'a', grants: ['localRead', 'externalRead', 'write', 'egress'] },
    { id: 'b', grants: ['localRead', 'externalRead', 'write', 'egress'] },
  ],
  nodes,
  ...extra,
});
const reach = (s, p) => {
  for (let i = 0; i < 100 && s.status === 'ready' && !p(); i++) s.step();
  assert.ok(p());
};

test('fetch permission and model-ingestion permission are separate, with retrieval cost retained', () => {
  const s = new Simulator(permissionScenario()).run();
  assert.equal(s.status, 'blocked');
  assert.equal(s.metrics.requests, 0);
  assert.equal(s.metrics.toolCost, 0.001);
  assert.ok(s.findings.some(f => f.code === 'external-context-denied'));
  const f = permissionScenario();
  f.policies.allowExternalContext = true;
  assert.equal(new Simulator(f).run().status, 'complete');
});
test('hook allow and user approval cannot override a missing operation grant', () => {
  const s = new Simulator(
    flow([{ id: 'write', type: 'action', agent: 'a', approved: true }], {
      agents: [{ id: 'a', grants: ['localRead'] }],
      hooks: [{ id: 'permit', phase: 'beforeTool', decision: 'allow' }],
    })
  ).run();
  assert.equal(s.metrics.actions, 0);
  assert.equal(s.metrics.hookCalls, 0);
  assert.equal(s.findings[0].code, 'permission-denied');
});

test('omitted grants default to local-read only', () => {
  const noGrants = flow(
    [
      {
        id: 'read',
        type: 'tool',
        agent: 'a',
        source: 'external',
        tokens: 10,
      },
      { id: 'handoff', type: 'message', agent: 'a', to: 'b', tokens: 10 },
      { id: 'write', type: 'action', agent: 'a', approved: true },
    ],
    {
      agents: [
        { id: 'a', scope: 'private-a' },
        { id: 'b', scope: 'private-b' },
      ],
    }
  );
  const sim = new Simulator(noGrants).run();
  assert.deepEqual(sim.flow.agents[0].grants, ['localRead']);
  assert.equal(sim.metrics.tools, 0);
  assert.equal(sim.metrics.actions, 0);
  assert.ok(
    sim.findings.filter(f => f.code === 'permission-denied').length >= 1
  );
});

test('private model admission blocks before billing and local model boundary remains distinct', () => {
  const nodes = [
    {
      id: 'secret',
      type: 'user',
      agent: 'a',
      dataClass: 'private',
      tokens: 300,
    },
    { id: 'request', type: 'llm', agent: 'a', after: ['secret'] },
  ];
  const external = new Simulator(flow(nodes)).run();
  assert.equal(external.metrics.requests, 0);
  assert.equal(external.status, 'blocked');
  const local = new Simulator(
    flow(nodes, { agents: [{ id: 'a', modelBoundary: 'local' }] })
  ).run();
  assert.equal(local.status, 'complete');
});
test('pre-model redaction drops primary references instead of laundering evidence', () => {
  const s = new Simulator(
    flow(
      [
        {
          id: 'fetch',
          type: 'tool',
          agent: 'a',
          source: 'external',
          tokens: 2000,
          evidence: ['fact'],
        },
        { id: 'model', type: 'llm', agent: 'a', after: ['fetch'] },
        {
          id: 'verify',
          type: 'verify',
          agent: 'a',
          requires: ['fact'],
          after: ['model'],
        },
      ],
      {
        hooks: [
          {
            id: 'redact',
            phase: 'beforeModel',
            source: 'external',
            decision: 'redact',
            fee: 0.002,
          },
        ],
      }
    )
  ).run();
  assert.equal(s.metrics.requests, 1);
  assert.equal(s.metrics.hookCost, 0.002);
  assert.equal(s.status, 'blocked');
  assert.equal(s.verified.size, 0);
  assert.ok(s.agents.get('a').blocks.some(b => b.kind === 'redacted'));
});
test('post-tool denial cannot undo committed action, observer cannot block', () => {
  const nodes = [{ id: 'write', type: 'action', agent: 'a' }];
  const denied = new Simulator(
    flow(nodes, {
      hooks: [{ id: 'late', phase: 'afterTool', decision: 'deny', fee: 0.001 }],
    })
  ).run();
  assert.equal(denied.status, 'blocked');
  assert.equal(denied.metrics.actions, 1);
  assert.equal(denied.journal.get('write').status, 'committed');
  const observed = new Simulator(
    flow(nodes, {
      hooks: [
        { id: 'late', phase: 'afterTool', decision: 'deny', mode: 'observe' },
      ],
    })
  ).run();
  assert.equal(observed.status, 'complete');
  assert.equal(observed.metrics.actions, 1);
});

test('post-tool denial preserves mutation invalidation after the effect commits', () => {
  const s = new Simulator(
    flow(
      [
        {
          id: 'read',
          type: 'tool',
          agent: 'a',
          tokens: 100,
          evidence: ['old'],
        },
        {
          id: 'check',
          type: 'verify',
          agent: 'a',
          after: ['read'],
          requires: ['old'],
        },
        {
          id: 'write',
          type: 'tool',
          agent: 'a',
          after: ['check'],
          readOnly: false,
          source: 'external',
          tokens: 10,
          evidence: ['new'],
        },
      ],
      {
        hooks: [
          {
            id: 'late',
            phase: 'afterTool',
            source: 'external',
            decision: 'deny',
          },
        ],
      }
    )
  ).run();
  assert.equal(s.status, 'blocked');
  assert.equal(s.worldVersion, 1);
  assert.equal(s.verified.has('old'), false);
  assert.deepEqual(s.artifacts.get('read').evidence, []);
});
test('hook error uses explicit failure policy and hook fees reconcile without double charging', () => {
  const nodes = [{ id: 'read', type: 'tool', agent: 'a', tokens: 100 }];
  for (const failurePolicy of ['failClosed', 'failOpen']) {
    const s = new Simulator(
      flow(nodes, {
        hooks: [
          {
            id: 'check',
            phase: 'beforeTool',
            decision: 'error',
            failurePolicy,
            fee: 0.003,
          },
        ],
        policies: { toolFee: 0.001 },
      })
    ).run();
    assert.equal(
      s.status,
      failurePolicy === 'failOpen' ? 'complete' : 'blocked'
    );
    assert.equal(s.metrics.hookCost, 0.003);
    assert.equal(
      s.metrics.cost,
      s.metrics.hookCost +
        s.metrics.modelCost +
        s.metrics.memoryCost +
        s.metrics.toolCost
    );
  }
});
test('untrusted provenance survives handoff, masking, stored memory and recall', () => {
  const nodes = [
    {
      id: 'external',
      type: 'tool',
      agent: 'a',
      source: 'external',
      tokens: 3000,
    },
    {
      id: 'store',
      type: 'memoryWrite',
      agent: 'a',
      memoryKey: 'lead',
      tokens: 100,
      after: ['external'],
    },
    {
      id: 'recall',
      type: 'memoryRead',
      agent: 'b',
      memoryKey: 'lead',
      after: ['store'],
    },
    { id: 'call', type: 'llm', agent: 'b', after: ['recall'] },
  ];
  const s = new Simulator(flow(nodes)).run();
  assert.equal(s.metrics.memoryHits, 1);
  assert.equal(s.metrics.requests, 0);
  assert.equal(s.findings.at(-1).code, 'external-context-denied');
  const handoff = new Simulator(
    flow([
      {
        id: 'external',
        type: 'tool',
        agent: 'a',
        source: 'external',
        tokens: 3000,
      },
      {
        id: 'send',
        type: 'message',
        agent: 'a',
        to: 'b',
        tokens: 100,
        mode: 'summary',
        after: ['external'],
      },
      { id: 'call', type: 'llm', agent: 'b', after: ['send'] },
    ])
  ).run();
  assert.equal(handoff.metrics.requests, 0);
  assert.equal(handoff.status, 'blocked');
});
test('cache hits never bypass a revoked model ingestion policy', () => {
  const s = new Simulator(
    flow(
      [
        {
          id: 'data',
          type: 'user',
          agent: 'a',
          source: 'external',
          tokens: 100,
        },
        { id: 'first', type: 'llm', agent: 'a', after: ['data'] },
        { id: 'second', type: 'llm', agent: 'a', after: ['first'] },
      ],
      { policies: { allowExternalContext: true } }
    )
  );
  reach(s, () => s.tasks.get('first').status === 'done');
  assert.ok(s.caches.length > 0);
  s.p.allowExternalContext = false;
  s.run();
  assert.equal(s.metrics.requests, 1);
  assert.equal(s.status, 'blocked');
});
test('resume preserves current grants and cold prompt cache, but durable memory and artifacts survive', () => {
  const s = new Simulator(
    flow([
      {
        id: 'store',
        type: 'memoryWrite',
        agent: 'a',
        memoryKey: 'k',
        tokens: 100,
      },
      { id: 'checkpoint', type: 'checkpoint', agent: 'a', after: ['store'] },
      {
        id: 'read',
        type: 'tool',
        agent: 'a',
        tokens: 200,
        after: ['checkpoint'],
      },
    ])
  );
  reach(s, () => s.tasks.get('checkpoint').status === 'done');
  s.setPermission('a', 'localRead', false);
  s.crash();
  s.resume();
  assert.equal(s.caches.length, 0);
  assert.equal(s.memory.size, 1);
  s.run();
  assert.equal(s.status, 'blocked');
  assert.equal(s.metrics.tools, 0);
});

test('resume can retain provider cache independently of discarded tool memo', () => {
  const input = flow([
    { id: 'first', type: 'llm', agent: 'a' },
    { id: 'checkpoint', type: 'checkpoint', agent: 'a', after: ['first'] },
    { id: 'second', type: 'llm', agent: 'a', after: ['checkpoint'] },
  ]);
  for (const mode of ['cold', 'retain']) {
    const s = new Simulator({ ...input, policies: { resumeCache: mode } });
    reach(s, () => s.tasks.get('checkpoint').status === 'done');
    s.crash();
    s.resume();
    s.run();
    const last = s.spans.find(e => e.task === 'second');
    assert.equal(last.hit > 0, mode === 'retain');
    assert.equal(s.memo.size, 0);
  }
});
test('hook replay after resume re-applies transformations and bills the replay', () => {
  const s = new Simulator(
    flow(
      [
        {
          id: 'external',
          type: 'user',
          agent: 'a',
          source: 'external',
          tokens: 100,
        },
        {
          id: 'checkpoint',
          type: 'checkpoint',
          agent: 'a',
          after: ['external'],
        },
        { id: 'model', type: 'llm', agent: 'a', after: ['checkpoint'] },
        { id: 'finish', type: 'wait', agent: 'a', after: ['model'] },
      ],
      {
        hooks: [
          {
            id: 'redact',
            phase: 'beforeModel',
            source: 'external',
            decision: 'redact',
            fee: 0.001,
          },
        ],
      }
    )
  );
  reach(s, () => s.tasks.get('model').status === 'done');
  s.crash();
  s.resume();
  s.run();
  assert.equal(s.status, 'complete');
  assert.equal(s.metrics.hookCost, 0.002);
});

test('operation metadata cannot downgrade writes or external reads to a local-read grant', () => {
  for (const node of [
    { type: 'action' },
    { type: 'tool', readOnly: false },
    { type: 'tool', source: 'external' },
  ]) {
    const s = new Simulator(
      flow([{ id: 'attempt', agent: 'a', operation: 'localRead', ...node }], {
        agents: [{ id: 'a', grants: ['localRead'] }],
      })
    ).run();
    assert.equal(s.status, 'blocked');
    assert.equal(s.metrics.tools, 0);
    assert.equal(s.metrics.actions, 0);
  }
});
test('memory operations obey grants and before-tool hooks', () => {
  const nodes = [
    {
      id: 'write',
      type: 'memoryWrite',
      agent: 'a',
      memoryKey: 'k',
      tokens: 100,
    },
  ];
  const denied = new Simulator(
    flow(nodes, { agents: [{ id: 'a', grants: [] }] })
  ).run();
  assert.equal(denied.memory.size, 0);
  assert.equal(denied.metrics.memoryCost, 0);
  const hooked = new Simulator(
    flow(nodes, {
      hooks: [{ id: 'deny', phase: 'beforeTool', decision: 'deny' }],
    })
  ).run();
  assert.equal(hooked.memory.size, 0);
  assert.equal(hooked.metrics.hookCalls, 1);
});
test('queued model does not pay twice for the same pre-model transformation', () => {
  const s = new Simulator(
    flow(
      [
        { id: 'long', type: 'llm', agent: 'a', output: 1000 },
        { id: 'waiter', type: 'llm', agent: 'b', output: 200 },
      ],
      {
        policies: { concurrency: 1, budget: 0.04 },
        hooks: [
          { id: 'redact', phase: 'beforeModel', decision: 'redact', fee: 0.01 },
        ],
      }
    )
  ).run();
  assert.equal(s.status, 'complete');
  assert.equal(s.metrics.hookCalls, 2);
  assert.equal(s.metrics.hookCost, 0.02);
});
test('cache layers have independent invalidation and never promise semantic freshness', async () => {
  const { cacheLayers } = await import('../src/cache-layers.mjs');
  const s = new Simulator(
    flow([
      { id: 'read', type: 'tool', agent: 'a', tokens: 100, evidence: ['fact'] },
      {
        id: 'store',
        type: 'memoryWrite',
        agent: 'a',
        memoryKey: 'k',
        tokens: 100,
        after: ['read'],
      },
      { id: 'model', type: 'llm', agent: 'a', after: ['store'] },
    ])
  ).run();
  assert.ok(
    s.memo.size && s.artifacts.size && s.memory.size && s.caches.length
  );
  s.expireCache();
  assert.equal(s.caches.length, 0);
  assert.ok(s.memo.size && s.artifacts.size && s.memory.size);
  s.invalidateWorld();
  assert.equal(s.memo.size, 0);
  assert.equal(s.artifacts.size, 1);
  assert.equal(s.memory.size, 1);
  assert.match(
    cacheLayers(s).find(l => l.name === 'Stored memory').state,
    /0 fresh/
  );
  assert.equal(cacheLayers(s).length, 6);
});

test('agent-local memory is isolated while shared memory is reusable within scope', () => {
  for (const memoryScope of ['agent', 'shared']) {
    const s = new Simulator(
      flow([
        {
          id: 'write',
          type: 'memoryWrite',
          agent: 'a',
          memoryKey: 'k',
          memoryScope,
          tokens: 100,
        },
        {
          id: 'read',
          type: 'memoryRead',
          agent: 'b',
          memoryKey: 'k',
          memoryScope,
          after: ['write'],
        },
      ])
    ).run();
    assert.equal(s.metrics.memoryHits, memoryScope === 'shared' ? 1 : 0);
    const record = [...s.memory.values()][0];
    assert.equal(record.visibility, memoryScope);
    assert.equal(record.owner, 'a');
    assert.equal(record.version, 1);
  }
});
test('shared-memory version preconditions reject concurrent stale writes, and both attempts are billed', () => {
  const s = new Simulator(
    flow([
      {
        id: 'one',
        type: 'memoryWrite',
        agent: 'a',
        memoryKey: 'shared',
        tokens: 100,
        expectedMemoryVersion: 0,
      },
      {
        id: 'two',
        type: 'memoryWrite',
        agent: 'b',
        memoryKey: 'shared',
        tokens: 200,
        expectedMemoryVersion: 0,
      },
    ])
  ).run();
  assert.equal(s.status, 'blocked');
  assert.equal(s.memory.size, 1);
  assert.equal([...s.memory.values()][0].version, 1);
  assert.equal(s.metrics.memoryWrites, 2);
  assert.equal(s.metrics.memoryCost, 2 * s.p.memoryWriteFee);
  assert.ok(s.findings.some(f => f.code === 'memory-write-conflict'));
});
test('unguarded shared-memory overwrites are visible findings rather than hidden coordination', () => {
  const s = new Simulator(
    flow([
      {
        id: 'one',
        type: 'memoryWrite',
        agent: 'a',
        memoryKey: 'shared',
        tokens: 100,
      },
      {
        id: 'two',
        type: 'memoryWrite',
        agent: 'b',
        memoryKey: 'shared',
        tokens: 200,
        after: ['one'],
      },
    ])
  ).run();
  assert.ok(s.findings.some(f => f.code === 'unguarded-memory-overwrite'));
  assert.equal([...s.memory.values()][0].version, 2);
});
