// Delivery for a structural diff keeps its nested shape. Each collection item is one evidence unit, including
// every witness nested inside it; summaries and snapshot identity repeat, while collections continue exactly once.
import { diffGraphs, type GraphDiff } from './diff.ts';
import { freezeReplay, queryReplayStore } from './query-replay.ts';
import type { QueryData } from './query-index.ts';
import {
  accountPage,
  DEFAULT_QUERY_TOKENS,
  estimatedTokens,
  fitPage,
  PageError,
} from './paging/index.ts';
import { memoizedGraphDigest, sha256 } from './paging/hash.ts';

export interface DiffPageRequest {
  /** Resolved saved graph files, never a moving project-directory selection. */
  before: string;
  after: string;
  tokens?: number;
  cursor?: string;
  /** Validated by runDiff; not a user-visible option. */
  identity?: string;
  pair?: string;
  profiles?: 'cpu' | 'heap';
  workload?: string;
}

export interface DiffContinuation {
  tool: 'diff_graph';
  arguments: {
    before: string;
    after: string;
    tokens: number;
    cursor: string;
    format: 'json';
    pair?: string;
    profiles?: 'cpu' | 'heap';
    workload?: string;
  };
}

export interface DiffPagination {
  budget: number;
  tokens: number;
  /** Zero-based offset and count of indivisible collection items, across all nested collections. */
  from: number;
  shown: number;
  total: number;
  hasMore: boolean;
  oversized?: boolean;
  /** Reuse the first page for invariant inventory and coverage metadata. */
  continuation?: true;
}

export type PagedDiff<T extends object = GraphDiff> = T & {
  pagination?: DiffPagination;
  next?: DiffContinuation;
};

interface Unit {
  path: string[];
  value: unknown;
}
interface DiffPlan {
  units: Unit[];
  base: Record<string, unknown>;
  continuation?: Record<string, unknown>;
  headerTokens: number;
  prefix: number[];
}
const plans = new WeakMap<object, DiffPlan>();
interface KeptDiff {
  key: string;
  full: GraphDiff;
  digest: string;
}
const active = new WeakMap<QueryData, KeptDiff>();
const hash = (value: unknown) => sha256(JSON.stringify(value));
const graphDigest = (graph: object) =>
  memoizedGraphDigest(graph, () => JSON.stringify(graph));

/** A fresh diff computes once; continuation requests replay that result after checking both input snapshots. */
export function comparison(
  beforeGraph: QueryData,
  afterGraph: QueryData,
  request: DiffPageRequest
) {
  // Saved input pins cover the exact bytes read. Plain API objects can be mutated at any depth.
  const key = hash([
    'diff-v2',
    request.pair ?? [hash(beforeGraph), hash(afterGraph)],
    request.before,
    request.after,
  ]);
  const store = queryReplayStore(afterGraph);
  let kept = active.get(afterGraph);
  if (kept?.key !== key) kept = undefined;
  if (!kept) {
    const saved = store?.read(key) as Partial<KeptDiff> | null | undefined;
    if (saved) {
      if (
        saved.key !== key ||
        !saved.full ||
        typeof saved.digest !== 'string' ||
        graphDigest(saved.full) !== saved.digest
      ) {
        if (request.cursor)
          throw new PageError('corrupt diff replay; restart the original diff');
      } else
        kept = { key, full: freezeReplay(saved.full), digest: saved.digest };
    }
  }
  if (!kept) {
    const full = freezeReplay(
      structuredClone(diffGraphs(beforeGraph, afterGraph))
    );
    kept = { key, full, digest: graphDigest(full) };
    store?.write(key, kept);
  }
  active.set(afterGraph, kept);
  return kept;
}

export function runDiff(
  beforeGraph: QueryData,
  afterGraph: QueryData,
  request: DiffPageRequest
): PagedDiff {
  const kept = comparison(beforeGraph, afterGraph, request);
  return pageDiff(kept.full, beforeGraph, afterGraph, {
    ...request,
    identity: hash([kept.key, kept.digest]),
  });
}

interface Cursor {
  v: 1;
  identity: string;
  from: number;
  budget: number;
}

const record = (value: unknown): value is Record<string, unknown> =>
  value !== null && typeof value === 'object' && !Array.isArray(value);

// Stop at an array: its objects (and their nested arrays) are indivisible evidence, not more collection paths.
function skeleton(value: unknown, units: Unit[], path: string[] = []): unknown {
  if (Array.isArray(value)) {
    for (const item of value) units.push({ path, value: item });
    return [];
  }
  if (record(value))
    return Object.fromEntries(
      Object.entries(value).map(([key, child]) => [
        key,
        skeleton(child, units, [...path, key]),
      ])
    );
  return value;
}

// Repeated inventory can leave only a single evidence item per response. The first
// page has every scalar. Later pages keep collection paths (including nested gaps),
// scope warnings, snapshot identity, and the summary used by both text renderers.
function continuationBase(base: Record<string, unknown>) {
  const retain = new Set([
    'id',
    'contentSha256',
    'isPartial',
    'scopeWarning',
    'bindingScope',
    'declarationPopulation',
    'lsp',
  ]);
  function context(value: Record<string, unknown>): Record<string, unknown> {
    const result: Record<string, unknown> = {};
    for (const [key, child] of Object.entries(value)) {
      if (record(child)) {
        const nested = context(child);
        if (Object.keys(nested).length) result[key] = nested;
      } else if (Array.isArray(child) || retain.has(key)) result[key] = child;
    }
    return result;
  }
  if (
    !record(base.coverage) ||
    !record(base.snapshots) ||
    !record(base.summary)
  )
    return base;
  // Keep nonzero counters. The first page distinguishes a recorded zero from an unavailable field.
  const summary = Object.fromEntries(
    Object.entries(base.summary).filter(([, value]) => value !== 0)
  );
  return {
    ...base,
    summary,
    coverage: context(base.coverage),
    snapshots: context(base.snapshots),
  };
}

