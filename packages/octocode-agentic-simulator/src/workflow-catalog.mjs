import { validateFlow } from './schema.mjs';

const source = '../../../skills/octocode-workflows/references/';
export const workflowCatalog = [
  {
    id: 'bounded',
    name: 'Bounded execution',
    coverage: 'modeled',
    description:
      'One scoped input, domain action and explicit acceptance gate.',
    limitation:
      'The domain result is declared synthetic evidence, not an executed real-world task.',
    source: `${source}catalog.md#execution-patterns`,
  },
  {
    id: 'traversal',
    name: 'Single-actor BFS/DFS audit',
    coverage: 'partial',
    description:
      'One actor inventories declared paths, traces each and reconciles coverage.',
    limitation:
      'The frontier is declared in advance. Live discovery and proof that the real inventory is exhausted are not modeled.',
    source: `${source}single-actor-traversal.md`,
  },
  {
    id: 'runtime',
    name: 'Runtime surgery',
    coverage: 'partial',
    description:
      'Baseline observation, change/build, activation and replay under separate duties.',
    limitation:
      'Build identity, process activation and real-interface replay are symbolic. No real process or binary is inspected.',
    source: `${source}runtime-surgery.md`,
  },
  {
    id: 'evidence-lanes',
    name: 'Independent evidence lanes',
    coverage: 'modeled',
    description:
      'Separable collectors return primary locators to a coordinator that verifies the join.',
    limitation:
      'Semantic contradictions and source independence need a real evidence grader; different actors alone do not prove independence.',
    source: `${source}catalog.md#execution-patterns`,
  },
  {
    id: 'write-lanes',
    name: 'Parallel write lanes',
    coverage: 'partial',
    description:
      'Disjoint symbolic changes join at one integration and acceptance owner.',
    limitation:
      'Path ownership is declared; real leases, merge conflicts, shared build locks and merged-tree checks are not executed.',
    source: `${source}parallel-write-lanes.md`,
  },
  {
    id: 'acceptance',
    name: 'Independent acceptance',
    coverage: 'modeled',
    description:
      'A checker receives a stable contract and primary locators rather than accepting the producer conclusion.',
    limitation:
      'A separate context is modeled; true epistemic independence and executable domain assertions require external tests.',
    source: `${source}composition.md#orchestrator-and-actor-contract`,
  },
  {
    id: 'hypothesis',
    name: 'Hypothesis checking',
    coverage: 'partial',
    description:
      'Record rival explanations, gather a distinguishing observation and verify its primary source.',
    limitation:
      'Observations are declared. The simulator cannot decide whether a real observation causally distinguishes the rivals.',
    source: `${source}mental-models.md#issue-hunting-loop`,
  },
  {
    id: 'stateful',
    name: 'Stateful procedure',
    coverage: 'modeled',
    description:
      'Inspect prerequisites, checkpoint, record an action, acknowledge it and verify a durable-effect observation.',
    limitation:
      'The action journal models known effects. Real durable-state reconciliation and unknown remote effects remain external.',
    source: `${source}verification.md#diagnose-and-replan-from-evidence`,
  },
  {
    id: 'release',
    name: 'Release',
    coverage: 'partial',
    description:
      'Pin a declared identity, publish dependencies first, publish the target and inspect the consumer result.',
    limitation:
      'No registry, deployment, version immutability or rollback/roll-forward operation is executed or certified.',
    source: `${source}catalog.md#execution-patterns`,
  },
  {
    id: 'resource',
    name: 'Resource-flow audit',
    coverage: 'modeled',
    description:
      'Observe repeated work, preserve acceptance and compare policies on the same declared workload.',
    limitation:
      'Virtual time and configured token/service prices are modeled; heap, CPU and production performance need measured traces.',
    source: `${source}resource-flow.md`,
  },
];

