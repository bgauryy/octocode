import type { Handler, Session } from '../cdp-connection.mjs';
import { errorMessage } from '../error-message.mjs';

/** Own only this capture's callbacks, including a registration that throws after attaching. */
export function captureSubscriptions(cdp: Pick<Session, 'on' | 'off'>) {
  const listeners = new Map<string, Map<Handler, Handler>>();
  return {
    on(event: string, handler: Handler) {
      let group = listeners.get(event);
      if (group?.has(handler)) return;
      if (!group) listeners.set(event, (group = new Map()));
      const wrapped: Handler = (params, meta) => handler(params, meta);
      group.set(handler, wrapped);
      cdp.on(event, wrapped);
    },
    dispose() {
      for (const [event, group] of listeners)
        for (const handler of group.values()) {
          try {
            cdp.off(event, handler);
          } catch (error) {
            // Continue releasing other callbacks and preserve any original capture failure.
            process.stdout.write(
              `[FINDING] CAPTURE_LISTENER_CLEANUP_FAILED ${event} ${errorMessage(error)}\n`
            );
          }
        }
      listeners.clear();
    },
  };
}
