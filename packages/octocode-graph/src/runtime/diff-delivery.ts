// Delivery for a structural diff keeps its nested shape. Each collection item is one evidence unit, including
// every witness nested inside it; summaries and snapshot identity repeat, while collections continue exactly once.
import { diffGraphs, type GraphDiff } from './diff.ts';
import { freezeReplay, queryReplayStore } from './query-replay.ts';
import type { QueryData } from './query-index.ts';
import {
  accountPage,
  DEFAULT_QUERY_TOKENS,
  estimatedTokens,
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
}

export interface DiffContinuation {
  tool: 'diff_graph';
  arguments: {
    before: string;
    after: string;
    tokens: number;
    cursor: string;
    format: 'json';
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
}

export type PagedDiff<T extends GraphDiff = GraphDiff> = T & {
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
  prefix: number[];
}
const plans = new WeakMap<GraphDiff, DiffPlan>();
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
export function runDiff(
  beforeGraph: QueryData,
  afterGraph: QueryData,
  request: DiffPageRequest
): PagedDiff {
  const before = graphDigest(beforeGraph),
    after = graphDigest(afterGraph);
  const key = hash(['diff-v1', before, after, request.before, request.after]);
  const store = queryReplayStore(afterGraph);
  let kept = request.cursor ? active.get(afterGraph) : undefined;
  if (kept?.key !== key) kept = undefined;
  if (!kept && request.cursor) {
    const saved = store?.read(key) as Partial<KeptDiff> | null | undefined;
    if (saved) {
      if (
        saved.key !== key ||
        !saved.full ||
        typeof saved.digest !== 'string' ||
        graphDigest(saved.full) !== saved.digest
      )
        throw new PageError('corrupt diff replay; restart the original diff');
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
  return pageDiff(kept.full, beforeGraph, afterGraph, {
    ...request,
    identity: hash([key, kept.digest]),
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

const encode = (cursor: Cursor) =>
  btoa(JSON.stringify(cursor))
    .replace(/\+/g, '-')
    .replace(/\//g, '_')
    .replace(/=+$/, '');

function decode(cursor: string): Cursor {
  try {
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
export function pageDiff<T extends GraphDiff>(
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
    plan = { units, base, prefix };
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

  function render(end: number): PagedDiff<T> {
    const page = structuredClone(base);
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
          tokens: budget,
          cursor: encode({ v: 1, identity, from: end, budget }),
          format: 'json',
        },
      };
      page.next = next;
    }
    page.pagination = {
      budget,
      tokens: 0,
      from,
      shown: end - from,
      total: units.length,
      hasMore: more,
    } satisfies DiffPagination;
    return accountPage(page) as unknown as PagedDiff<T>;
  }

  // The final page drops its continuation and can be smaller than an earlier prefix with the cursor attached.
  if (prefix[units.length] - prefix[from] <= budget * 4) {
    const complete = render(units.length);
    if (estimatedTokens(complete) <= budget) return complete;
  }
  let low = Math.min(from + 1, units.length),
    high = units.length;
  let bound = from;
  while (bound < high) {
    const middle = Math.ceil((bound + high) / 2);
    if (prefix[middle] - prefix[from] <= budget * 4) bound = middle;
    else high = middle - 1;
  }
  high = Math.max(low, bound);
  let best = render(low);
  while (low < high) {
    const middle = Math.ceil((low + high) / 2);
    const page = render(middle);
    if (estimatedTokens(page) <= budget) {
      low = middle;
      best = page;
    } else high = middle - 1;
  }
  if (best.pagination?.shown !== low - from) best = render(low);
  return best;
}
