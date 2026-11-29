import { scc } from '../algorithms.ts';
import type { Graph } from '../graph-model.ts';

/** Inclusive reach counts and optional additive weights. SCCs share an answer. The condensation is processed in
 * 32-component blocks, so shared descendants are counted once without keeping a quadratic closure matrix. */
export function reachTotals(
  G: Graph,
  weight?: ArrayLike<number>,
  starts?: number[]
) {
  // A few requested roots cost fewer edge scans than a block pass over the whole graph.
  if (starts && starts.length < Math.ceil(G.n / 32)) {
    const counts = new Float64Array(G.n),
      sums = new Float64Array(G.n);
    const seen = new Int32Array(G.n).fill(-1),
      queue = new Int32Array(G.n);
    for (const start of starts) {
      let head = 0,
        tail = 1,
        sum = 0;
      queue[0] = start;
      seen[start] = start;
      while (head < tail) {
        const u = queue[head++];
        sum += weight?.[u] ?? 0;
        for (let k = G.out.offsets[u]; k < G.out.offsets[u + 1]; k++) {
          const v = G.out.targets[k];
          if (seen[v] !== start) {
            seen[v] = start;
            queue[tail++] = v;
          }
        }
      }
      counts[start] = tail;
      sums[start] = sum;
    }
    return { counts, sums };
  }
  const { comp, comps } = scc(G);
  const n = comps.length;
  const next = comps.map(() => new Set<number>());
  for (let u = 0; u < G.n; u++)
    for (let k = G.out.offsets[u]; k < G.out.offsets[u + 1]; k++) {
      const v = G.out.targets[k];
      if (comp[u] !== comp[v]) next[comp[u]].add(comp[v]);
    }
  const counts = Float64Array.from(comps, c => c.length);
  const sums = Float64Array.from(comps, c =>
    c.reduce((sum, v) => sum + (weight?.[v] ?? 0), 0)
  );
  const known = Uint8Array.from(sums, sum => (Number.isFinite(sum) ? 1 : 0));
  // Chains and forests need no set unions: each component has at most one successor.
  if (next.every(edges => edges.size <= 1)) {
    for (let u = 0; u < n; u++)
      for (const v of next[u]) {
        counts[u] += counts[v];
        sums[u] += sums[v];
        known[u] &= known[v];
      }
  } else {
    const ownCounts = counts.slice(),
      ownSums = sums.slice();
    // A path-count upper bound chooses plain walks for sparse disconnected graphs. Saturating the estimate at
    // the competing algorithm's work changes only the choice of exact algorithm, never its evidence.
    const blockCost =
      Math.ceil(n / 32) *
      (5 * n + next.reduce((sum, edges) => sum + edges.size, 0) + 1024);
    const work = new Float64Array(n);
    let walkCost = 0;
    for (let u = 0; u < n; u++) {
      let cost = 1 + next[u].size;
      for (const v of next[u]) cost = Math.min(blockCost, cost + work[v]);
      work[u] = cost;
      walkCost += cost;
    }
    if (walkCost < blockCost) {
      const seen = new Int32Array(n).fill(-1),
        queue = new Int32Array(n);
      for (let start = 0; start < n; start++) {
        let head = 0,
          tail = 1;
        queue[0] = start;
        seen[start] = start;
        counts[start] = 0;
        sums[start] = 0;
        while (head < tail) {
          const u = queue[head++];
          counts[start] += ownCounts[u];
          sums[start] += ownSums[u];
          for (const v of next[u])
            if (seen[v] !== start) {
              seen[v] = start;
              queue[tail++] = v;
            }
        }
        known[start] = Number.isFinite(sums[start]) ? 1 : 0;
      }
      return {
        counts: Float64Array.from(comp, c => counts[c]),
        sums: Float64Array.from(comp, c => (known[c] ? sums[c] : NaN)),
      };
    }
    counts.fill(0);
    sums.fill(0);
    known.fill(1);
    const masks = new Uint32Array(n);
    // Four byte lookup tables aggregate a full word in constant time, including weighted SCC sizes.
    const countTable = new Float64Array(4 * 256),
      sumTable = new Float64Array(4 * 256);
    for (let base = 0; base < n; base += 32) {
      masks.fill(0);
      countTable.fill(0);
      sumTable.fill(0);
      let unknown = 0;
      for (let bit = 0; bit < 32 && base + bit < n; bit++) {
        masks[base + bit] = 1 << bit;
        if (!Number.isFinite(ownSums[base + bit])) unknown |= 1 << bit;
      }
      for (let byte = 0; byte < 4; byte++)
        for (let mask = 1; mask < 256; mask++) {
          const bit = 31 - Math.clz32(mask & -mask),
            rest = mask & (mask - 1);
          const v = base + byte * 8 + bit,
            offset = byte * 256;
          countTable[offset + mask] =
            countTable[offset + rest] + (ownCounts[v] ?? 0);
          sumTable[offset + mask] =
            sumTable[offset + rest] +
            (Number.isFinite(ownSums[v]) ? ownSums[v] : 0);
        }
      for (let u = 0; u < n; u++) {
        for (const v of next[u]) masks[u] |= masks[v];
        const mask = masks[u];
        if (mask & unknown) known[u] = 0;
        for (let byte = 0; byte < 4; byte++) {
          const at = byte * 256 + ((mask >>> (byte * 8)) & 255);
          counts[u] += countTable[at];
          sums[u] += sumTable[at];
        }
      }
    }
  }
  return {
    counts: Float64Array.from(comp, c => counts[c]),
    sums: Float64Array.from(comp, c => (known[c] ? sums[c] : NaN)),
  };
}
