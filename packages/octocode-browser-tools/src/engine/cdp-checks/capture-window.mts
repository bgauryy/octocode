/**
 * Chrome keeps a page's console calls, uncaught exceptions and browser log entries, and replays
 * them when a session enables Runtime or Log, each stamped with the time it happened. A capture on
 * a reused tab therefore first receives what earlier loads and actions logged. A capture keeps
 * those entries as evidence, marked `beforeWindow`, and counts only the ones stamped at or after
 * the moment its window began. Chrome and this process read the same machine clock.
 */

const stampOf = (value: unknown): unknown =>
  typeof value === 'object' && value !== null
    ? (value as { timestamp?: unknown }).timestamp
    : undefined;

/**
 * When Chrome says a Runtime.consoleAPICalled, Runtime.exceptionThrown or Log.entryAdded entry
 * happened, in epoch milliseconds; undefined when the event carries no stamp.
 */
export function entryTime(params: unknown): number | undefined {
  const entry =
    typeof params === 'object' && params !== null
      ? (params as { entry?: unknown }).entry
      : undefined;
  const stamp = stampOf(entry) ?? stampOf(params);
  return typeof stamp === 'number' && Number.isFinite(stamp)
    ? stamp
    : undefined;
}

/** True when the entry is stamped before `startedAt` (Date.now() when the window began). */
export function beforeWindow(startedAt: number, params: unknown): boolean {
  const at = entryTime(params);
  return at !== undefined && at < startedAt;
}
