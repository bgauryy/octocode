/** Inspect independent lifetimes; a hit or retained entry is not evidence freshness. */
export function cacheLayers(sim) {
  const available = sim.caches.filter(
    c => c.availableAt <= sim.time && sim.time - c.time < sim.p.cacheTtl
  ).length;
  const fresh = [...sim.memory.values()].filter(
    m => m.revision === sim.worldVersion && sim.time - m.time < sim.p.memoryTtl
  ).length;
  return [
    {
      name: 'Working context',
      entries: [...sim.agents.values()].reduce(
        (n, a) => n + a.blocks.length,
        0
      ),
      state: 'Per-agent blocks, including cached input',
      scope: 'Agent window',
      invalidation: 'Compaction or checkpoint restore',
      economics: 'Every admitted model request accounts for included tokens',
    },
    {
      name: 'Provider prompt cache',
      entries: sim.caches.length,
      state: `${available} time-eligible entries; exact prefix still required`,
      scope: sim.p.cache,
      invalidation: `TTL / prefix edit / eviction; resume ${sim.p.resumeCache}`,
      economics:
        'Cached input price and optional write premium; window size unchanged',
    },
    {
      name: 'Tool-result memo',
      entries: sim.memo.size,
      state: 'Versioned read-only results',
      scope: 'Agent scope + arguments + source revision',
      invalidation: 'Source mutation or simulated crash',
      economics:
        'Hit avoids tool execution fee; returned context can still cost model tokens',
    },
    {
      name: 'Stored memory',
      entries: sim.memory.size,
      state: `${fresh} fresh; recalled text remains a lead`,
      scope: 'Memory key + agent scope',
      invalidation: 'TTL or source revision drift',
      economics:
        'Lookup/write fees and optional processing; later model input billed separately',
    },
    {
      name: 'Artifacts',
      entries: sim.artifacts.size,
      state: `${[...sim.artifacts.values()].filter(a => a.status === 'complete').length} complete captures; current evidence checked separately`,
      scope: 'Simulated run artifact store',
      invalidation: 'Capture bounds/failure; source drift invalidates evidence',
      economics:
        'Capture storage fee not modeled; retrieval adds declared context',
    },
    {
      name: 'Session checkpoint',
      entries: sim.snapshot ? 1 : 0,
      state: sim.snapshot
        ? sim.snapshot.worldVersion === sim.worldVersion
          ? 'Source revision matches'
          : 'Source changed; verification invalidated on resume'
        : 'None',
      scope: 'Quiescent session snapshot',
      invalidation:
        'Overwrite or page reload; current authority survives resume',
      economics:
        'Persistence I/O unpriced; replay and hooks can incur new costs',
    },
  ];
}
