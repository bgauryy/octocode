// Pure over the optional V8 parent table. An interval belongs to exactly one sampled leaf.
// Keep unmapped and recursive frames in the sequence even when no symbol can be compared.
import { QueryError, type QueryData } from './query-index.ts';
import { sha256 } from './paging/hash.ts';

export interface Frame {
  name: string;
  file?: string;
  symbol?: string | null;
  line?: number;
  column?: number;
  sourceLine?: number;
  reason?: string;
  origin?: string;
  pkg?: string;
}
export interface StackNode {
  parent: number;
  frame: Frame;
  self: number;
  samples: number | null;
}
type Provider = Record<string, unknown>;
type Kind = 'cpu' | 'heap';
interface PathCost {
  frames: Frame[];
  self: number;
  samples: number | null;
  workload: string | null;
}
function add(into: PathCost, cost: Pick<PathCost, 'self' | 'samples'>) {
  into.self += cost.self;
  into.samples =
    into.samples === null || cost.samples === null
      ? null
      : into.samples + cost.samples;
}

function readPaths(provider: Provider) {
  const nodes = provider.stacks as StackNode[];
  if (!Array.isArray(nodes))
    throw new QueryError(
      'No sampled paths retained. Reimport the raw profile with --stacks.'
    );
  const paths = new Map<string, PathCost>();
  const workload =
    typeof provider.workload === 'string' ? provider.workload : null;
  const ids: string[] = [];
  let sampled = 0,
    mapped = 0;
  for (const [i, node] of nodes.entries()) {
    const { parent, frame, self, samples } = node;
    if (
      !Number.isInteger(parent) ||
      parent < -1 ||
      parent >= i ||
      !Number.isFinite(self) ||
      self < 0 ||
      !frame ||
      typeof frame.name !== 'string' ||
      (samples !== null && (!Number.isSafeInteger(samples) || samples < 0))
    )
      throw new QueryError('Invalid sampled stack table');
    const id = sha256(JSON.stringify([ids[parent], frame]));
    ids.push(id);
    sampled += self;
    if (frame.file) mapped += self;
    if (!self && !samples) continue;
    let row = paths.get(id);
    if (!row) {
      const frames: Frame[] = [];
      for (let j = i; j >= 0; j = nodes[j].parent) frames.push(nodes[j].frame);
      row = {
        frames: frames.reverse(),
        workload,
        self: 0,
        samples: 0,
      };
      paths.set(id, row);
    }
    add(row, node);
  }
  if (
    sampled !== provider.sampled ||
    Math.abs(mapped - Number(provider.mapped)) > Math.max(1, sampled) * 1e-10
  )
    throw new QueryError('Sampled stack costs disagree with the provider');
  return paths;
}

export function sampledPaths(profiles: Provider[]) {
  const grouped = new Map<string, PathCost>();
  for (const profile of profiles) {
    for (const [id, path] of readPaths(profile)) {
      const key = JSON.stringify([
        profile.workload,
        profile.comparisonKey,
        profile.timing,
        id,
      ]);
      const existing = grouped.get(key);
      if (existing) add(existing, path);
      else grouped.set(key, path);
    }
  }
  return [...grouped.values()].sort(
    (a, b) =>
      Number(!a.frames.at(-1)?.file) - Number(!b.frames.at(-1)?.file) ||
      b.self - a.self
  );
}

function range(values: number[]) {
  if (!values.length) return null;
  values.sort((a, b) => a - b);
  const i = values.length >> 1;
  return {
    median: values.length % 2 ? values[i] : (values[i - 1] + values[i]) / 2,
    min: values[0],
    max: values.at(-1)!,
  };
}

export function sampleGaps(profiles: Provider[]) {
  const unmatchedSamples = profiles.reduce(
    (sum, p) => sum + Number(p.unmatchedSamples ?? 0),
    0
  );
  return unmatchedSamples ? { unmatchedSamples } : {};
}

function observation(d: QueryData, kind: Kind, workload: string) {
  const runs = (d.enrichment?.providers ?? []).filter(
    p => p.format === `${kind}profile` && p.workload === workload
  );
  const keys = new Set(runs.map(p => p.comparisonKey));
  const timing = new Set(runs.map(p => p.timing));
  const unit = kind === 'cpu' ? 'us' : 'bytes';
  const key = runs[0]?.comparisonKey;
  const mapping = new Set(
    runs.map(run =>
      JSON.stringify(
        (Array.isArray(run.sourceMaps) ? run.sourceMaps : [])
          .map(m => [m.bundle, m.sha256])
          .sort()
      )
    )
  );
  const problem =
    mapping.size > 1
      ? 'Inconsistent source maps'
      : !runs.length
        ? 'No matching workload'
        : runs.some(p => p.unit !== unit)
          ? 'Incompatible units'
          : runs.some(p => !Array.isArray(p.stacks))
            ? 'Reimport the raw profiles with --stacks'
            : typeof key !== 'string' || !key.trim() || keys.size !== 1
              ? 'Missing or mixed comparison keys'
              : timing.size !== 1 ||
                  (kind === 'cpu' &&
                    !['timeDeltas', 'hitCount'].includes(
                      String(runs[0].timing)
                    ))
                ? 'Incompatible timing'
                : runs.some(p => !Number(p.sampled))
                  ? 'No sampled cost'
                  : new Set(runs.map(p => p.sha256)).size !== runs.length
                    ? 'Duplicate profile artifacts'
                    : undefined;
  const share = (p: Provider) =>
    Number(p.sampled) > 0 ? [1 - Number(p.mapped) / Number(p.sampled)] : [];
  const stats = {
    revision: d.enrichment?.revision,
    runs: runs.length,
    ...sampleGaps(runs),
    unit: runs[0]?.unit,
    timing: runs[0]?.timing,
    sampled: range(runs.map(p => Number(p.sampled))),
    samples: range(
      runs.flatMap(p => (typeof p.samples === 'number' ? [p.samples] : []))
    ),
    unmappedShare: range(runs.flatMap(share)),
    problem,
  };
  return { runs, stats, key, mapping: [...mapping][0] };
}

