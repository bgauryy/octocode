// Execution replay is separate from delivery: only an issued continuation reads a previous computation.
// A fresh question always computes. The current graph content is checked even for an in-memory hit.
import { memoizedGraphDigest, sha256 } from './paging/hash.ts';
import {
  estimatedTokens,
  PageError,
  type PageRequest,
} from './paging/index.ts';
import { deliver } from './query-delivery.ts';
import type { QueryData, QueryResult } from './query-api.ts';

export interface QueryReplayStore {
  read(key: string): unknown;
  write(key: string, value: Kept<unknown>): void;
  /** Inputs outside data.json (for example a search sidecar), checked before every replay. */
  dependency?(tokens: string[]): string;
}
interface Kept<T = QueryResult> {
  key: string;
  full: T;
  digest: string;
}
const stores = new WeakMap<QueryData, QueryReplayStore>();
export const queryReplayStore = (D: QueryData) => stores.get(D);
// One live computation per data object; older queries can replay from disk or safely recompute.
const active = new WeakMap<QueryData, Kept>();
export function installQueryReplay(D: QueryData, store: QueryReplayStore) {
  stores.set(D, store);
  active.delete(D);
}
export function invalidateQueryReplay(D: QueryData) {
  active.delete(D);
}

export function freezeReplay<T>(value: T): T {
  if (value && typeof value === 'object') {
    for (const child of Object.values(value)) freezeReplay(child);
    Object.freeze(value);
  }
  return value;
}
const digest = (value: unknown) => sha256(JSON.stringify(value));
const graphSha = (graph: QueryData) =>
  memoizedGraphDigest(graph, () => JSON.stringify(graph));

export function replayQuery(
  D: QueryData,
  tokens: string[],
  request: PageRequest,
  compute: () => QueryResult
): QueryResult {
  const store = stores.get(D);
  let graphIdentity: string | undefined;
  const graphId = () => (graphIdentity ??= graphSha(D));
  const key = () =>
    digest([
      graphId(),
      tokens,
      request.tokens,
      store?.dependency?.(tokens) ?? '',
    ]);
  let full: QueryResult | undefined;
  if (request.cursor) {
    const binding = key();
    const kept = active.get(D);
    if (kept?.key === binding) full = kept.full;
    else {
      const saved = store?.read(binding) as Partial<Kept> | null | undefined;
      if (saved) {
        if (
          saved.key !== binding ||
          !saved.full ||
          typeof saved.digest !== 'string' ||
          digest(saved.full) !== saved.digest
        )
          throw new PageError(
            'corrupt query replay; restart the original query'
          );
        full = freezeReplay(saved.full);
        active.set(D, { key: binding, full, digest: saved.digest });
      }
    }
  }
  if (!full) {
    const computed = compute();
    if (!request.cursor && estimatedTokens(computed) <= request.tokens) {
      const small = deliver(computed, {
        graph: D,
        request: request.explicit
          ? { ...request, graphIdentity: graphId() }
          : request,
        tokens,
      });
      if (!(small.next as { query?: string } | undefined)?.query) return small;
    }
    full = freezeReplay(structuredClone(computed));
    const kept = { key: key(), full, digest: digest(full) };
    active.set(D, kept);
    store?.write(kept.key, kept);
  }
  return deliver(full, {
    graph: D,
    request: { ...request, graphIdentity: graphId(), source: full },
    tokens,
  });
}
