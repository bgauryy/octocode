import { validateFlow, policies as defaultPolicies } from './schema.mjs';
import { Simulator } from './engine.mjs';
import { assess } from './workbench.mjs';

export const strategyNames = Object.freeze({
  single: 'Single actor',
  hub: 'Coordinator and workers',
  swarm: 'Workers with peer exchange',
  verifier: 'Workers with separate verifier',
  hierarchy: 'Coordinator, team leaders and workers',
  pipeline: 'Sequential handoff pipeline',
  pool: 'Online worker pool',
});
const names = strategyNames;
const integer = (value, name, min, max) => {
  if (!Number.isInteger(value) || value < min || value > max)
    throw new Error(`${name} must be an integer between ${min} and ${max}`);
  return value;
};
function record(value, name) {
  if (value === undefined) return {};
  if (!value || typeof value !== 'object' || Array.isArray(value))
    throw new Error(`${name} must be an object`);
  return structuredClone(value);
}

/** Build the same declared item workload under different coordination structures.
 * Extra planning and messages are explicit topology overhead, not additional evidence.
 * @param {string} strategy
 * @param {any} options
 */
export function orchestrationFlow(strategy, options = {}) {
  if (!Object.hasOwn(names, strategy))
    throw new Error(`Unknown orchestration strategy: ${strategy}`);
  const workItems = integer(options.workItems ?? 6, 'workItems', 1, 1000);
  const workers = integer(options.workers ?? 3, 'workers', 1, 1000);
  const toolTokens = integer(
    options.toolTokens ?? 2000,
    'toolTokens',
    1,
    1000000
  );
  const teamSize = integer(options.teamSize ?? 4, 'teamSize', 1, 1000);
  const batchSize = integer(
    options.batchSize ?? (strategy === 'pool' ? workItems : workers),
    'batchSize',
    1,
    1000
  );
  const assignment = options.assignment ?? 'roundRobin';
  if (!['roundRobin', 'leastLoaded'].includes(assignment))
    throw new Error('assignment must be roundRobin or leastLoaded');
  const vector = (key, fallback, max) => {
    const values = options[key] ?? Array(workItems).fill(fallback);
    if (!Array.isArray(values) || values.length !== workItems)
      throw new Error(`${key} must contain exactly workItems values`);
    return values.map(value => integer(value, key, 0, max));
  };
  const durations = vector('itemDurations', 600, 10000000);
  const failures = vector('itemFailures', 0, 10);
  const overrides = record(options.agentOverrides, 'agentOverrides');
  const workerProfile = record(options.workerProfile, 'workerProfile');
  const policies = record(options.policies, 'policies');
  const itemOutput = 250;
  const finalOutput = 500;
  const makeAgent = (id, name, worker = false) => ({
    window: 16000,
    reserve: 1000,
    grants: ['localRead'],
    ...overrides,
    ...(worker ? workerProfile : {}),
    id,
    name,
  });
  const single = strategy === 'single';
  const count = single ? 1 : Math.min(workers, workItems);
  const agents = [
    makeAgent('lead', single ? 'Single actor' : 'Coordinator', single),
  ];
  if (!single)
    for (let i = 0; i < count; i++)
      agents.push(makeAgent(`worker${i}`, `Worker ${i + 1}`, true));
  if (strategy === 'verifier')
    agents.push(makeAgent('verifier', 'Independent verifier'));
  const teamCount = strategy === 'hierarchy' ? Math.ceil(count / teamSize) : 0;
  for (let i = 0; i < teamCount; i++)
    agents.push(makeAgent(`team${i}`, `Team leader ${i + 1}`));
  const facts = Array.from(
    { length: workItems },
    (_, i) => `item-evidence-${i}`
  );
  const nodes = [];
  nodes.push({ id: 'request', type: 'user', agent: 'lead', tokens: 250 });
  const last = [];
  if (single) last.push('request');
  else {
    nodes.push({
      id: 'coordinate',
      type: 'llm',
      agent: 'lead',
      output: itemOutput,
      after: ['request'],
    });
    for (let i = 0; i < teamCount; i++) {
      nodes.push({
        id: `team-brief-${i}`,
        type: 'message',
        agent: 'lead',
        to: `team${i}`,
        tokens: 200,
        mode: 'brief',
        after: ['coordinate'],
      });
      nodes.push({
        id: `team-plan-${i}`,
        type: 'llm',
        agent: `team${i}`,
        output: itemOutput,
        after: [`team-brief-${i}`],
      });
    }
    for (let i = 0; i < count; i++) {
      const team = Math.floor(i / teamSize);
      const id = `assign-${i}`;
      nodes.push({
        id,
        type: 'message',
        agent: teamCount ? `team${team}` : 'lead',
        to: `worker${i}`,
        tokens: 200,
        mode: 'brief',
        after: [teamCount ? `team-plan-${team}` : 'coordinate'],
      });
      last.push(id);
    }
  }
  const assignments = [...last];
  const workerPool = Array.from({ length: count }, (_, i) => `worker${i}`);
  const loads = Array(count).fill(0);
  const itemEnds = [];
  /** @type {string | null} */
  let previousOwner = null;
  const workerRates = {
    ...defaultPolicies,
    ...policies,
    ...overrides.profile,
    ...workerProfile.profile,
  };
  const estimatedReasoning =
    workerProfile.reasoningTokens ?? overrides.reasoningTokens ?? 0;
  const estimatedModelMs =
    ((itemOutput + estimatedReasoning) / workerRates.outputPerSecond) * 1000 +
    workerRates.requestLatency;
  for (let i = 0; i < workItems; i++) {
    const lane =
      assignment === 'leastLoaded'
        ? loads.indexOf(Math.min(...loads))
        : i % count;
    loads[lane] += durations[i] + estimatedModelMs;
    const dependencies = strategy === 'pool' ? [...assignments] : [last[lane]];
    if (strategy === 'pipeline' && i) {
      const to = `worker${lane}`;
      if (previousOwner !== to) {
        const transfer = `stage-transfer-${i}`;
        nodes.push({
          id: transfer,
          type: 'message',
          agent: previousOwner,
          to,
          tokens: 200,
          mode: 'brief',
          after: [itemEnds[i - 1]],
        });
        dependencies.push(transfer);
      } else dependencies.push(itemEnds[i - 1]);
    }
    // A rolling dispatch window: item i cannot start before i-batchSize finishes.
    if (!single && i >= batchSize) dependencies.push(itemEnds[i - batchSize]);
    const owner = single ? 'lead' : `worker${lane}`;
    previousOwner = owner;
    const think = `item-model-${i}`,
      read = `item-read-${i}`;
    nodes.push({
      id: think,
      type: 'llm',
      agent: owner,
      ...(strategy === 'pool'
        ? { agentPool: workerPool, poolRelease: read }
        : {}),
      output: itemOutput,
      after: [...new Set(dependencies)],
    });
    nodes.push({
      id: read,
      type: 'tool',
      agent: owner,
      ...(strategy === 'pool' ? { agentFrom: think } : {}),
      tokens: toolTokens,
      evidence: [facts[i]],
      duration: durations[i],
      failures: failures[i],
      memoKey: `item-${i}`,
      after: [think],
    });
    last[lane] = read;
    itemEnds.push(read);
  }
  let joins = [...last];
  if (strategy === 'swarm' && count > 1) {
    const peers = [];
    for (let i = 0; i < count; i++) {
      const id = `peer-${i}`;
      nodes.push({
        id,
        type: 'message',
        agent: `worker${i}`,
        to: `worker${(i + 1) % count}`,
        tokens: 200,
        mode: 'brief',
        after: [...last],
      });
      peers.push(id);
    }
    const reviewed = [];
    for (let i = 0; i < count; i++) {
      const id = `peer-review-${i}`;
      nodes.push({
        id,
        type: 'llm',
        agent: `worker${i}`,
        output: itemOutput,
        after: [...peers],
      });
      reviewed.push(id);
    }
    joins = reviewed;
  }
  const checker = strategy === 'verifier' ? 'verifier' : 'lead';
  if (!single) {
    const returns = [];
    for (let i = 0; i < count; i++) {
      const id = `return-${i}`;
      nodes.push({
        id,
        type: 'message',
        agent: `worker${i}`,
        to: teamCount ? `team${Math.floor(i / teamSize)}` : checker,
        tokens: 250,
        mode: 'brief',
        after:
          strategy === 'pool'
            ? [...itemEnds]
            : strategy === 'swarm'
              ? [joins[i]]
              : [last[i]],
      });
      returns.push(id);
    }
    joins = returns;
    if (teamCount) {
      joins = [];
      for (let i = 0; i < teamCount; i++) {
        const merge = `team-merge-${i}`,
          report = `team-report-${i}`;
        nodes.push({
          id: merge,
          type: 'llm',
          agent: `team${i}`,
          output: itemOutput,
          after: returns.slice(i * teamSize, (i + 1) * teamSize),
        });
        nodes.push({
          id: report,
          type: 'message',
          agent: `team${i}`,
          to: 'lead',
          tokens: 250,
          mode: 'brief',
          after: [merge],
        });
        joins.push(report);
      }
    }
  }
  if (strategy === 'verifier') {
    nodes.push({
      id: 'verifier-review',
      type: 'llm',
      agent: checker,
      output: itemOutput,
      after: joins,
    });
    joins = ['verifier-review'];
  }
  nodes.push({
    id: 'verify',
    type: 'verify',
    agent: checker,
    requires: facts,
    after: joins,
  });
  let synthesisDependency = 'verify';
  if (strategy === 'verifier') {
    nodes.push({
      id: 'verified-return',
      type: 'message',
      agent: 'verifier',
      to: 'lead',
      tokens: 200,
      mode: 'brief',
      after: ['verify'],
    });
    synthesisDependency = 'verified-return';
  }
  nodes.push({
    id: 'synthesize',
    type: 'llm',
    agent: 'lead',
    output: finalOutput,
    after: [synthesisDependency],
  });
  return validateFlow({
    version: 1,
    name: names[strategy],
    description: `Synthetic scheduler comparison: ${workItems} identical evidence items, ${toolTokens} tool units each. Planning, assignment, peer exchange and verification handoffs are explicit topology overhead; no answer-quality benefit is assumed. ${strategy === 'pool' ? 'Workers are assigned online from currently available agents; dispatcher policy may prefer least context. No future durations inform dispatch.' : 'Assignment uses declared duration estimates (including model generation); it is static, not an online adaptive scheduler.'} The dispatch window bounds item starts; provider slots separately bound active calls.`,
    agents,
    nodes,
    policies,
  });
}

