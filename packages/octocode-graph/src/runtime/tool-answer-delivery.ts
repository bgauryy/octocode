// Saved tool answers continue from a retained result, never by rerunning a mutation, provider or expensive check.
// Collection items and newline-preserving text lines are atomic. The complete outcome (for example `failed`) stays
// visible on every page, independently of whether that page contains the violation that caused it.
import { randomBytes } from 'node:crypto';
import {
  cacheKey,
  cacheHome,
  getDerived,
  putDerived,
  type DerivedOptions,
} from './graph-cache.ts';
import {
  accountPage,
  DEFAULT_QUERY_TOKENS,
  estimatedTokens,
  PageError,
} from './paging/index.ts';

export interface ToolContinuation {
  tool: string;
  arguments: Record<string, unknown> & { tokens: number; cursor: string };
}
export interface ToolPagination {
  budget: number;
  tokens: number;
  from: number;
  shown: number;
  total: number;
  hasMore: boolean;
  retained: true;
  oversized?: boolean;
}
export type ToolAnswerPage<T extends object> = T & {
  pagination?: ToolPagination;
  next?: ToolContinuation;
};
export interface ToolAnswerOptions {
  /** Optional current source identity. When supplied, a changed source refuses the retained continuation. */
  identity?: unknown;
  cache?: DerivedOptions;
  /** Arrays that hold structural objects, rather than indivisible evidence items. */
  containerArrays?: string[];
  /** Metadata collections required on each page, such as SARIF rule definitions. */
  repeatPaths?: string[];
}
interface Unit {
  path: string[];
  value: unknown;
  text: boolean;
}
interface Stored {
  version: 2;
  request: string;
  identity: string;
  base: Record<string, unknown>;
  units: Unit[];
  digest: string;
}
const NAMESPACE = 'tool-answer';
const prepared = new Map<string, WeakRef<Stored>>();
const TEXT = new Set(['markdown', 'content', 'output']);
const record = (value: unknown): value is Record<string, unknown> =>
  value !== null && typeof value === 'object' && !Array.isArray(value);

function skeleton(
  value: unknown,
  units: Unit[],
  containers: Set<string>,
  repeat: Set<string>,
  path: string[] = []
): unknown {
  const name = path.map(part => (/^\d+$/.test(part) ? '*' : part)).join('.');
  if (repeat.has(name)) return value;
  if (Array.isArray(value)) {
    if (containers.has(name))
      return value.map((item, i) =>
        skeleton(item, units, containers, repeat, [...path, String(i)])
      );
    for (const item of value) units.push({ path, value: item, text: false });
    return [];
  }
  if (typeof value === 'string' && TEXT.has(path.at(-1) ?? '')) {
    for (const line of value.match(/[^\n]*\n|[^\n]+$/g) ?? [])
      units.push({ path, value: line, text: true });
    return '';
  }
  if (record(value))
    return Object.fromEntries(
      Object.entries(value).map(([key, child]) => [
        key,
        skeleton(child, units, containers, repeat, [...path, key]),
      ])
    );
  return value;
}

function load(receipt: string, cache: DerivedOptions): Stored {
  const value = getDerived(NAMESPACE, { receipt }, cache);
  if (
    !record(value) ||
    value.version !== 2 ||
    !record(value.base) ||
    !Array.isArray(value.units)
  )
    throw new PageError(
      'retained tool answer is missing, expired or corrupt; restart the original request'
    );
  const key = `${cache.home ?? cacheHome()}:${receipt}`;
  const known = prepared.get(key)?.deref();
  if (
    known &&
    known.digest === value.digest &&
    known.request === value.request &&
    known.identity === value.identity
  )
    return known;
  if (
    typeof value.request !== 'string' ||
    typeof value.identity !== 'string' ||
    typeof value.digest !== 'string' ||
    cacheKey({ base: value.base, units: value.units }) !== value.digest
  )
    throw new PageError(
      'retained tool answer is corrupt; restart the original request'
    );
  const saved = value as unknown as Stored;
  prepared.set(key, new WeakRef(saved));
  return saved;
}

