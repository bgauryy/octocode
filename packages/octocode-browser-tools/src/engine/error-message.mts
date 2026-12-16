/** The message of a thrown value: an Error's message, otherwise the value as a string. */
export function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/**
 * The error of a call a CDP connection did not write (it was closed, or the socket refused the
 * frame): Chrome never received it. Any other failure of a call is of one that was written.
 */
export const unsentError = (message: string, cause?: unknown) =>
  Object.assign(new Error(message, cause === undefined ? {} : { cause }), {
    notSent: true as const,
  });

/** True for the failure of a call the connection did not write (see `unsentError`). */
export const notSent = (error: unknown) =>
  typeof error === 'object' &&
  error !== null &&
  (error as { notSent?: unknown }).notSent === true;

/**
 * The error of a call that failed because its CDP connection closed `at` (epoch ms):
 * `written` false when the connection was already closed and did not write it (also `notSent`).
 * `cause` is what closed the connection, as its first failed call saw it (default `message`): a
 * call issued after the close still names it, not only that the session was closed.
 */
export const closedError = (
  message: string,
  at: number,
  written: boolean,
  cause = message
) =>
  Object.assign(written ? new Error(message) : unsentError(message), {
    connectionClosed: at,
    closedBy: cause,
  });

/** The first failure in `error`'s cause chain (itself included) that carries `key`. */
function carrier(error: unknown, key: 'connectionClosed') {
  const seen = new Set<object>();
  for (let at = error; typeof at === 'object' && at !== null;) {
    if (seen.has(at)) return undefined;
    seen.add(at);
    if (typeof (at as Record<string, unknown>)[key] === 'number')
      return at as { connectionClosed: number; closedBy?: unknown };
    at = (at as { cause?: unknown }).cause;
  }
  return undefined;
}

/**
 * When the CDP connection closed, for a call that failed because it did (see `closedError`), also
 * when another error wraps it as its `cause`; undefined for any other failure.
 */
export const closedAt = (error: unknown): number | undefined =>
  carrier(error, 'connectionClosed')?.connectionClosed;

/**
 * What closed the connection, for a call that failed because it did: the first cause the
 * connection saw, else that call's own message; undefined for any other failure.
 */
export function closedCause(error: unknown): string | undefined {
  const closed = carrier(error, 'connectionClosed');
  if (!closed) return undefined;
  return typeof closed.closedBy === 'string'
    ? closed.closedBy
    : errorMessage(closed);
}
