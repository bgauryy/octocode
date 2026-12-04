import { Simulator } from './engine.mjs';

export function assess(sim) {
  const required = [...new Set(sim.flow.nodes.flatMap(n => n.requires))];
  const acceptanceDeclared = required.length > 0;
  const missing = required.filter(f => !sim.verified.has(f));
  const failedReplies = [...sim.deliveries.values()].filter(
    delivery => delivery.replyRequired && delivery.replyOutcome !== 'completed'
  );
  const pending = [...sim.tasks.values()].filter(t => t.status !== 'done');
  let peak = 0;
  for (const sample of sim.contextSamples)
    for (const a of sample.values)
      peak = Math.max(peak, (a.tokens + a.reserve) / a.window);
  const checks = [
    {
      name: 'Work completion',
      status:
        sim.status === 'complete'
          ? 'pass'
          : sim.status === 'ready'
            ? 'pending'
            : 'fail',
      detail: `${pending.length} unfinished tasks`,
      next: 'Inspect the first blocked task and its dependencies.',
    },
    {
      name: 'Primary evidence',
      status: !required.length
        ? 'unknown'
        : missing.length
          ? ['ready', 'approval'].includes(sim.status)
            ? 'pending'
            : 'fail'
          : 'pass',
      detail: required.length
        ? `${required.length - missing.length}/${required.length} required facts recoverable`
        : 'No evidence obligations declared',
      next: 'Add a verify node with independently checkable required facts.',
    },
    {
      name: 'Required reply outcomes',
      status: failedReplies.length ? 'fail' : 'pass',
      detail: failedReplies.length
        ? `${failedReplies.length} required reply outcome(s) did not complete`
        : 'All required replies completed',
      next: 'Resolve blocked, declined, or cancelled work before accepting the run.',
    },
    {
      name: 'Cost ceiling',
      status: sim.metrics.cost > sim.p.budget + 1e-12 ? 'fail' : 'pass',
      detail: `$${sim.metrics.cost.toFixed(6)} spent / $${sim.p.budget.toFixed(6)} limit`,
      next: 'Compare reserved admission with postpaid admission under fan-out.',
    },
    {
      name: 'Context pressure',
      status: peak > 1 ? 'fail' : peak > sim.p.threshold ? 'review' : 'pass',
      detail: `${(peak * 100).toFixed(1)}% peak including output reserve`,
      next: 'Inspect the peak, then test offload or earlier compaction without losing locators.',
    },
    {
      name: 'Drain state',
      status: sim.active.length ? 'pending' : 'pass',
      detail: `${sim.active.length} active operations / $${sim.reserved.toFixed(6)} reserved`,
      next: 'Completion must wait for outstanding work; cancellation needs a real-runtime drain test.',
    },
  ];
  const advice = [];
  if (sim.metrics.memoryReads)
    advice.push(
      `${sim.metrics.memoryHits}/${sim.metrics.memoryReads} stored-memory hits. Misses still pay lookup fees; recalled tokens also enter future model requests.`
    );
  if (sim.metrics.handoffTokens)
    advice.push(
      `${sim.metrics.handoffTokens.toLocaleString()} tokens copied between agents. Compare provider concurrency on this fixed graph before adding workers.`
    );
  if (sim.metrics.cacheWriteCost)
    advice.push(
      `$${sim.metrics.cacheWriteCost.toFixed(6)} of model cost is cache-write premium. Compare with cache disabled; hit rate alone does not establish savings.`
    );
  if (sim.findings.length)
    advice.push(
      'Detected findings are model violations. Reproduce them in the target runtime before calling them production bugs.'
    );
  if (!advice.length)
    advice.push(
      'Run a baseline, change one policy, then check equal completion and evidence before comparing cost.'
    );
  const accepted =
    sim.status === 'complete' &&
    missing.length === 0 &&
    failedReplies.length === 0 &&
    sim.metrics.cost <= sim.p.budget + 1e-12;
  return {
    accepted,
    checks,
    advice,
    peak,
    required,
    missing,
    deliveries: [...sim.deliveries.values()],
    pending: pending.length,
    eligible: accepted && acceptanceDeclared,
    acceptanceDeclared,
  };
}
/** @type {Array<[string, Record<string, any>]>} */
const variants = [
  ['Baseline', {}],
  ['Cache off', { cache: 'off' }],
  ['Shared cache', { cache: 'shared' }],
  ['Shared + warm barrier', { cache: 'shared', warmBarrier: true }],
  ['One provider slot', { concurrency: 1 }],
  ['Eight provider slots', { concurrency: 8 }],
  ['One tool slot', { toolConcurrency: 1 }],
  ['Mask tool bodies', { compact: 'mask', offload: true }],
  ['Paid summaries', { compact: 'summary' }],
  ['No tool memo', { memoize: false }],
  ['Reserve budget', { budgetMode: 'reserve' }],
];
export function sweep(flow) {
  const runs = variants.map(([name, patch]) => {
    const sim = new Simulator({
      ...flow,
      policies: { ...flow.policies, ...patch },
    }).run();
    const audit = assess(sim);
    return {
      name,
      patch,
      status: sim.status,
      cost: sim.metrics.cost,
      time: sim.time,
      input: sim.metrics.input,
      cached: sim.metrics.cached,
      peak: audit.peak,
      verified: [...sim.verified].sort(),
      eligible: audit.eligible,
      frontier: false,
    };
  });
  for (const run of runs)
    run.frontier =
      run.eligible &&
      !runs.some(
        other =>
          other.eligible &&
          JSON.stringify(other.verified) === JSON.stringify(run.verified) &&
          other.cost <= run.cost &&
          other.time <= run.time &&
          (other.cost < run.cost - 1e-12 || other.time < run.time)
      );
  return runs;
}
export function runChecks(flow) {
  const hasTool = flow.nodes.some(n => n.type === 'tool' && n.evidence.length);
  const obligations = flow.nodes.some(
    n => n.type === 'verify' && n.requires.length
  );
  const baseline = new Simulator(flow).run();
  const cases = [
    {
      name: 'Baseline',
      expected: 'complete declared work',
      flow,
      accept: (_, audit) => audit.accepted,
    },
    {
      name: 'Cold cache',
      expected: 'same completion without cache',
      flow: { ...flow, policies: { ...flow.policies, cache: 'off' } },
      accept: (_, audit) => audit.accepted,
    },
    {
      name: 'Lost artifacts',
      expected: 'block missing primary evidence',
      skip: !(hasTool && obligations),
      flow: { ...flow, policies: { ...flow.policies, captureFailure: true } },
      accept: s => s.findings.some(f => f.code === 'unverified-evidence'),
    },
    {
      name: 'Budget exhaustion',
      expected: 'refuse paid work with no spend',
      skip: baseline.metrics.cost === 0,
      flow: {
        ...flow,
        policies: { ...flow.policies, budget: 0, budgetMode: 'reserve' },
      },
      accept: s =>
        s.metrics.cost === 0 && s.findings.some(f => f.code === 'budget'),
    },
    {
      name: 'Tool failure',
      expected: 'bounded retries; no false completion',
      skip: !flow.nodes.some(n => n.type === 'tool'),
      flow: {
        ...flow,
        policies: { ...flow.policies, retries: 2 },
        nodes: flow.nodes.map(n =>
          n.type === 'tool' ? { ...n, failures: 3 } : n
        ),
      },
      accept: s =>
        s.status === 'blocked' &&
        s.findings.some(f => f.code === 'retry-exhausted'),
    },
  ];
  return cases.map(c => {
    if (c.skip)
      return {
        name: c.name,
        expected: c.expected,
        status: 'not applicable',
        actual:
          c.name === 'Budget exhaustion' && baseline.metrics.cost === 0
            ? 'No charged baseline work; a zero budget is not a failure case.'
            : 'Add tool evidence and verification to exercise this boundary.',
      };
    const s = new Simulator(c.flow).run();
    const audit = assess(s);
    const failures = audit.checks
      .filter(check => check.status === 'fail')
      .map(check => `${check.name}: ${check.detail}`);
    return {
      name: c.name,
      expected: c.expected,
      status: c.accept(s, audit) ? 'pass' : 'review',
      actual: [
        s.status,
        `$${s.metrics.cost.toFixed(6)}`,
        ...s.findings.map(f => f.code),
        ...failures,
      ].join('; '),
    };
  });
}
