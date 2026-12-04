import { policies, validateFlow } from './schema.mjs';
export const scenarios = [
  [
    'review',
    'Independent verifier',
    'Workers deliver primary locators to a separate verifier; synthesis follows the verification gate.',
  ],
  [
    'memory',
    'Memory lifecycle',
    'Paid writes and reads, cross-agent recall, a stale miss, and fresh primary verification.',
  ],
  [
    'events',
    'User & system events',
    'Timed user steering, lazy loading, recalled memory, cold/warm requests, cache expiry and source drift.',
  ],
  [
    'research',
    'Research team',
    'A coordinator delegates evidence collection and independently verifies the results.',
  ],
  [
    'swarm',
    'Peer swarm',
    'Workers exchange findings with peers before synthesis; messages consume recipient context.',
  ],
  [
    'pipeline',
    'Sequential handoffs',
    'Full-history handoffs amplify context along a pipeline.',
  ],
  [
    'stampede',
    'Cold cache stampede',
    'Parallel identical prefixes race before the first response warms the shared cache.',
  ],
  [
    'loss',
    'Missing primary evidence',
    'Truncated artifacts cannot support verified completion.',
  ],
  [
    'overflow',
    'Context overflow',
    'Raw tool results exceed small worker windows.',
  ],
  [
    'retry',
    'Retry & memoization',
    'Transient tool failures retry; repeated read-only calls can reuse results.',
  ],
  [
    'budget',
    'Concurrent budget overshoot',
    'Postpaid admission permits outstanding requests beyond the nominal cap.',
  ],
  [
    'recovery',
    'Checkpoint & action',
    'Crash between commit and acknowledgement, then resume without duplicating the action.',
  ],
];
/** Construct bounded loops as explicit dependencies, so every run has a finite inspectable plan. */
export function scenario(kind = 'research', options = {}) {
  if (kind === 'memory')
    return validateFlow({
      version: 1,
      name: 'Memory lifecycle',
      description: scenarios.find(s => s[0] === 'memory')?.[2],
      agents: [
        { id: 'lead', name: 'Researcher', grants: ['localRead', 'write'] },
        { id: 'worker', name: 'Follow-up worker', grants: ['localRead'] },
      ],
      nodes: [
        { id: 'ask', type: 'user', agent: 'lead', tokens: 200 },
        {
          id: 'read',
          type: 'tool',
          agent: 'lead',
          tokens: 3000,
          evidence: ['claim'],
          after: ['ask'],
        },
        {
          id: 'check',
          type: 'verify',
          agent: 'lead',
          requires: ['claim'],
          after: ['read'],
        },
        {
          id: 'formMemory',
          type: 'llm',
          agent: 'lead',
          output: 300,
          after: ['check'],
        },
        {
          id: 'store',
          type: 'memoryWrite',
          agent: 'lead',
          memoryKey: 'finding',
          tokens: 300,
          after: ['formMemory'],
        },
        {
          id: 'recall',
          type: 'memoryRead',
          agent: 'worker',
          memoryKey: 'finding',
          tokens: 300,
          after: ['store'],
        },
        { id: 'followUp', type: 'llm', agent: 'worker', after: ['recall'] },
        { id: 'drift', type: 'world', agent: 'worker', after: ['followUp'] },
        {
          id: 'staleRead',
          type: 'memoryRead',
          agent: 'worker',
          memoryKey: 'finding',
          after: ['drift'],
        },
        {
          id: 'freshRead',
          type: 'tool',
          agent: 'worker',
          tokens: 1000,
          evidence: ['claim'],
          after: ['staleRead'],
        },
        {
          id: 'verify',
          type: 'verify',
          agent: 'worker',
          requires: ['claim'],
          after: ['freshRead'],
        },
        { id: 'answer', type: 'llm', agent: 'worker', after: ['verify'] },
      ],
    });
  if (kind === 'events')
    return validateFlow({
      version: 1,
      name: 'User & system events',
      description: scenarios.find(s => s[0] === 'events')?.[2],
      agents: [
        { id: 'lead', grants: ['localRead'] },
        { id: 'worker', grants: ['localRead'] },
      ],
      nodes: [
        { id: 'ask', type: 'user', agent: 'lead', tokens: 300 },
        { id: 'plan', type: 'llm', agent: 'lead', after: ['ask'] },
        { id: 'steering', type: 'user', agent: 'lead', at: 500, tokens: 120 },
        { id: 'skills', type: 'load', agent: 'worker', tokens: 600 },
        {
          id: 'recall',
          type: 'memory',
          agent: 'worker',
          tokens: 200,
          after: ['skills'],
        },
        {
          id: 'delegate',
          type: 'message',
          agent: 'lead',
          to: 'worker',
          tokens: 200,
          after: ['plan', 'steering', 'recall'],
        },
        { id: 'cold', type: 'llm', agent: 'worker', after: ['delegate'] },
        {
          id: 'read',
          type: 'tool',
          agent: 'worker',
          tokens: 4000,
          evidence: ['fact'],
          after: ['cold'],
        },
        { id: 'warm', type: 'llm', agent: 'worker', after: ['read'] },
        {
          id: 'evict',
          type: 'cache',
          operation: 'evict',
          agent: 'worker',
          after: ['warm'],
        },
        { id: 'coldAgain', type: 'llm', agent: 'worker', after: ['evict'] },
        { id: 'drift', type: 'world', agent: 'worker', after: ['coldAgain'] },
        {
          id: 'refresh',
          type: 'tool',
          agent: 'worker',
          tokens: 1000,
          evidence: ['fact'],
          after: ['drift'],
        },
        {
          id: 'return',
          type: 'message',
          agent: 'worker',
          to: 'lead',
          tokens: 250,
          after: ['refresh'],
        },
        {
          id: 'check',
          type: 'verify',
          agent: 'lead',
          requires: ['fact'],
          after: ['return'],
        },
        { id: 'answer', type: 'llm', agent: 'lead', after: ['check'] },
      ],
    });
  const o = {
    workers: 3,
    rounds: 2,
    window: 12000,
    toolTokens: 3000,
    ...options,
  };
  const agents = [
    {
      id: 'lead',
      name: 'Coordinator',
      window: o.window * 2,
      reserve: 1000,
      prefix: 1200,
      tools: 500,
      grants: ['localRead'],
    },
  ];
  for (let i = 0; i < o.workers; i++)
    agents.push({
      id: `worker${i + 1}`,
      name: `Worker ${i + 1}`,
      window: o.window,
      reserve: 1000,
      prefix: 1200,
      tools: 500,
      grants: ['localRead'],
    });
  if (kind === 'review')
    agents.push({
      id: 'reviewer',
      name: 'Independent verifier',
      window: o.window * 2,
      reserve: 1000,
      prefix: 1200,
      tools: 500,
      grants: ['localRead'],
    });
  const nodes = [];
  const p = { ...policies };
  const add = n => {
    nodes.push(n);
    return n.id;
  };
  add({ id: 'plan', type: 'llm', agent: 'lead', output: 400 });
  const reports = [],
    facts = [];
  for (let i = 0; i < o.workers; i++) {
    const a = `worker${i + 1}`;
    let last = add({
      id: `brief${i}`,
      type: 'message',
      agent: 'lead',
      to: a,
      tokens: 250,
      after: ['plan'],
    });
    if (kind === 'pipeline' && i > 0)
      last = add({
        id: `handoff${i}`,
        type: 'message',
        agent: `worker${i}`,
        to: a,
        mode: 'full',
        after: [reports[i - 1], last],
      });
    for (let r = 0; r < o.rounds; r++) {
      const fact =
        kind === 'retry' ? `shared-evidence-${r}` : `evidence-${i}-${r}`;
      facts.push(fact);
      last = add({
        id: `think${i}-${r}`,
        type: 'llm',
        agent: a,
        output: 250,
        after: [last],
      });
      last = add({
        id: `read${i}-${r}`,
        type: 'tool',
        agent: a,
        tokens: o.toolTokens,
        duration: 600,
        evidence: [fact],
        memoKey: kind === 'retry' ? `shared-${r}` : fact,
        failures: kind === 'retry' && r === 0 ? 1 : 0,
        after: [last],
      });
      if (kind === 'retry')
        last = add({
          id: `readAgain${i}-${r}`,
          type: 'tool',
          agent: a,
          tokens: o.toolTokens,
          duration: 600,
          evidence: [fact],
          memoKey: `shared-${r}`,
          after: [last],
        });
    }
    last = add({
      id: `report${i}`,
      type: 'llm',
      agent: a,
      output: 450,
      after: [last],
    });
    reports.push(last);
  }
  const deliveries = [];
  for (let i = 0; i < o.workers; i++) {
    let after = [reports[i]];
    if (kind === 'swarm') {
      const peer = `worker${((i + 1) % o.workers) + 1}`;
      const exchange = add({
        id: `peer${i}`,
        type: 'message',
        agent: `worker${i + 1}`,
        to: peer,
        tokens: 200,
        mode: 'summary',
        after: [...reports],
      });
      after = [exchange];
    }
    deliveries.push(
      add({
        id: `deliver${i}`,
        type: 'message',
        agent: `worker${i + 1}`,
        to: kind === 'review' ? 'reviewer' : 'lead',
        tokens: 450,
        mode: 'summary',
        after,
      })
    );
  }
  add({
    id: 'verify',
    type: 'verify',
    agent: kind === 'review' ? 'reviewer' : 'lead',
    requires: facts,
    after: deliveries,
  });
  if (kind === 'review')
    add({
      id: 'verifiedBrief',
      type: 'message',
      agent: 'reviewer',
      to: 'lead',
      tokens: 300,
      after: ['verify'],
    });
  add({
    id: 'synthesize',
    type: 'llm',
    agent: 'lead',
    output: 700,
    after: [kind === 'review' ? 'verifiedBrief' : 'verify'],
  });
  if (kind === 'recovery') {
    agents[0].grants = ['localRead', 'write'];
    add({
      id: 'checkpoint',
      type: 'checkpoint',
      agent: 'lead',
      after: ['synthesize'],
    });
    add({
      id: 'publish',
      type: 'action',
      agent: 'lead',
      duration: 100,
      after: ['checkpoint'],
    });
    add({ id: 'ack', type: 'ack', agent: 'lead', after: ['publish'] });
  }
  if (kind === 'stampede') {
    p.cache = 'shared';
    p.concurrency = 8;
    agents[0].prefixKey = 'coordinator-only';
  }
  if (kind === 'loss') p.artifactCap = 500;
  if (kind === 'overflow') {
    p.offload = false;
    p.compact = 'off';
    for (const a of agents) a.window = 4000;
  }
  if (kind === 'pipeline') {
    p.offload = false;
    p.compact = 'summary';
  }
  if (kind === 'budget') {
    p.budget = 0.015;
    p.budgetMode = 'postpaid';
    p.concurrency = 8;
  }
  const meta = scenarios.find(s => s[0] === kind);
  return validateFlow({
    version: 1,
    name: meta?.[1] ?? kind,
    description: meta?.[2] ?? '',
    agents,
    nodes,
    policies: p,
  });
}