const agent = (id, name) => ({
  id,
  name,
  window: 16000,
  reserve: 1000,
  grants: ['localRead', 'write', 'egress'],
});
const read = (id, who, evidence, after = [], tokens = 1200) => ({
  id,
  type: 'tool',
  agent: who,
  tokens,
  evidence,
  after,
  duration: 200,
});
const check = (id, who, requires, after) => ({
  id,
  type: 'verify',
  agent: who,
  requires,
  after,
});
const think = (id, who, after = []) => ({
  id,
  type: 'llm',
  agent: who,
  after,
  output: 250,
});
const message = (id, from, to, after) => ({
  id,
  type: 'message',
  agent: from,
  to,
  after,
  tokens: 200,
  mode: 'brief',
});
const action = (id, who, after) => ({
  id,
  type: 'action',
  agent: who,
  after,
  duration: 150,
});

/** Finite illustrative graph for each execution-pattern row; never a live workflow executor. */
export function workflow(id) {
  const item = workflowCatalog.find(entry => entry.id === id);
  if (!item) throw new Error(`Unknown workflow: ${id}`);
  let agents = [agent('lead', 'Coordinator')];
  let nodes = [];
  switch (id) {
    case 'bounded':
      nodes = [
        { id: 'request', type: 'user', agent: 'lead', tokens: 200 },
        think('plan', 'lead', ['request']),
        read('result', 'lead', ['domain-contract'], ['plan']),
        check('accept', 'lead', ['domain-contract'], ['result']),
      ];
      break;
    case 'traversal':
      agents = [agent('auditor', 'Single traversal actor')];
      nodes = [
        read('inventory', 'auditor', ['declared-inventory']),
        think('choose-paths', 'auditor', ['inventory']),
        read('path-a', 'auditor', ['path-a-consumer'], ['choose-paths']),
        read('path-b', 'auditor', ['path-b-consumer'], ['path-a']),
        check(
          'reconcile',
          'auditor',
          ['declared-inventory', 'path-a-consumer', 'path-b-consumer'],
          ['path-b']
        ),
      ];
      break;
    case 'runtime':
      agents = [
        agent('builder', 'Source/build owner'),
        agent('runtime', 'Runtime observer'),
      ];
      nodes = [
        read('baseline', 'runtime', ['baseline-observation']),
        message('repro', 'runtime', 'builder', ['baseline']),
        think('diagnose', 'builder', ['repro']),
        action('change-build', 'builder', ['diagnose']),
        message('activation-brief', 'builder', 'runtime', ['change-build']),
        action('activate', 'runtime', ['activation-brief']),
        read(
          'loaded-identity',
          'runtime',
          ['declared-loaded-identity'],
          ['activate']
        ),
        read(
          'replay',
          'runtime',
          ['declared-replay-acceptance'],
          ['loaded-identity']
        ),
        check(
          'accept',
          'runtime',
          ['declared-loaded-identity', 'declared-replay-acceptance'],
          ['replay']
        ),
      ];
      break;
    case 'evidence-lanes':
      agents.push(
        agent('code', 'Code evidence lane'),
        agent('history', 'History evidence lane')
      );
      nodes = [
        think('frame', 'lead'),
        message('code-brief', 'lead', 'code', ['frame']),
        message('history-brief', 'lead', 'history', ['frame']),
        read('code-source', 'code', ['code-fact'], ['code-brief']),
        read('history-source', 'history', ['history-fact'], ['history-brief']),
        message('code-return', 'code', 'lead', ['code-source']),
        message('history-return', 'history', 'lead', ['history-source']),
        check(
          'join-evidence',
          'lead',
          ['code-fact', 'history-fact'],
          ['code-return', 'history-return']
        ),
        think('synthesize', 'lead', ['join-evidence']),
      ];
      break;
    case 'write-lanes':
      agents.push(
        agent('laneA', 'Declared path owner A'),
        agent('laneB', 'Declared path owner B')
      );
      nodes = [
        think('partition-paths', 'lead'),
        message('assign-a', 'lead', 'laneA', ['partition-paths']),
        message('assign-b', 'lead', 'laneB', ['partition-paths']),
        action('edit-a', 'laneA', ['assign-a']),
        action('edit-b', 'laneB', ['assign-b']),
        message('return-a', 'laneA', 'lead', ['edit-a']),
        message('return-b', 'laneB', 'lead', ['edit-b']),
        action('integrate', 'lead', ['return-a', 'return-b']),
        read(
          'merged-checks',
          'lead',
          ['merged-consumer-contract'],
          ['integrate']
        ),
        check(
          'accept',
          'lead',
          ['merged-consumer-contract'],
          ['merged-checks']
        ),
      ];
      break;
    case 'acceptance':
      agents = [
        agent('builder', 'Producer'),
        agent('checker', 'Independent checker'),
      ];
      nodes = [
        { id: 'contract', type: 'user', agent: 'checker', tokens: 250 },
        read('produce', 'builder', ['consumer-receipt', 'edge-receipt']),
        message('primary-inputs', 'builder', 'checker', ['produce']),
        check(
          'derive-and-check',
          'checker',
          ['consumer-receipt', 'edge-receipt'],
          ['contract', 'primary-inputs']
        ),
      ];
      break;
    case 'hypothesis':
      agents = [
        agent('investigator', 'Investigator'),
        agent('observer', 'Distinguishing-check actor'),
      ];
      nodes = [
        { id: 'rivals', type: 'user', agent: 'investigator', tokens: 300 },
        think('distinguishing-check', 'investigator', ['rivals']),
        message('test-contract', 'investigator', 'observer', [
          'distinguishing-check',
        ]),
        read(
          'observation',
          'observer',
          ['distinguishing-observation'],
          ['test-contract']
        ),
        message('raw-observation', 'observer', 'investigator', ['observation']),
        check(
          'source-check',
          'investigator',
          ['distinguishing-observation'],
          ['raw-observation']
        ),
        think('state-conclusion-or-gap', 'investigator', ['source-check']),
      ];
      break;
    case 'stateful':
      nodes = [
        read('prerequisites', 'lead', ['preconditions']),
        {
          id: 'checkpoint',
          type: 'checkpoint',
          agent: 'lead',
          after: ['prerequisites'],
        },
        action('transition', 'lead', ['checkpoint']),
        {
          id: 'acknowledge',
          type: 'ack',
          agent: 'lead',
          after: ['transition'],
        },
        read(
          'durable-observation',
          'lead',
          ['declared-durable-effect'],
          ['acknowledge']
        ),
        check(
          'accept',
          'lead',
          ['declared-durable-effect'],
          ['durable-observation']
        ),
      ];
      break;
    case 'release':
      nodes = [
        read('pin-identity', 'lead', ['declared-frozen-identity']),
        action('publish-dependency', 'lead', ['pin-identity']),
        action('publish-target', 'lead', ['publish-dependency']),
        read(
          'consumer-observation',
          'lead',
          ['declared-consumer-identity'],
          ['publish-target']
        ),
        check(
          'accept',
          'lead',
          ['declared-frozen-identity', 'declared-consumer-identity'],
          ['consumer-observation']
        ),
      ];
      break;
    case 'resource':
      nodes = [
        { id: 'fixed-workload', type: 'user', agent: 'lead', tokens: 200 },
        think('cold-request', 'lead', ['fixed-workload']),
        read(
          'primary-payload',
          'lead',
          ['required-evidence'],
          ['cold-request'],
          6000
        ),
        think('repeat-request', 'lead', ['primary-payload']),
        check(
          'same-acceptance',
          'lead',
          ['required-evidence'],
          ['repeat-request']
        ),
      ];
      break;
  }
  return validateFlow({
    version: 1,
    name: item.name,
    description: `${item.description} Coverage: ${item.coverage}. ${item.limitation}`,
    agents,
    nodes,
  });
}
