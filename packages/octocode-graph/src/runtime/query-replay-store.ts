// Node acquisition adapter. Browser/pure queries keep their active computation without importing filesystem code.
import { getDerived, putDerived, type DerivedOptions } from './graph-cache.ts';
import { installQueryReplay } from './query-replay.ts';
import type { QueryData } from './query-api.ts';

export function attachDiskQueryReplay(
  D: QueryData,
  dependency?: (tokens: string[]) => string,
  options: DerivedOptions = {}
) {
  installQueryReplay(D, {
    read: key => getDerived('query-replay-v1', { key }, options),
    write: (key, value) =>
      putDerived('query-replay-v1', { key }, value, options),
    dependency,
  });
  return D;
}
