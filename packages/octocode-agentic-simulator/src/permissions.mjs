import { validateFlow } from './schema.mjs';
export const labelsOf = node => ({
  external: node.source === 'external',
  private: node.dataClass === 'private',
});
export function mergeLabels(blocks) {
  return {
    external: blocks.some(b => b.labels?.external),
    private: blocks.some(b => b.labels?.private),
  };
}
export function matchesHook(hook, block) {
  const labels = block.labels ?? {};
  return (
    (hook.source === 'any' ||
      (hook.source === 'external') === !!labels.external) &&
    (hook.dataClass === 'any' ||
      (hook.dataClass === 'private') === !!labels.private)
  );
}
export function permissionScenario() {
  return validateFlow({
    version: 1,
    name: 'External data boundary',
    description:
      'Fetching external data is distinct from permission to include it in a model request. Toggle external context or add a redaction hook.',
    agents: [
      { id: 'researcher', grants: ['externalRead'] },
      { id: 'reviewer', grants: ['localRead'] },
    ],
    nodes: [
      {
        id: 'fetch',
        type: 'tool',
        agent: 'researcher',
        source: 'external',
        tokens: 2500,
        evidence: ['external-claim'],
      },
      { id: 'interpret', type: 'llm', agent: 'researcher', after: ['fetch'] },
      {
        id: 'handoff',
        type: 'message',
        agent: 'researcher',
        to: 'reviewer',
        tokens: 200,
        after: ['interpret'],
      },
      {
        id: 'verify',
        type: 'verify',
        agent: 'reviewer',
        requires: ['external-claim'],
        after: ['handoff'],
      },
      { id: 'answer', type: 'llm', agent: 'reviewer', after: ['verify'] },
    ],
    policies: { toolFee: 0.001 },
  });
}

export function requiredOperations(task) {
  const operations = [];
  if (
    task.type === 'memoryWrite' ||
    task.type === 'action' ||
    (task.type === 'tool' && !task.readOnly)
  )
    operations.push('write');
  if (['memory', 'memoryRead'].includes(task.type))
    operations.push('localRead');
  if (task.type === 'tool')
    operations.push(task.source === 'external' ? 'externalRead' : 'localRead');
  if (task.operation !== 'auto') operations.push(task.operation);
  return [...new Set(operations)];
}
