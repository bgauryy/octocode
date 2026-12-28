import { sha256 } from './hash.ts';

/** Saved answers default to approximately 4096 tokens; callers can request another positive budget. */
export const DEFAULT_QUERY_TOKENS = 4096;

export class PageError extends Error {}

export interface PageRequest {
  tokens: number;
  cursor?: string;
  explicit: boolean;
  /** A transport-owned replay receipt before the pure cursor; the transport removes it before decoding. */
  cursorPrefix?: string;
  /** Execution replay has already checked these graph bytes for this request. Never supplied by query text. */
  graphIdentity?: string;
  /** Immutable complete answer retaining prepared delivery variants across its pages. */
  source?: object;
}

/** Remove delivery controls before interpreting the operation's own arguments. */
export function parsePage(words: string[]): {
  tokens: string[];
  request: PageRequest;
} {
  const tokens: string[] = [];
  const request: PageRequest = {
    tokens: DEFAULT_QUERY_TOKENS,
    explicit: false,
  };
  const seen = new Set<string>();
  for (let i = 0; i < words.length; i++) {
    const arg = words[i];
    const eq = arg.indexOf('=');
    const flag = eq < 0 ? arg : arg.slice(0, eq);
    if (flag !== '--tokens' && flag !== '--cursor') {
      tokens.push(arg);
      continue;
    }
    if (seen.has(flag))
      throw new PageError(`${flag} may be supplied only once`);
    seen.add(flag);
    const value = eq < 0 ? words[++i] : arg.slice(eq + 1);
    if (flag === '--cursor') {
      if (!value || value.startsWith('--'))
        throw new PageError('--cursor needs the cursor from next.query');
      request.cursor = value;
    } else {
      const n = Number(value);
      if (!value || !/^\d+$/.test(value) || !Number.isSafeInteger(n) || n < 1)
        throw new PageError('--tokens needs a positive safe integer');
      request.tokens = n;
      request.explicit = true;
    }
  }
  return { tokens, request };
}

interface Cursor {
  v: 1;
  graph: string;
  query: string;
  answer: string;
  from: number;
  budget: number;
}

// Only the offset must travel. Recompute the binding from the same graph,
// query, answer and budget on resume, including the offset to catch edits.
type Identity = Pick<Cursor, 'graph' | 'query' | 'answer'>;
function encode(identity: Identity, budget: number, from: number) {
  const binding = sha256(
    JSON.stringify([
      identity.graph,
      identity.query,
      identity.answer,
      budget,
      from,
    ])
  );
  return `2_${from}_${binding}`;
}

function resume(value: string, identity: Identity, budget: number) {
  if (value.startsWith('2_')) {
    const from = Number(value.slice(2, value.indexOf('_', 2)));
    if (
      !Number.isSafeInteger(from) ||
      from < 1 ||
      encode(identity, budget, from) !== value
    )
      throw new PageError(
        'stale or invalid query cursor: the graph, answer, query or token budget changed; restart the original query'
      );
    return from;
  }
  // A saved first page may predate compact receipts.
  const cursor = decode(value);
  if (cursor.graph !== identity.graph || cursor.answer !== identity.answer)
    throw new PageError(
      'stale query cursor: the graph or answer changed; restart the original query'
    );
  if (cursor.query !== identity.query || cursor.budget !== budget)
    throw new PageError(
      'query cursor belongs to another query or token budget; use next.query unchanged'
    );
  return cursor.from;
}

function decode(value: string): Cursor {
  try {
    if (!/^[A-Za-z0-9_-]+$/.test(value)) throw new Error('encoding');
    const c: unknown = JSON.parse(
      atob(value.replace(/-/g, '+').replace(/_/g, '/'))
    );
    if (!c || typeof c !== 'object') throw new Error('object');
    const p = c as Record<string, unknown>;
    if (
      p.v !== 1 ||
      !['graph', 'query', 'answer'].every(
        k => typeof p[k] === 'string' && /^[a-f0-9]{64}$/.test(p[k])
      ) ||
      !Number.isSafeInteger(p.from) ||
      Number(p.from) < 1 ||
      !Number.isSafeInteger(p.budget) ||
      Number(p.budget) < 1
    )
      throw new Error('fields');
    return c as Cursor;
  } catch {
    throw new PageError('invalid query cursor; restart the original query');
  }
}

