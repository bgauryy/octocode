// Node acquisition adapter. Browser/pure queries keep their active computation without importing filesystem code.
import { getDerived, putDerived, type DerivedOptions } from './graph-cache.ts';
import { sha256 } from './paging/hash.ts';
import { installQueryReplay } from './query-replay.ts';
import type { QueryData } from './query-api.ts';

export function attachDiskQueryReplay(
  D: QueryData,
  dependency?: (tokens: string[]) => string,
  options: DerivedOptions = {}
) {
  installQueryReplay(D, {
    read: key => getDerived('query-replay-v1', { key }, options),
    write: (key, value) => {
      // A fresh question still computes. Avoid recompressing and replacing the
      // receipt if its actual contents (including evidence) already agree.
      const saved = getDerived('query-replay-v1', { key }, options);
      if (
        saved &&
        typeof saved === 'object' &&
        'key' in saved &&
        saved.key === key &&
        'digest' in saved &&
        saved.digest === value.digest &&
        'full' in saved &&
        sha256(JSON.stringify(saved.full)) === value.digest
      )
        return;
      putDerived('query-replay-v1', { key }, value, options);
    },
    dependency,
  });
  return D;
}
