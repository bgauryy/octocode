import type {
  EventHandler,
  Handler,
  Payload,
  Session,
  WildcardHandler,
} from '../cdp-connection.mjs';
import type { CdpEventParams } from '../cdp-types.mjs';
import { errorMessage } from '../error-message.mjs';

export type CaptureSubscriptions = {
  on(event: '*', handler: WildcardHandler): void;
  on<E extends keyof CdpEventParams>(
    event: E,
    handler: EventHandler<CdpEventParams[E]>
  ): void;
  on<P = Payload>(event: string, handler: EventHandler<P>): void;
  dispose(): void;
};

/** Own only this capture's callbacks, including a registration that throws after attaching. */
export function captureSubscriptions(
  cdp: Pick<Session, 'on' | 'off'>
): CaptureSubscriptions {
  const listeners = new Map<string, Map<unknown, Handler | WildcardHandler>>();
  return {
    on(event: string, handler: EventHandler | WildcardHandler) {
      let group = listeners.get(event);
      if (group?.has(handler)) return;
      if (!group) listeners.set(event, (group = new Map()));
      if (event === '*') {
        const wild = handler as WildcardHandler;
        const wrappedWild: WildcardHandler = (method, params, meta) =>
          wild(method, params, meta);
        group.set(handler, wrappedWild);
        cdp.on('*', wrappedWild);
        return;
      }
      const typed = handler as EventHandler;
      const wrapped: Handler = (params, meta) => typed(params, meta);
      group.set(handler, wrapped);
      cdp.on(event, wrapped);
    },
    dispose() {
      for (const [event, group] of listeners)
        for (const handler of group.values()) {
          try {
            if (event === '*') cdp.off('*', handler as WildcardHandler);
            else cdp.off(event, handler as Handler);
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
