/**
 * The record a Network event belongs to when one capture listens on several sessions.
 *
 * Chrome request ids are unique across the browser, and one request's events can arrive on
 * different sessions of a capture: a dedicated worker's script is announced on the page and
 * answered and finished on the worker, an out-of-process iframe's document is announced and
 * answered on the parent and finished on the frame. An event belongs to the request its own
 * session announced under that id, else to the one request another session announced under it;
 * two sessions that each announce an id keep two records.
 */
export function requestSessions() {
  const announcers = new Map<string, Set<string | null>>();
  const key = (sessionId: string | null, requestId: string) =>
    JSON.stringify([sessionId, requestId]);
  return {
    /** `Network.requestWillBeSent`: the key of the request this session announces. */
    announce(requestId: string, sessionId?: string) {
      const session = sessionId || null;
      let sessions = announcers.get(requestId);
      if (!sessions) announcers.set(requestId, (sessions = new Set()));
      sessions.add(session);
      return key(session, requestId);
    },
    /** Any later event: its own session's request, else the one request another session announced. */
    keyOf(requestId: string, sessionId?: string) {
      const session = sessionId || null;
      const sessions = announcers.get(requestId);
      if (sessions?.size === 1 && !sessions.has(session))
        return key([...sessions][0], requestId);
      return key(session, requestId);
    },
  };
}