// Only an unambiguous symbol or module scope may bridge revisions. A raw location
// still identifies an observation within one export. Never elide a missing parent.
function pathsByRun(
  d: QueryData,
  runs: Provider[],
  side: string,
  comparable: boolean
) {
  const unique = new Set<string>();
  const names = Map.groupBy(d.symbols ?? [], s =>
    JSON.stringify([s.file, s.name])
  );
  for (const group of names.values())
    if (group.length === 1) unique.add(group[0].id);
  const identity = (f: Frame) => {
    if (f.reason === '(root)') return '(root)';
    if (f.file && f.name === '(module scope)') return [f.file, 'module'];
    if (f.symbol && unique.has(f.symbol) && f.name !== '(anonymous)')
      return [f.symbol, f.name];
    return null;
  };
  const rows = new Map<
    string,
    { frames: Frame[]; costs: PathCost[]; shares: number[] }
  >();
  for (const run of runs) {
    if (!Array.isArray(run.stacks)) continue;
    const paths = readPaths(run);
    const keys = new Map<string, string[]>();
    for (const [id, row] of paths) {
      // Compare a mapped application route only under an identical runtime prefix.
      // Never bridge an unknown between two application frames.
      const start = row.frames.findIndex(f => !!f.file);
      const sequence = row.frames.map((f, i) =>
        i < start &&
        ((f.reason === 'node internals' && f.origin) ||
          (f.reason === 'native' && f.name !== '(anonymous)'))
          ? ['runtime', f.reason, f.name, f.origin]
          : identity(f)
      );
      if (!comparable || sequence.includes(null) || !row.frames.at(-1)?.file)
        continue;
      const key = JSON.stringify(sequence);
      const list = keys.get(key) ?? [];
      list.push(id);
      keys.set(key, list);
    }
    const safe = new Map(
      [...keys]
        .filter(([, ids]) => ids.length === 1)
        .map(([key, ids]) => [ids[0], key])
    );
    for (const [id, row] of paths) {
      const key = safe.get(id) ?? side + id;
      const data = rows.get(key) ?? {
        frames: row.frames,
        costs: [],
        shares: [],
      };
      data.costs.push(row);
      if (Number(run.sampled) > 0)
        data.shares.push(row.self / Number(run.sampled));
      rows.set(key, data);
    }
  }
  const result = new Map(
    [...rows].map(([key, { frames, costs, shares }]) => [
      key,
      {
        frames,
        runs: costs.length,
        self: range(costs.map(c => c.self))!,
        samples: range(
          costs.flatMap(c => (c.samples === null ? [] : [c.samples]))
        ),
        share: range(shares),
      },
    ])
  );
  return result;
}

export function compareProfiles(
  base: QueryData,
  head: QueryData,
  kind: Kind,
  workload: string
) {
  const left = observation(base, kind, workload),
    right = observation(head, kind, workload);
  const reason =
    left.stats.problem ??
    right.stats.problem ??
    (left.mapping !== right.mapping
      ? 'Different source maps'
      : left.key !== right.key
        ? 'Different input or environment keys'
        : left.stats.timing !== right.stats.timing
          ? 'Different collector timing'
          : undefined);
  const comparable = !reason;
  const old = pathsByRun(base, left.runs, 'a', comparable),
    now = pathsByRun(head, right.runs, 'b', comparable);
  const paths = [...new Set([...old.keys(), ...now.keys()])]
    .map(key => {
      const before = old.get(key),
        after = now.get(key);
      const paired =
        before &&
        after &&
        before.runs === left.runs.length &&
        after.runs === right.runs.length &&
        before.share &&
        after.share;
      return {
        before,
        after,
        ...(paired &&
          before &&
          after && {
            delta: after.self.median - before.self.median,
            shareDelta: after.share!.median - before.share!.median,
            ...(before.self.median > 0 && {
              percent:
                (100 * (after.self.median - before.self.median)) /
                before.self.median,
            }),
          }),
      };
    })
    .sort(
      (a, b) =>
        Number(b.delta !== undefined) - Number(a.delta !== undefined) ||
        Math.abs(b.delta ?? 0) - Math.abs(a.delta ?? 0) ||
        (b.after?.self.median ?? 0) - (a.after?.self.median ?? 0)
    );
  return {
    profiles: kind,
    workload,
    comparable,
    reason,
    before: left.stats,
    after: right.stats,
    basis:
      'Exclusive cost per observed stack. Shares use all sampled cost. Missing or ambiguous routes have no delta. Hit counts estimate timing.',
    paths,
  };
}
