// A provider request is evaluated once, then its complete ranked answer is replayed across saved-query pages.
// Receipts are private random identifiers, not caches for future independent searches: a new request earns a new
// judgment, while a continuation fails explicitly if its stored result has expired or no longer matches its input.
import { randomBytes } from 'node:crypto';
import { cacheKey, getDerived, putDerived } from '../graph-cache.ts';
import type { DerivedOptions } from '../graph-cache.ts';
import { queryText } from '../paging/index.ts';
import type { QueryResult } from '../query-api.ts';

export interface ReplayBindings {
  graph: unknown;
  tokens: string[];
  source: QueryResult;
}

interface Identity {
  graph: string;
  query: string;
  source: string;
}

interface Replay {
  version: 1;
  identity: Identity;
  result: QueryResult;
  digest: string;
}

const NAMESPACE = 'provider-reply';
const record = (v: unknown): v is Record<string, unknown> =>
  v !== null && typeof v === 'object' && !Array.isArray(v);

function identityOf({ graph, tokens, source }: ReplayBindings): Identity {
  const { readAs: _readAs, freshness: _freshness, ...answer } = source;
  return {
    graph: cacheKey(graph),
    query: cacheKey(tokens),
    source: cacheKey({ ...answer, text: queryText(tokens) }),
  };
}

function read(receipt: string, options: DerivedOptions): Replay {
  if (!/^[a-f0-9]{32}$/.test(receipt))
    throw new Error(
      'invalid provider replay receipt; restart the original search'
    );
  const value = getDerived(NAMESPACE, { receipt }, options);
  if (
    !record(value) ||
    value.version !== 1 ||
    !record(value.identity) ||
    !record(value.result)
  )
    throw new Error(
      'provider replay is missing or corrupt; restart the original search to request a new judgment'
    );
  const r = value.result;
  if (
    typeof r.ok !== 'boolean' ||
    typeof r.op !== 'string' ||
    typeof r.summary !== 'string' ||
    !record(r.scope) ||
    !Array.isArray(r.rows) ||
    !Array.isArray(r.edges) ||
    !Array.isArray(r.nodes) ||
    typeof value.digest !== 'string' ||
    cacheKey(r) !== value.digest ||
    !['graph', 'query', 'source'].every(
      k => typeof (value.identity as Record<string, unknown>)[k] === 'string'
    )
  )
    throw new Error(
      'provider replay is corrupt; restart the original search to request a new judgment'
    );
  return value as unknown as Replay;
}

/** Persist the complete provider answer and verify it can be replayed before publishing any continuation. */
export function saveReplay(
  full: QueryResult,
  bindings: ReplayBindings,
  options: DerivedOptions = {}
): string {
  const receipt = randomBytes(16).toString('hex');
  const value: Replay = {
    version: 1,
    identity: identityOf(bindings),
    result: full,
    digest: cacheKey(full),
  };
  putDerived(NAMESPACE, { receipt }, value, options);
  const stored = read(receipt, options);
  if (
    stored.digest !== value.digest ||
    cacheKey(stored.identity) !== cacheKey(value.identity)
  )
    throw new Error(
      'provider replay could not be stored faithfully; no continuation was issued'
    );
  return receipt;
}

/** Read only this issued judgment. A missing or stale receipt never silently runs the billed provider again. */
export function loadReplay(
  receipt: string,
  bindings: ReplayBindings,
  options: DerivedOptions = {}
): QueryResult {
  const saved = read(receipt, options);
  const expected = identityOf(bindings);
  if (saved.identity.query !== expected.query)
    throw new Error(
      'provider replay belongs to another query; use next.query unchanged'
    );
  if (
    saved.identity.graph !== expected.graph ||
    saved.identity.source !== expected.source
  )
    throw new Error(
      'stale provider replay: the graph or source answer changed; restart the original search'
    );
  return saved.result;
}
