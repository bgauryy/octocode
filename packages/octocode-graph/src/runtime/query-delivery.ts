// Pure delivery state is nonenumerable and never serialized. Node adapters use mapDelivery to add freshness or
// provider evidence to the complete answer before paging it again; browser callers use the same pager directly.
import { PageError, pageResult, type PageRequest } from './paging/index.ts';
import type { QueryData, QueryResult } from './query-api.ts';

export const DELIVERY = Symbol('query-delivery');
export interface Delivery {
  graph: QueryData;
  request: PageRequest;
  tokens: string[];
  full: QueryResult;
}
export type Delivered = QueryResult & { [DELIVERY]?: Delivery };

function tagged(result: QueryResult, delivery: Delivery): Delivered {
  return Object.defineProperty(
    Object.isExtensible(result) ? result : { ...result },
    DELIVERY,
    {
      value: delivery,
      configurable: true,
    }
  );
}

export function deliver(
  full: QueryResult,
  context: Omit<Delivery, 'full'>
): Delivered {
  const delivery = { ...context, full };
  try {
    return tagged(
      pageResult(full, context.graph, context.request, context.tokens),
      delivery
    );
  } catch (error) {
    if (!(error instanceof PageError)) throw error;
    return tagged(
      {
        ok: false,
        op: full.op,
        text: full.text,
        scope: full.scope,
        rows: [],
        nodes: [],
        edges: [],
        error: error.message,
        summary: error.message,
      },
      delivery
    );
  }
}

export function mapDelivery(
  result: QueryResult,
  map: (full: QueryResult) => QueryResult
): Delivered {
  const context = (result as Delivered)[DELIVERY];
  return context ? deliver(map(context.full), context) : map(result);
}