/** Return a whole first answer or a lossless page, with a tool call that replays the remaining retained evidence. */
export async function pageToolAnswer<T extends object>(
  tool: string,
  args: Record<string, unknown>,
  produce: () => Promise<T> | T,
  {
    identity,
    cache = {},
    containerArrays = [],
    repeatPaths = [],
  }: ToolAnswerOptions = {}
): Promise<ToolAnswerPage<T>> {
  const requestedTokens =
    args.tokens === undefined ? DEFAULT_QUERY_TOKENS : args.tokens;
  const tokens = requestedTokens as number;
  if (
    typeof requestedTokens !== 'number' ||
    !Number.isSafeInteger(tokens) ||
    tokens < 1
  )
    throw new PageError('tokens needs a positive safe integer');
  if (
    args.cursor !== undefined &&
    (typeof args.cursor !== 'string' || !args.cursor)
  )
    throw new PageError('invalid tool cursor; use next.arguments unchanged');
  const { tokens: _tokens, cursor: _cursor, ...baseArgs } = args;
  const request = cacheKey({
    tool,
    args: baseArgs,
    tokens,
    containerArrays,
    repeatPaths,
  });
  const source = cacheKey(identity ?? null);
  let receipt = '',
    from = 0,
    saved: Stored;
  if (typeof args.cursor === 'string') {
    const match = /^([a-f0-9]{32}):([1-9]\d*)$/.exec(args.cursor);
    if (!match || !Number.isSafeInteger(Number(match[2])))
      throw new PageError('invalid tool cursor; use next.arguments unchanged');
    receipt = match[1];
    from = Number(match[2]);
    saved = load(receipt, cache);
    if (saved.request !== request)
      throw new PageError(
        'tool cursor belongs to another request, scope or token budget; use next.arguments unchanged'
      );
    if (saved.identity !== source)
      throw new PageError(
        'stale tool cursor: source identity changed; restart the original request'
      );
  } else {
    const full = await produce();
    if (!record(full))
      throw new PageError('a paged tool answer must be an object');
    if (args.tokens === undefined && estimatedTokens(full) <= tokens)
      return full;
    receipt = randomBytes(16).toString('hex');
    const units: Unit[] = [];
    const base = skeleton(
      full,
      units,
      new Set(containerArrays),
      new Set(repeatPaths)
    ) as Record<string, unknown>;
    saved = {
      version: 2,
      request,
      identity: source,
      base,
      units,
      digest: cacheKey({ base, units }),
    };
  }
  const { base, units } = saved;
  if (args.cursor !== undefined && from >= units.length)
    throw new PageError(
      'tool cursor is past the retained evidence; restart the original request'
    );

  function render(end: number): ToolAnswerPage<T> {
    const page = structuredClone(base);
    for (let i = from; i < end; i++) {
      const unit = units[i],
        key = unit.path.at(-1)!;
      const owner = unit.path
        .slice(0, -1)
        .reduce<unknown>(
          (parent, name) => (parent as Record<string, unknown>)[name],
          page
        ) as Record<string, unknown>;
      if (unit.text) owner[key] = String(owner[key]) + unit.value;
      else (owner[key] as unknown[]).push(structuredClone(unit.value));
    }
    const more = end < units.length;
    if (more)
      page.next = {
        tool,
        arguments: { ...baseArgs, tokens, cursor: `${receipt}:${end}` },
      } satisfies ToolContinuation;
    page.pagination = {
      budget: tokens,
      tokens: 0,
      from,
      shown: end - from,
      total: units.length,
      hasMore: more,
      retained: true,
    } satisfies ToolPagination;
    return accountPage(page) as unknown as ToolAnswerPage<T>;
  }
  let low = Math.min(from + 1, units.length);
  let page = render(low);
  if (estimatedTokens(page) <= tokens) {
    let width = 1;
    while (low < units.length) {
      width *= 2;
      const end = Math.min(from + width, units.length);
      const candidate = render(end);
      if (estimatedTokens(candidate) <= tokens) {
        low = end;
        page = candidate;
        continue;
      }
      let high = end - 1;
      while (low < high) {
        const middle = Math.ceil((low + high) / 2),
          probe = render(middle);
        if (estimatedTokens(probe) <= tokens) {
          low = middle;
          page = probe;
        } else high = middle - 1;
      }
      break;
    }
  }
  if (args.cursor === undefined && page.next) {
    putDerived(NAMESPACE, { receipt }, saved, cache);
    const read = load(receipt, cache);
    if (read.digest !== saved.digest || read.request !== request)
      throw new PageError(
        'tool answer could not be retained faithfully; no continuation was issued'
      );
  }
  return page;
}
