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

/** The first failure in `error`'s cause chain (itself included) that `marks` holds for. */
function carrier(
  error: unknown,
  marks: (failure: Record<string, unknown>) => boolean
) {
  const seen = new Set<object>();
  for (let at = error; typeof at === 'object' && at !== null;) {
    if (seen.has(at)) return undefined;
    seen.add(at);
    if (marks(at as Record<string, unknown>))
      return at as Record<string, unknown>;
    at = (at as { cause?: unknown }).cause;
  }
  return undefined;
}
const closedMark = (failure: Record<string, unknown>) =>
  typeof failure.connectionClosed === 'number';

/**
 * When the CDP connection closed, for a call that failed because it did (see `closedError`), also
 * when another error wraps it as its `cause`; undefined for any other failure.
 */
export const closedAt = (error: unknown): number | undefined =>
  carrier(error, closedMark)?.connectionClosed as number | undefined;

/**
 * What closed the connection, for a call that failed because it did: the first cause the
 * connection saw, else that call's own message; undefined for any other failure.
 */
export function closedCause(error: unknown): string | undefined {
  const closed = carrier(error, closedMark);
  if (!closed) return undefined;
  return typeof closed.closedBy === 'string'
    ? closed.closedBy
    : errorMessage(closed);
}

/**
 * The failure of a call a capture's session ended at its bound: not sent (the bound was spent
 * before it, named among the capture's unanswered calls), or not answered by then. A caller treats
 * it like a closure: the capture already accounts for it, so it is no error of the run's own.
 */
export const boundError = (message: string, cause?: unknown) =>
  Object.assign(
    cause === undefined ? unsentError(message) : new Error(message, { cause }),
    { captureBound: true as const }
  );

/** True when a capture's bound ended the call (see `boundError`), also when another error wraps it. */
export const endedByBound = (error: unknown) =>
  carrier(error, failure => failure.captureBound === true) !== undefined;

/** True when a capture already accounts for `error`: its bound ended the call, or the connection closed. */
export const capturedFailure = (error: unknown) =>
  closedAt(error) !== undefined || endedByBound(error);