// Encode the already opaque SHA-256 directly. Decode v1 JSON cursors for older clients.
const encode = ({ identity, from, budget }: Cursor) =>
  `2.${identity}.${from}.${budget}`;

function decode(cursor: string): Cursor {
  try {
    const compact = /^2\.([a-f0-9]{64})\.([1-9]\d*)\.([1-9]\d*)$/.exec(cursor);
    if (compact) {
      const from = Number(compact[2]),
        budget = Number(compact[3]);
      if (!Number.isSafeInteger(from) || !Number.isSafeInteger(budget))
        throw new Error('fields');
      return { v: 1, identity: compact[1], from, budget };
    }
    if (!/^[A-Za-z0-9_-]+$/.test(cursor)) throw new Error('encoding');
    const value: unknown = JSON.parse(
      atob(cursor.replace(/-/g, '+').replace(/_/g, '/'))
    );
    if (
      !record(value) ||
      value.v !== 1 ||
      typeof value.identity !== 'string' ||
      !/^[a-f0-9]{64}$/.test(value.identity) ||
      !Number.isSafeInteger(value.from) ||
      Number(value.from) < 1 ||
      !Number.isSafeInteger(value.budget) ||
      Number(value.budget) < 1
    )
      throw new Error('fields');
    return value as unknown as Cursor;
  } catch {
    throw new PageError('invalid diff cursor; restart the original diff');
  }
}

/**
 * Page a fully computed diff without changing its analytical API or dropping any nested evidence. The exact JSON
 * reply (including the MCP-shaped continuation) decides the budget. A changed graph, diff, scope or token budget
 * refuses an old continuation instead of silently moving its offset to another answer.
 */
export function pageDiff<T extends object>(
  diff: T,
  beforeGraph: QueryData,
  afterGraph: QueryData,
  request: DiffPageRequest
): PagedDiff<T> {
  const budget = request.tokens ?? DEFAULT_QUERY_TOKENS;
  if (!Number.isSafeInteger(budget) || budget < 1)
    throw new PageError('diff --tokens needs a positive safe integer');
  if (
    request.cursor !== undefined &&
    (typeof request.cursor !== 'string' || !request.cursor)
  )
    throw new PageError('invalid diff cursor; use next.arguments unchanged');
  if (!request.before || !request.after)
    throw new PageError(
      'diff paging needs the resolved before and after graph paths'
    );
  if (
    !request.cursor &&
    request.tokens === undefined &&
    estimatedTokens(diff) <= budget
  )
    return diff;

  let plan = Object.isFrozen(diff) ? plans.get(diff) : undefined;
  if (!plan) {
    const units: Unit[] = [];
    const base = skeleton(diff, units) as Record<string, unknown>;
    const prefix = [0];
    for (const unit of units)
      prefix.push(
        prefix.at(-1)! + (JSON.stringify(unit.value) ?? 'null').length + 1
      );
    plan = { units, base, prefix, headerTokens: estimatedTokens(base) };
    if (Object.isFrozen(diff)) plans.set(diff, plan);
  }
  const { units, base, prefix } = plan;
  const identity =
    request.identity ??
    hash([
      request.before,
      request.after,
      graphDigest(beforeGraph),
      graphDigest(afterGraph),
      graphDigest(diff),
    ]);
  let from = 0;
  if (request.cursor) {
    const cursor = decode(request.cursor);
    if (cursor.identity !== identity)
      throw new PageError(
        'stale diff cursor: the graphs, diff or selected paths changed; restart the original diff'
      );
    if (cursor.budget !== budget)
      throw new PageError(
        'diff cursor belongs to another token budget; use next.arguments unchanged'
      );
    from = cursor.from;
    if (from >= units.length)
      throw new PageError(
        'diff cursor is past the evidence; restart the original diff'
      );
  }

  const frame =
    from && plan.headerTokens > budget / 2
      ? (plan.continuation ??= continuationBase(base))
      : base;

  function render(end: number): PagedDiff<T> {
    const page = structuredClone(frame);
    for (let i = from; i < end; i++) {
      const unit = units[i];
      const target = unit.path.reduce<unknown>(
        (parent, key) => (parent as Record<string, unknown>)[key],
        page
      ) as unknown[];
      target.push(structuredClone(unit.value));
    }
    const more = end < units.length;
    if (more) {
      const next: DiffContinuation = {
        tool: 'diff_graph',
        arguments: {
          before: request.before,
          after: request.after,
          ...(request.pair && { pair: request.pair }),
          ...(request.profiles && {
            profiles: request.profiles,
            workload: request.workload,
          }),
          tokens: budget,
          cursor: encode({ v: 1, identity, from: end, budget }),
          format: 'json',
        },
      };
      page.next = next;
    }
    page.pagination = {
      ...(frame !== base && { continuation: true as const }),
      budget,
      tokens: 0,
      from,
      shown: end - from,
      total: units.length,
      hasMore: more,
    } satisfies DiffPagination;
    return accountPage(page) as unknown as PagedDiff<T>;
  }

  return fitPage(from, prefix, budget, render);
}
