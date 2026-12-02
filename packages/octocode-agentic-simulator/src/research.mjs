import { orchestrationFlow } from './orchestration.mjs';
import { Simulator } from './engine.mjs';
import { assess } from './workbench.mjs';

export const researchWorkloads = [
  { id: 'uniform', options: { workItems: 6, toolTokens: 2000 } },
  {
    id: 'uneven',
    options: {
      workItems: 6,
      toolTokens: 2000,
      itemDurations: [6000, 100, 100, 6000, 100, 100],
    },
  },
  {
    id: 'retries',
    options: { workItems: 6, itemFailures: [2, 0, 1, 0, 2, 0] },
  },
  {
    id: 'rate-constrained',
    options: { workItems: 6, policies: { rpm: 6, concurrency: 2 } },
  },
  {
    id: 'deadline',
    options: { workItems: 6, policies: { maxTime: 20000 } },
  },
  {
    id: 'context-pressure',
    options: {
      workItems: 12,
      toolTokens: 4000,
      agentOverrides: { window: 6000 },
    },
  },
];
export const researchCandidates = [
  'single',
  'hub',
  'hierarchy',
  'swarm',
  'verifier',
  'pipeline',
  'pool',
].map(strategy => ({
  id: strategy,
  strategy,
  options: { workers: 3, teamSize: 2 },
}));
const workloadFields = [
  'workItems',
  'toolTokens',
  'itemDurations',
  'itemFailures',
];
function entries(value, name) {
  if (!Array.isArray(value) || !value.length || value.length > 32)
    throw new Error(`${name} needs 1–32 entries`);
  const ids = new Set();
  for (const entry of value) {
    if (
      !entry ||
      typeof entry.id !== 'string' ||
      !/^[a-zA-Z][\w-]{0,63}$/.test(entry.id) ||
      ids.has(entry.id)
    )
      throw new Error(`${name} needs unique ASCII identifiers`);
    ids.add(entry.id);
    if (
      entry.options !== undefined &&
      (!entry.options ||
        typeof entry.options !== 'object' ||
        Array.isArray(entry.options))
    )
      throw new Error(`${name} options must be objects`);
  }
  return structuredClone(value);
}
function mergeOptions(workload, candidate) {
  for (const field of workloadFields)
    if (Object.hasOwn(candidate, field))
      throw new Error(`Candidate cannot change workload field: ${field}`);
  return {
    ...workload,
    ...candidate,
    policies: { ...workload.policies, ...candidate.policies },
    agentOverrides: { ...workload.agentOverrides, ...candidate.agentOverrides },
    workerProfile: { ...workload.workerProfile, ...candidate.workerProfile },
  };
}
function obligation(flow) {
  return JSON.stringify({
    items: flow.nodes
      .filter(n => /^item-(model|read)-/.test(n.id))
      .map(n => ({
        id: n.id,
        tokens: n.tokens,
        output: n.output,
        evidence: n.evidence,
        duration: n.duration,
        failures: n.failures,
      }))
      .sort((a, b) => a.id.localeCompare(b.id)),
    facts: [...new Set(flow.nodes.flatMap(n => n.requires))].sort(),
    output: flow.nodes.find(n => n.id === 'synthesize')?.output,
  });
}

/** Compare declared workloads without averaging away failures or changing required work.
 * No live model score, statistical confidence or quality improvement is inferred.
 * @param {any} specification
 */
export function runCampaign(specification = {}) {
  const workloads = entries(
    specification.workloads ?? researchWorkloads,
    'Workloads'
  );
  const candidates = entries(
    specification.candidates ?? researchCandidates,
    'Candidates'
  );
  if (workloads.length * candidates.length > 128)
    throw new Error('Campaign limit: 128 runs');
  const runs = [];
  for (const workload of workloads) {
    let expected;
    for (const candidate of candidates) {
      const options = mergeOptions(
        workload.options ?? {},
        candidate.options ?? {}
      );
      const flow = orchestrationFlow(candidate.strategy, options);
      const signature = obligation(flow);
      if (expected !== undefined && expected !== signature)
        throw new Error(`Unequal work in ${workload.id}: ${candidate.id}`);
      expected = signature;
      const sim = new Simulator(flow).run();
      const audit = assess(sim);
      const leadBusy = sim.spans
        .filter(s => s.agent === 'lead')
        .reduce((sum, s) => sum + s.end - s.start, 0);
      runs.push({
        workload: workload.id,
        candidate: candidate.id,
        status: sim.status,
        eligible: audit.eligible,
        cost: sim.metrics.cost,
        time: sim.time,
        input: sim.metrics.input,
        cached: sim.metrics.cached,
        reasoning: sim.metrics.reasoning,
        verifiedCount: sim.verified.size,
        requiredCount: audit.required.length,
        peak: audit.peak,
        frontier: false,
        requests: sim.metrics.requests,
        handoffTokens: sim.metrics.handoffTokens,
        leadBusy,
        agents: flow.agents.length,
        tasks: flow.nodes.length,
        findings: sim.findings.map(f => ({ code: f.code, task: f.task })),
      });
    }
  }
  for (const row of runs)
    row.frontier =
      row.eligible &&
      !runs.some(
        other =>
          other.workload === row.workload &&
          other.eligible &&
          other.cost <= row.cost &&
          other.time <= row.time &&
          (other.cost < row.cost - 1e-12 || other.time < row.time)
      );
  const summary = candidates.map(candidate => {
    const rows = runs.filter(row => row.candidate === candidate.id);
    return {
      candidate: candidate.id,
      completed: rows.filter(r => r.eligible).length,
      total: rows.length,
      frontierCases: rows.filter(r => r.frontier).length,
      totalCost: rows.reduce((sum, r) => sum + r.cost, 0),
      worstTime: Math.max(...rows.map(r => r.time)),
      robust: rows.every(r => r.eligible),
    };
  });
  return {
    specification: { workloads, candidates },
    runs,
    summary,
    assumptions: [
      'Deterministic declared workloads; repeated identical runs are not independent samples.',
      'Frontiers compare equal work within each workload, never across different workloads.',
      'Total cost includes failed runs; robustness requires every workload to complete.',
      'Evidence availability is not an answer-quality score; validate strategies against real harness outcomes.',
      'Static least-loaded assignment uses declared costs; the online pool uses current availability/context, not future durations.',
    ],
  };
}
