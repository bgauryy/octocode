import { closedError, errorMessage, unsentError } from './error-message.mjs';
import type {
  CdpEvaluateResult,
  CdpEventParams,
  CdpMethodReturns,
  Payload,
  TargetInfoPayload,
} from './cdp-types.mjs';

export type { Payload, TargetInfoPayload };
export type EventMeta = { sessionId?: string };
export type EventHandler<P = Payload> = (
  params: P,
  meta?: EventMeta
) => unknown;
export type WildcardHandler<P = Payload> = (
  method: string,
  params: P,
  meta?: EventMeta
) => unknown;
export type Handler = EventHandler;
type Pending = {
  resolve: (value: Payload) => void;
  reject: (error: Error) => void;
  timer: NodeJS.Timeout;
  sessionId?: string;
};
type WireError = { code?: unknown; message?: unknown };
type WireMessage = {
  id?: number;
  method?: string;
  sessionId?: string;
  params?: Payload;
  result?: Payload;
  error?: WireError;
};
/**
 * A call's options: `timeoutMs` how long the connection waits for its answer; `cleanup` marks a
 * call that undoes what a capture set up, which a bounded capture's session (captureSetup) still
 * writes after its bound, without waiting for its answer. The connection itself ignores `cleanup`.
 */
export type SendOptions = { timeoutMs?: number; cleanup?: boolean };
/** One CDP connection; every engine module that drives Chrome takes this as `cdp`. */
export type Session = {
  targetInfo: TargetInfoPayload;
  outputDir: string;
  send<V>(
    method: 'Runtime.evaluate' | 'Runtime.callFunctionOn',
    params?: object,
    sessionId?: string,
    options?: SendOptions
  ): Promise<CdpEvaluateResult<V>>;
  send<M extends keyof CdpMethodReturns>(
    method: M,
    params?: object,
    sessionId?: string,
    options?: SendOptions
  ): Promise<CdpMethodReturns[M]>;
  send<R extends Payload = Payload>(
    method: string,
    params?: object,
    sessionId?: string,
    options?: SendOptions
  ): Promise<R>;
  on(event: '*', handler: WildcardHandler): void;
  on<E extends keyof CdpEventParams>(
    event: E,
    handler: EventHandler<CdpEventParams[E]>
  ): void;
  on<P = Payload>(event: string, handler: EventHandler<P>): void;
  off(event: '*', handler: WildcardHandler): void;
  off<E extends keyof CdpEventParams>(
    event: E,
    handler: EventHandler<CdpEventParams[E]>
  ): void;
  off<P = Payload>(event: string, handler: EventHandler<P>): void;
  log(...args: unknown[]): void;
  close(): void;
};

/** A handler's result that rejects asynchronously: a promise or any value with a `catch` method. */
const isCatchable = (
  value: unknown
): value is { catch(reject: (error: unknown) => void): unknown } =>
  (typeof value === 'object' || typeof value === 'function') &&
  value !== null &&
  'catch' in value &&
  typeof value.catch === 'function';

