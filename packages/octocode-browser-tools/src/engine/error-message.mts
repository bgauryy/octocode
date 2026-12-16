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
 * The error of a call that failed because its CDP connection closed at `closedAt` (epoch ms):
 * `written` false when the connection was already closed and did not write it (also `notSent`).
 */
export const closedError = (
  message: string,
  closedAt: number,
  written: boolean
) =>
  Object.assign(written ? new Error(message) : unsentError(message), {
    connectionClosed: closedAt,
  });

/**
 * When the CDP connection closed, for a call that failed because it did (see `closedError`), also
 * when another error wraps it as its `cause`; undefined for any other failure.
 */
export function closedAt(error: unknown): number | undefined {
  const seen = new Set<object>();
  for (let at = error; typeof at === 'object' && at !== null; ) {
    if (seen.has(at)) return undefined;
    seen.add(at);
    const { connectionClosed, cause } = at as {
      connectionClosed?: unknown;
      cause?: unknown;
    };
    if (typeof connectionClosed === 'number') return connectionClosed;
    at = cause;
  }
  return undefined;
}