const quote = (word: string) =>
  /[\s"'\\]/.test(word) ? JSON.stringify(word) : word;
export const queryText = (tokens: string[]) => tokens.map(quote).join(' ');
export const estimatedTokens = (value: unknown) =>
  Math.ceil(JSON.stringify(value).length / 4);

// These fields describe the request and its scope, not separate evidence. They are the small repeated wrapper.
const ROUTING = new Set([
  'ok',
  'op',
  'text',
  'scope',
  'summary',
  'readAs',
  'tests',
  'imports',
  'weak',
  'load',
  'lspStatus',
  'failed',
  'freshness',
  'type',
  'from',
  'at',
  'id',
  'seq',
  't',
]);
interface Unit {
  field: string;
  value: unknown;
  array: boolean;
}
interface Prepared {
  signature: Record<string, unknown>;
  units: Unit[];
  prefix: number[];
  answer: string;
}
const prepared = new WeakMap<object, Prepared[]>();
const same = (a: Record<string, unknown>, b: Record<string, unknown>) => {
  const keys = Object.keys(a);
  return (
    keys.length === Object.keys(b).length &&
    keys.every(
      k =>
        Object.hasOwn(b, k) &&
        (a[k] === b[k] || JSON.stringify(a[k]) === JSON.stringify(b[k]))
    )
  );
};

/** Re-account after a transport adds warnings or other response metadata. */
export function accountPage<T extends Record<string, unknown>>(page: T): T {
  const pagination = page.pagination as Record<string, unknown> | undefined;
  if (!pagination) return page;
  // Only pagination changes while the estimate settles (including its own
  // digit count and the oversized flag). Serialize the evidence just once.
  const fixed = JSON.stringify(page).length - JSON.stringify(pagination).length;
  for (;;) {
    const size = Math.ceil((fixed + JSON.stringify(pagination).length) / 4);
    const oversized = size > Number(pagination.budget);
    if (
      pagination.tokens === size &&
      Boolean(pagination.oversized) === oversized
    )
      break;
    pagination.tokens = size;
    if (oversized) pagination.oversized = true;
    else delete pagination.oversized;
  }
  return page;
}

/**
 * Deliver whole evidence values. Rows come first, then the independent top-level arrays and scalar/object evidence.
 * No source row, witness list, path, or object is sliced. A cursor pins the graph,
 * query and full computed answer, so a refresh or changing search sidecar cannot silently change the walk's remainder.
 */
export function pageResult<T extends Record<string, unknown>>(
  result: T,
  graph: unknown,
  request: PageRequest,
  queryTokens: string[]
): T {
  if (result.ok === false) return result;
  const text = queryText(queryTokens);
  const clean: Record<string, unknown> = { ...result, text };
  if (
    !request.cursor &&
    !request.explicit &&
    estimatedTokens(clean) <= request.tokens
  )
    return result;

  const arrays = Object.entries(clean)
    .filter(([, v]) => Array.isArray(v))
    .sort(([a], [b]) => (a === 'rows' ? -1 : b === 'rows' ? 1 : 0));
  // A forgiving first query records how it was interpreted. Its continuation uses that normalized query, so the
  // interpretation note is absent there; it is provenance metadata, not a change in the selected evidence.
  // Freshness describes the current source check, independently of the pinned graph's unchanged evidence.
  const {
    readAs: _readAs,
    freshness: _freshness,
    type: _type,
    from: _from,
    at: _at,
    id: _id,
    seq: _seq,
    t: _t,
    ...identityAnswer
  } = clean;
  const retained =
    request.source && Object.isFrozen(request.source)
      ? (prepared.get(request.source) ?? [])
      : [];
  let plan = retained.find(candidate =>
    same(candidate.signature, identityAnswer)
  );
  if (!plan) {
    const units: Unit[] = [];
    for (const [field, values] of arrays)
      for (const value of values as unknown[])
        units.push({ field, value, array: true });
    units.push(
      ...Object.entries(clean)
        .filter(
          ([k, v]) =>
            !ROUTING.has(k) &&
            k !== 'next' &&
            !Array.isArray(v) &&
            v !== undefined
        )
        .map(([field, value]) => ({ field, value, array: false }))
    );
    const prefix = [0];
    for (const unit of units)
      prefix.push(
        prefix.at(-1)! + (JSON.stringify(unit.value) ?? 'null').length + 1
      );
    plan = {
      signature: identityAnswer,
      units,
      prefix,
      answer: sha256(JSON.stringify(identityAnswer)),
    };
    if (request.source && Object.isFrozen(request.source))
      prepared.set(request.source, [...retained, plan]);
  }
  const { units, prefix } = plan;
  const identity = {
    graph: request.graphIdentity ?? sha256(JSON.stringify(graph)),
    query: sha256(JSON.stringify(queryTokens)),
    answer: plan.answer,
  };
  let from = 0;
  if (request.cursor) {
    from = resume(request.cursor, identity, request.tokens);
    if (from >= units.length)
      throw new PageError(
        'query cursor is past the evidence; restart the original query'
      );
  }
  const base = Object.fromEntries(
    Object.entries(clean).filter(([k]) => ROUTING.has(k))
  );
  for (const [field] of arrays) base[field] = [];
  const next =
    clean.next && typeof clean.next === 'object'
      ? (clean.next as Record<string, unknown>)
      : {};
  const baseQuery = text;

  function render(end: number) {
    const page: Record<string, unknown> = { ...base };
    for (const [field] of arrays) page[field] = [];
    for (let i = from; i < end; i++) {
      const unit = units[i];
      if (unit.array) (page[unit.field] as unknown[]).push(unit.value);
      else page[unit.field] = unit.value;
    }
    const more = end < units.length;
    if (more) {
      const cursor = encode(identity, request.tokens, end);
      const budget = ` --tokens ${request.tokens}`;
      page.next = {
        ...next,
        query: `${baseQuery}${budget} --cursor ${request.cursorPrefix ?? ''}${cursor}`,
      };
    } else if (Object.keys(next).length) page.next = next;
    const pagination: Record<string, unknown> = {
      budget: request.tokens,
      tokens: 0,
      from,
      shown: end - from,
      total: units.length,
      hasMore: more,
    };
    page.pagination = pagination;
    return accountPage(page);
  }

  // Sizing probes only read the evidence. Detach the winning page once,
  // including any nested next calls inherited from the full answer.
  return structuredClone(fitPage(from, prefix, request.tokens, render)) as T;
}

/** Shared by saved queries and comparisons. The prefix bounds bare evidence size.
 * Only a rendered page knows the cost of metadata, separators and the continuation.
 * The last page drops that continuation and may fit even if a shorter prefix does not.
 */
export function fitPage<T>(
  from: number,
  prefix: readonly number[],
  budget: number,
  render: (end: number) => T
): T {
  const total = prefix.length - 1;
  let low = Math.min(from + 1, total),
    high = total;
  const fits = (page: T) => estimatedTokens(page) <= budget;
  if (prefix[total] - prefix[from] <= budget * 4) {
    const complete = render(total);
    if (low === total || fits(complete)) return complete;
  }
  let bound = from;
  while (bound < high) {
    const mid = Math.ceil((bound + high) / 2);
    if (prefix[mid] - prefix[from] <= budget * 4) bound = mid;
    else high = mid - 1;
  }
  high = Math.max(low, bound);
  let best = render(low);
  if (!fits(best)) return best; // Always advance by at least one whole item.
  while (low < high) {
    const mid = Math.ceil((low + high) / 2);
    const page = render(mid);
    if (fits(page)) {
      low = mid;
      best = page;
    } else high = mid - 1;
  }
  return best;
}