export function connectCDP(
  url: string,
  {
    targetInfo = {},
    timeoutMs = 30000,
  }: { targetInfo?: TargetInfoPayload; timeoutMs?: number } = {}
) {
  return new Promise<Session>((resolve, reject) => {
    const socket = new WebSocket(url),
      pending = new Map<number, Pending>(),
      handlers = new Map<string, Set<EventHandler>>(),
      wildcardHandlers = new Set<WildcardHandler>();
    let nextId = 1,
      closed = false,
      opened = false,
      /** When the connection closed (or its socket failed): every call failing for that carries it. */
      closedAt: number | undefined,
      /** What closed it, as first seen (a socket error, an unexpected close, or close()). */
      closedBy: string | undefined;
    // A detached target never answers: fail its requests now instead of at their deadline.
    const drain = (reason: string, sessionId?: string) => {
      for (const [id, entry] of pending) {
        if (sessionId !== undefined && entry.sessionId !== sessionId) continue;
        clearTimeout(entry.timer);
        entry.reject(new Error(reason));
        pending.delete(id);
      }
    };
    /** The connection is gone: every call still unanswered fails, marked with when it closed. */
    const drainClosed = (reason: string) => {
      const at = (closedAt ??= Date.now());
      const cause = (closedBy ??= reason);
      for (const [id, entry] of pending) {
        clearTimeout(entry.timer);
        entry.reject(closedError(reason, at, true, cause));
        pending.delete(id);
      }
    };
    function makeSession(): Session {
      return {
        targetInfo,
        outputDir: '',
        send<R extends Payload = Payload>(
          method: string,
          params: object = {},
          sessionId?: string,
          options: SendOptions = {}
        ): Promise<R> {
          // A socket that failed is closing: a frame written now would never be answered.
          if (closed || closedAt !== undefined)
            return Promise.reject(
              closedError(
                'Session already closed',
                closedAt ?? Date.now(),
                false,
                closedBy
              )
            );
          const deadline = options.timeoutMs ?? timeoutMs;
          if (!Number.isSafeInteger(deadline) || deadline < 1)
            return Promise.reject(new Error('Invalid CDP request timeout'));
          return new Promise<Payload>((resolveRequest, rejectRequest) => {
            const id = nextId++,
              timer = setTimeout(() => {
                pending.delete(id);
                rejectRequest(
                  new Error(`CDP timeout (${deadline}ms) for: ${method}`)
                );
              }, deadline);
            pending.set(id, {
              resolve: resolveRequest,
              reject: rejectRequest,
              timer,
              sessionId,
            });
            try {
              socket.send(
                JSON.stringify({
                  id,
                  method,
                  params,
                  ...(sessionId ? { sessionId } : {}),
                })
              );
            } catch (error) {
              clearTimeout(timer);
              pending.delete(id);
              rejectRequest(unsentError(errorMessage(error), error));
            }
          }) as Promise<R>;
        },
        on(event: string, handler: EventHandler | WildcardHandler) {
          if (event === '*') {
            wildcardHandlers.add(handler as WildcardHandler);
            return;
          }
          if (!handlers.has(event)) handlers.set(event, new Set());
          handlers.get(event)!.add(handler as EventHandler);
        },
        off(event: string, handler: EventHandler | WildcardHandler) {
          if (event === '*') {
            wildcardHandlers.delete(handler as WildcardHandler);
            return;
          }
          handlers.get(event)?.delete(handler as EventHandler);
        },
        log(...args: unknown[]) {
          console.log('[BROWSER]', ...args);
        },
        close() {
          if (closed) return;
          closed = true;
          drainClosed('Session closed');
          handlers.clear();
          wildcardHandlers.clear();
          socket.close();
        },
      };
    }
    socket.onopen = () => {
      opened = true;
      resolve(makeSession());
    };
    socket.onmessage = event => {
      let message: WireMessage;
      try {
        const raw =
          typeof event.data === 'string'
            ? event.data
            : event.data instanceof ArrayBuffer
              ? Buffer.from(event.data).toString('utf8')
              : ArrayBuffer.isView(event.data)
                ? Buffer.from(
                    event.data.buffer,
                    event.data.byteOffset,
                    event.data.byteLength
                  ).toString('utf8')
                : typeof event.data === 'number' ||
                    typeof event.data === 'boolean'
                  ? String(event.data)
                  : '';
        message = JSON.parse(raw) as WireMessage;
      } catch {
        return;
      }
      const entry =
        message.id !== undefined ? pending.get(message.id) : undefined;
      if (entry && message.id !== undefined) {
        pending.delete(message.id);
        clearTimeout(entry.timer);
        if (message.error) {
          const code =
            typeof message.error.code === 'number' ||
            typeof message.error.code === 'string'
              ? String(message.error.code)
              : 'unknown';
          const text =
            typeof message.error.message === 'string'
              ? message.error.message
              : 'CDP error';
          entry.reject(
            Object.assign(new Error(`CDP error [${code}]: ${text}`), {
              protocolError: message.error,
            })
          );
        } else entry.resolve(message.result ?? {});
      } else if (message.method) {
        const method = message.method;
        const detached =
          typeof message.params?.sessionId === 'string'
            ? message.params.sessionId
            : undefined;
        if (method === 'Target.detachedFromTarget' && detached)
          drain(`Session ${detached} detached from its target`, detached);
        else if (method === 'Inspector.targetCrashed')
          drain(
            message.sessionId
              ? `Session ${message.sessionId} target crashed (Inspector.targetCrashed)`
              : 'Target renderer crashed (Inspector.targetCrashed)',
            message.sessionId
          );
        else if (method === 'Inspector.detached') {
          const reason =
            typeof message.params?.reason === 'string'
              ? message.params.reason
              : 'unknown';
          drain(`Inspector detached (${reason})`, message.sessionId);
        }
        const meta: EventMeta = message.sessionId
          ? { sessionId: message.sessionId }
          : {};
        const runSafe = (call: () => unknown) => {
          const failed = (error: unknown) => {
            console.error(
              `[CDP_HANDLER_ERROR] event=${method} ${errorMessage(error)}`
            );
            process.exitCode = 1;
          };
          try {
            const returned = call();
            if (isCatchable(returned)) returned.catch(failed);
          } catch (error) {
            failed(error);
          }
        };
        const eventParams = message.params ?? {};
        for (const handler of handlers.get(method) ?? [])
          runSafe(() => handler(eventParams, meta));
        for (const handler of wildcardHandlers)
          runSafe(() => handler(method, eventParams, meta));
      }
    };
    socket.onerror = event => {
      const detail =
        'message' in event && typeof event.message === 'string'
          ? event.message
          : '';
      const message = detail ? `WebSocket error: ${detail}` : 'WebSocket error';
      drainClosed(message);
      if (!opened) reject(new Error(message));
    };
    socket.onclose = () => {
      closed = true;
      drainClosed('WebSocket closed unexpectedly');
      handlers.clear();
      wildcardHandlers.clear();
      if (!opened) reject(new Error('WebSocket closed before opening'));
    };
  });
}
