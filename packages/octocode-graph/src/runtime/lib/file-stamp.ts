import type { BigIntStats } from 'node:fs';

// Include ctime: restoring an mtime cannot restore the identity of edited
// evidence. Saved exports and search sidecars must agree on this check.
export const fileStamp = (s: BigIntStats) =>
  [s.dev, s.ino, s.mtimeNs, s.ctimeNs, s.size].join(':');
