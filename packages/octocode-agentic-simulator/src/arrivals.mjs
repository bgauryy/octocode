import { namespaceNode } from './flows.mjs';
import { validateFlow } from './schema.mjs';

const maxTasks = 20000;
const validTime = value => Number.isSafeInteger(value) && value >= 0;
const validId = value =>
  typeof value === 'string' && /^[a-zA-Z][a-zA-Z0-9_-]{0,63}$/.test(value);

/**
 * Build a finite workload from external arrivals. Each occurrence has its own
 * task graph, with release times and dependencies relative to its own arrival.
 * @param {any} spec
 */
export function compileArrivals(spec) {
  const { flow, templates, sources } = spec;
  if (
    !Array.isArray(flow?.nodes) ||
    !templates ||
    typeof templates !== 'object' ||
    Array.isArray(templates) ||
    !Array.isArray(sources) ||
    !sources.length
  )
    throw new Error(
      'Arrival workload needs a base flow, templates, and sources'
    );
  const nodes = [...flow.nodes];
  const arrivals = [];
  const observed = new Map();
  const sourceIds = new Set();
  const checkedTemplates = new Map();
  for (const node of nodes)
    if (
      [node.id, ...(node.evidence ?? []), ...(node.requires ?? [])].some(id =>
        /^arrival[0-9]+__/.test(id)
      )
    )
      throw new Error(
        'Base flow identifiers must not use the arrival namespace'
      );

  const add = (source, id, at, template) => {
    if (!validId(id) || !validTime(at))
      throw new Error('Arrival needs a valid ID and time');
    const identity = JSON.stringify([source, id]);
    const prior = observed.get(identity);
    if (prior) {
      if (prior.template !== template || at < prior.at)
        throw new Error('Conflicting or out-of-order arrival retry');
      prior.duplicates.push(at);
      return;
    }
    if (
      !Object.hasOwn(templates, template) ||
      !Array.isArray(templates[template]) ||
      !templates[template].length
    )
      throw new Error(`Unknown or empty arrival template: ${template}`);
    const prefix = `arrival${arrivals.length}`;
    /** @type {{source: string, id: string, at: number, template: string, duplicates: number[], tasks: string[]}} */
    const occurrence = { source, id, at, template, duplicates: [], tasks: [] };
    if (!checkedTemplates.has(template))
      checkedTemplates.set(
        template,
        validateFlow({ ...flow, nodes: templates[template] }).nodes
      );
    const facts = new Map();
    const factId = fact => {
      if (!facts.has(fact)) facts.set(fact, `${prefix}__fact${facts.size}`);
      return facts.get(fact);
    };
    for (const task of checkedTemplates.get(template)) {
      if (nodes.length >= maxTasks)
        throw new Error('Arrival workload exceeds 20000 tasks');
      if (!validTime(task.at ?? 0))
        throw new Error('Invalid relative task time');
      const node = namespaceNode(task, prefix);
      node.evidence = task.evidence.map(factId);
      node.requires = task.requires.map(factId);
      node.at = at + (task.at ?? 0);
      occurrence.tasks.push(node.id);
      nodes.push(node);
    }
    observed.set(identity, occurrence);
    arrivals.push(occurrence);
  };
  for (const source of sources) {
    if (!validId(source?.id) || sourceIds.has(source.id))
      throw new Error('Arrival source IDs must be valid and unique');
    sourceIds.add(source.id);
    if (source.type === 'timer') {
      if (
        !validTime(source.start) ||
        !validTime(source.every) ||
        source.every === 0 ||
        !Number.isSafeInteger(source.count) ||
        source.count < 1 ||
        source.count > maxTasks
      )
        throw new Error('Invalid bounded timer');
      for (let index = 0; index < source.count; index++)
        add(
          source.id,
          `tick${index}`,
          source.start + index * source.every,
          source.template
        );
    } else if (source.type === 'webhook' && Array.isArray(source.events)) {
      for (const event of source.events)
        add(source.id, event.id, event.at, event.template ?? source.template);
    } else throw new Error('Unsupported arrival source');
  }
  nodes.sort((a, b) => (a.at ?? 0) - (b.at ?? 0));
  return { flow: validateFlow({ ...flow, nodes }), arrivals };
}
