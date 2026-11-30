// Match navigation milestones to the document Page.navigate returned. Events can arrive
// before its response, so retain their identities until the expected loader is known.
import type { Handler, Payload, Session } from './cdp-connection.mjs';

type DocumentIdentity = { frameId: string; loaderId: string };

export function navigationEvents(
  cdp: Pick<Session, 'on' | 'off'>,
  milestone: 'commit' | 'load'
) {
  const event =
    milestone === 'commit' ? 'Page.frameNavigated' : 'Page.lifecycleEvent';
  const seen = new Map<string, DocumentIdentity>();
  const { promise, resolve } = Promise.withResolvers<boolean>();
  let matches: ((document: DocumentIdentity) => boolean) | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const identity = (frameId: string, loaderId: string) =>
    JSON.stringify([frameId, loaderId]);
  const handler: Handler = (payload: {
    name?: unknown;
    frame?: { id?: string; loaderId?: string };
    frameId?: string;
    loaderId?: string;
  }) => {
    if (milestone === 'load' && payload.name !== 'load') return;
    const frameId = payload.frame?.id ?? payload.frameId;
    const loaderId = payload.frame?.loaderId ?? payload.loaderId;
    if (!frameId || !loaderId) return;
    const key = identity(frameId, loaderId);
    const document = { frameId, loaderId };
    if (matches === undefined) seen.set(key, document);
    else if (matches(document)) resolve(true);
  };
  cdp.on(event, handler);
  async function waitFor(
    predicate: (document: DocumentIdentity) => boolean,
    timeoutMs: number | null
  ) {
    matches = predicate;
    if ([...seen.values()].some(matches)) return true;
    seen.clear();
    if (timeoutMs !== null && timeoutMs <= 0) return false;
    if (timeoutMs !== null) timer = setTimeout(() => resolve(false), timeoutMs);
    try {
      return await promise;
    } finally {
      clearTimeout(timer);
    }
  }
  return {
    // null delegates the deadline to the caller's capture lifecycle/cancellation.
    async wait(
      navigation: Payload,
      timeoutMs: number | null
    ): Promise<boolean> {
      // CDP omits loaderId for a same-document navigation: it has no new load event.
      if (!navigation.loaderId) return true;
      return waitFor(
        document =>
          document.frameId === navigation.frameId &&
          document.loaderId === navigation.loaderId,
        timeoutMs
      );
    },
    // Page.reload has no returned loaderId: wait for the same frame's new document.
    waitForReload(previous: DocumentIdentity, timeoutMs: number | null) {
      return waitFor(
        document =>
          document.frameId === previous.frameId &&
          document.loaderId !== previous.loaderId,
        timeoutMs
      );
    },
    dispose() {
      clearTimeout(timer);
      cdp.off(event, handler);
    },
  };
}
