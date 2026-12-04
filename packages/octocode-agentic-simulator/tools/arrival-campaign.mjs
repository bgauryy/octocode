import { compileArrivals } from '../src/arrivals.mjs';
import { Simulator } from '../src/engine.mjs';

const workers = 256;
const agents = [
  { id: 'foreground' },
  ...Array.from({ length: workers }, (_, i) => ({ id: `w${i}` })),
];
const templates = Object.fromEntries(
  agents.slice(1).map(({ id }) => [
    id,
    [
      {
        id: 'read',
        type: 'tool',
        agent: id,
        duration: 20,
        tokens: 10,
        evidence: ['fact'],
      },
      {
        id: 'verify',
        type: 'verify',
        agent: id,
        duration: 1,
        requires: ['fact'],
        after: ['read'],
      },
    ],
  ])
);
const sources = [
  {
    id: 'periodic',
    type: 'timer',
    start: 0,
    every: 25,
    count: 8,
    template: 'w0',
  },
  {
    id: 'webhooks',
    type: 'webhook',
    events: Array.from({ length: 2048 }, (_, i) => ({
      id: `job${i}`,
      at: Math.floor(i / 512) * 50,
      template: `w${i % workers}`,
    })),
  },
];

function sustained() {
  return [0, 120].map(priorityAgingMs => {
    const { flow } = compileArrivals({
      flow: {
        version: 1,
        name: 'Sustained foreground arrivals',
        agents: [{ id: 'foreground' }, { id: 'background' }],
        nodes: [
          { id: 'background', type: 'tool', agent: 'background', duration: 20 },
        ],
        policies: { toolConcurrency: 1, maxEvents: 20000, priorityAgingMs },
      },
      templates: {
        foreground: [
          {
            id: 'request',
            type: 'tool',
            agent: 'foreground',
            duration: 6,
            priority: 5,
          },
        ],
      },
      sources: [
        {
          id: 'traffic',
          type: 'timer',
          template: 'foreground',
          start: 0,
          every: 2,
          count: 2000,
        },
      ],
    });
    const sim = new Simulator(flow).run();
    return {
      priorityAgingMs,
      status: sim.status,
      foregroundArrivals: 2000,
      backgroundQueueMs:
        sim.spans.find(span => span.task === 'background')?.start ?? null,
      virtualMs: sim.time,
    };
  });
}

if (process.argv[2] === '--sustained') {
  const results = sustained();
  console.log(JSON.stringify(results, null, 2));
  if (results.some(result => result.status !== 'complete'))
    process.exitCode = 1;
} else {
  const results = [
    [0, 0],
    [5, 0],
    [5, 200],
  ].map(([priority, priorityAgingMs]) => {
    const foreground = Array.from({ length: 16 }, (_, i) => ({
      id: `fg${i}`,
      type: 'tool',
      agent: 'foreground',
      at: 15 + 10 * i,
      duration: 2,
      priority,
    }));
    const { flow, arrivals } = compileArrivals({
      flow: {
        version: 1,
        name: 'Mixed arrival burst',
        agents,
        nodes: foreground,
        policies: { toolConcurrency: 32, maxEvents: 20000, priorityAgingMs },
      },
      templates,
      sources,
    });
    const sim = new Simulator(flow).run();
    const starts = new Map(sim.spans.map(span => [span.task, span.start]));
    const queue = foreground
      .map(task => starts.get(task.id) - task.at)
      .filter(Number.isFinite)
      .sort((a, b) => a - b);
    const backgroundQueue = arrivals
      .map(job => starts.get(job.tasks[0]) - job.at)
      .filter(Number.isFinite)
      .sort((a, b) => a - b);
    return {
      priority,
      priorityAgingMs,
      status: sim.status,
      workers,
      backgroundArrivals: arrivals.length,
      verified: sim.verified.size,
      foregroundStarted: queue.length,
      foregroundP95QueueMs: queue[Math.ceil(0.95 * queue.length) - 1] ?? null,
      backgroundP95QueueMs:
        backgroundQueue[Math.ceil(0.95 * backgroundQueue.length) - 1] ?? null,
      virtualMs: sim.time,
    };
  });
  console.log(JSON.stringify(results, null, 2));
  if (
    results.some(
      run =>
        run.status !== 'complete' || run.verified !== run.backgroundArrivals
    )
  )
    process.exitCode = 1;
}