/** Compare cost/time only after matching the fixed evidence workload and completion. */
export function compareOrchestrations(options = {}) {
  const selected = options.strategies ?? Object.keys(names);
  if (
    !Array.isArray(selected) ||
    !selected.length ||
    new Set(selected).size !== selected.length
  )
    throw new Error('strategies must be a nonempty unique list');
  const rows = selected.map(strategy => {
    const flow = orchestrationFlow(strategy, options);
    const sim = new Simulator(flow).run();
    const audit = assess(sim);
    return {
      name: names[strategy],
      strategy,
      flow,
      agents: flow.agents.length,
      requests: sim.metrics.requests,
      handoffTokens: sim.metrics.handoffTokens,
      retries: sim.metrics.retries,
      compactions: sim.metrics.compactions,
      status: sim.status,
      cost: sim.metrics.cost,
      time: sim.time,
      input: sim.metrics.input,
      cached: sim.metrics.cached,
      reasoning: sim.metrics.reasoning,
      verified: [...sim.verified].sort(),
      peak: audit.peak,
      eligible: audit.eligible,
      frontier: false,
    };
  });
  return markOrchestrationFrontier(rows);
}

export function markOrchestrationFrontier(rows) {
  for (const row of rows)
    row.frontier =
      row.eligible &&
      !rows.some(
        other =>
          other.eligible &&
          JSON.stringify(other.verified) === JSON.stringify(row.verified) &&
          other.cost <= row.cost &&
          other.time <= row.time &&
          (other.cost < row.cost - 1e-12 || other.time < row.time)
      );
  return rows;
}

/** Bounded, reproducible configuration sweep; every row uses the same declared work. */
export function sweepOrchestrations({
  base = {},
  workerCounts = [1, 4, 16],
  teamSizes = [4],
  strategies = Object.keys(names),
} = {}) {
  if (
    !Array.isArray(workerCounts) ||
    !workerCounts.length ||
    !Array.isArray(teamSizes) ||
    !teamSizes.length ||
    !Array.isArray(strategies) ||
    !strategies.length
  )
    throw new Error('Sweep dimensions must be nonempty arrays');
  const cases = [];
  for (const strategy of strategies)
    for (const workers of strategy === 'single' ? [1] : workerCounts)
      for (const teamSize of strategy === 'hierarchy' ? teamSizes : [4])
        cases.push({ strategy, workers, teamSize });
  if (cases.length > 100)
    throw new Error('Sweep is limited to 100 configurations');
  return markOrchestrationFrontier(
    cases.flatMap(config =>
      compareOrchestrations({
        ...base,
        ...config,
        strategies: [config.strategy],
      }).map(row => ({ ...row, configuration: config }))
    )
  );
}
