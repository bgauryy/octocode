import assert from 'node:assert/strict';
import { test } from 'node:test';
import { compileArrivals } from '../src/arrivals.mjs';
import { Simulator } from '../src/engine.mjs';

const spec = {
  flow: {
    version: 1,
    name: 'Concurrent arrivals',
    agents: [{ id: 'scheduler' }, { id: 'worker' }, { id: 'foreground' }],
    nodes: [
      {
        id: 'interactive',
        type: 'tool',
        agent: 'foreground',
        at: 5,
        duration: 1,
        priority: 5,
      },
    ],
    policies: { toolConcurrency: 1 },
  },
  templates: {
    work: [
      {
        id: 'dispatch',
        agent: 'scheduler',
        type: 'message',
        to: 'worker',
        buffered: true,
        duration: 1,
      },
      {
        id: 'read',
        agent: 'worker',
        type: 'tool',
        after: ['dispatch'],
        duration: 10,
        tokens: 10,
        evidence: ['fact'],
      },
      {
        id: 'check',
        agent: 'worker',
        type: 'verify',
        requires: ['fact'],
        after: ['read'],
      },
    ],
  },
  sources: [
    {
      id: 'recurring',
      type: 'timer',
      start: 0,
      every: 2,
      count: 3,
      template: 'work',
    },
    {
      id: 'hooks',
      type: 'webhook',
      template: 'work',
      events: [
        { id: 'job', at: 3 },
        { id: 'job', at: 4 },
      ],
    },
  ],
};

test('independent arrivals overlap existing jobs, deduplicate, and isolate evidence', () => {
  const { flow, arrivals } = compileArrivals(spec);
  assert.deepEqual(
    arrivals.map(job => job.at),
    [0, 2, 4, 3]
  );
  assert.deepEqual(arrivals.at(-1).duplicates, [4]);
  const run = new Simulator(flow).run();
  assert.equal(run.status, 'complete');
  assert.equal(run.verified.size, 4);
  assert.equal(run.spans.find(span => span.task === 'interactive').start, 11);
  const secondSend = arrivals[1].tasks[0];
  assert.equal(
    run.events.find(
      event => event.type === 'message-persisted' && event.task === secondSend
    ).time,
    3
  );
});

test('ambiguous webhook retry and unknown templates fail before scheduling', () => {
  const conflicting = structuredClone(spec);
  conflicting.templates.other = conflicting.templates.work;
  conflicting.sources[1].events[1].template = 'other';
  assert.throws(() => compileArrivals(conflicting), /Conflicting/);
  const missing = structuredClone(spec);
  missing.sources[0].template = 'missing';
  assert.throws(() => compileArrivals(missing), /Unknown/);
});

test('aging admits old background work while foreground arrivals remain queued', () => {
  const workload = {
    flow: {
      version: 1,
      name: 'Sustained foreground',
      agents: [{ id: 'fg' }, { id: 'bg' }],
      nodes: [{ id: 'background', type: 'tool', agent: 'bg', duration: 6 }],
      policies: { toolConcurrency: 1 },
    },
    templates: {
      fg: [
        { id: 'read', agent: 'fg', type: 'tool', duration: 6, priority: 10 },
      ],
    },
    sources: [
      {
        id: 'traffic',
        type: 'timer',
        start: 0,
        every: 2,
        count: 20,
        template: 'fg',
      },
    ],
  };
  const { flow } = compileArrivals(workload);
  const without = new Simulator(flow).run();
  const withAging = new Simulator({
    ...flow,
    policies: { ...flow.policies, priorityAgingMs: 12 },
  }).run();
  assert.equal(without.spans.find(s => s.task === 'background').start, 120);
  assert.equal(withAging.spans.find(s => s.task === 'background').start, 12);
  assert.equal(withAging.status, 'complete');
  assert.equal(withAging.metrics.tools, without.metrics.tools);
});
