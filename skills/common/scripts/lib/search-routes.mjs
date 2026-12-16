// The planner can prepare arguments without loading providers or reading credentials.
export const KINDS = ['web', 'news', 'papers'];

// Keep one use per claim/direction and one request per literal query in each worker's batch.
export function queryRoutes(plan) {
  const batches = new Map();
  for (const { id, worker, queries } of plan) {
    for (const { surface, text, direction } of queries) {
      const owner = worker ?? 'unassigned';
      const key = JSON.stringify([owner, surface]);
      if (!batches.has(key)) batches.set(key, { worker: owner, surface, byText: new Map() });
      const { byText } = batches.get(key);
      if (!byText.has(text)) byText.set(text, new Map());
      byText.get(text).set(JSON.stringify([id, direction]), { id, direction });
    }
  }
  return [...batches.values()].map(({ worker, surface, byText }) => {
    const queries = [...byText].map(([text, uses]) => ({ text, uses: [...uses.values()] }));
    const route = { worker, surface, queries };
    if (KINDS.includes(surface)) {
      route.searchArgs = ['--kind', surface, ...queries.flatMap(({ text }) => ['--query', text])];
    }
    return route;
  });
}
