import { validateFlow } from './schema.mjs';

/** Compose reusable local task graphs. Links connect explicit module/task endpoints.
 * Agent and evidence identifiers remain shared; only task IDs are namespaced.
 * @param {any} spec
 */
export function composeFlow(spec) {
  if (
    !Array.isArray(spec.modules) ||
    !spec.modules.length ||
    spec.modules.length > 100
  )
    throw new Error('Use 1–100 flow modules');
  const names = new Set();
  const nodes = [];
  const endpoint = point => `${point.module}__${point.task}`;
  for (const module of spec.modules) {
    if (
      typeof module.id !== 'string' ||
      !/^[a-zA-Z][a-zA-Z0-9_-]*$/.test(module.id) ||
      names.has(module.id)
    )
      throw new Error('Module IDs must be unique ASCII identifiers');
    names.add(module.id);
    if (!Array.isArray(module.nodes))
      throw new Error(`Module ${module.id} needs nodes`);
    const local = validateFlow({
      version: 1,
      name: spec.name,
      agents: spec.agents,
      policies: spec.policies,
      nodes: module.nodes,
    });
    for (const node of local.nodes)
      nodes.push({
        ...node,
        id: endpoint({ module: module.id, task: node.id }),
        after: (node.after ?? []).map(task =>
          endpoint({ module: module.id, task })
        ),
      });
  }
  const byId = new Map(nodes.map(node => [node.id, node]));
  for (const link of spec.links ?? []) {
    const from = endpoint(link.from),
      to = endpoint(link.to);
    if (!byId.has(from) || !byId.has(to))
      throw new Error(`Unknown module endpoint: ${from} → ${to}`);
    byId.get(to).after.push(from);
  }
  return validateFlow({
    version: 1,
    name: spec.name,
    description: spec.description,
    agents: spec.agents,
    policies: spec.policies,
    hooks: spec.hooks,
    nodes,
  });
}
