// WebDriver BiDi message layer: JSON commands with ids, replies matched by id, events by method.
// The socket is injected so the layer runs against a fake in unit tests.

export type BidiSocket = {
  send(data: string): void;
  close(): void;
  addEventListener(
    type: 'message',
    fn: (event: { data: unknown }) => void
  ): void;
  addEventListener(type: 'close' | 'error', fn: () => void): void;
};

export type BidiEvent = { method: string; params: Record<string, unknown> };
type Pending = {
  method: string;
  resolve: (value: Record<string, unknown>) => void;
  reject: (error: Error) => void;
  timer: NodeJS.Timeout;
};

/** A BiDi error reply: the protocol error code and message. */
export class BidiError extends Error {
  constructor(
    readonly code: string,
    message: string,
    readonly method: string
  ) {
    super(`${method} failed (${code}): ${message}`);
    this.name = 'BidiError';
  }
}

/** One decoded server message: a reply to a command, or an event. */
export type BidiMessage =
  | { kind: 'success'; id: number; result: Record<string, unknown> }
  | { kind: 'error'; id: number; code: string; message: string }
  | { kind: 'event'; event: BidiEvent };

export function decodeMessage(text: string): BidiMessage | undefined {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return undefined;
  }
  if (typeof value !== 'object' || value === null) return undefined;
  const row = value as Record<string, unknown>;
  if (row.type === 'success' && typeof row.id === 'number')
    return {
      kind: 'success',
      id: row.id,
      result: (row.result as Record<string, unknown>) ?? {},
    };
  if (row.type === 'error' && typeof row.id === 'number')
    return {
      kind: 'error',
      id: row.id,
      code: typeof row.error === 'string' ? row.error : 'unknown error',
      message: typeof row.message === 'string' ? row.message : '',
    };
  if (row.type === 'event' && typeof row.method === 'string')
    return {
      kind: 'event',
      event: {
        method: row.method,
        params: (row.params as Record<string, unknown>) ?? {},
      },
    };
  return undefined;
}

export class BidiClient {
  private nextId = 0;
  private readonly pending = new Map<number, Pending>();
  private readonly handlers = new Map<string, Set<(e: BidiEvent) => void>>();
  private closed = false;

  constructor(readonly socket: BidiSocket) {
    socket.addEventListener('message', event => {
      const message = decodeMessage(String(event.data));
      if (!message) return;
      if (message.kind === 'event') {
        for (const fn of this.handlers.get(message.event.method) ?? [])
          fn(message.event);
        return;
      }
      const entry = this.pending.get(message.id);
      if (!entry) return;
      this.pending.delete(message.id);
      clearTimeout(entry.timer);
      if (message.kind === 'success') entry.resolve(message.result);
      else
        entry.reject(
          new BidiError(message.code, message.message, entry.method)
        );
    });
    const onEnd = () => this.failAll('Firefox connection closed');
    socket.addEventListener('close', onEnd);
    socket.addEventListener('error', onEnd);
  }

  private failAll(reason: string) {
    this.closed = true;
    for (const [id, entry] of this.pending) {
      clearTimeout(entry.timer);
      entry.reject(new Error(`${entry.method}: ${reason}`));
      this.pending.delete(id);
    }
  }

  /** Sends one command; rejects on a BiDi error reply, a closed socket or after timeoutMs. */
  send(
    method: string,
    params: Record<string, unknown> = {},
    timeoutMs = 30000
  ): Promise<Record<string, unknown>> {
    if (this.closed)
      return Promise.reject(new Error(`${method}: Firefox connection closed`));
    const id = ++this.nextId;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`${method} timed out after ${timeoutMs} ms`));
      }, timeoutMs);
      this.pending.set(id, { method, resolve, reject, timer });
      this.socket.send(JSON.stringify({ id, method, params }));
    });
  }

  on(method: string, fn: (event: BidiEvent) => void): () => void {
    const set = this.handlers.get(method) ?? new Set();
    set.add(fn);
    this.handlers.set(method, set);
    return () => set.delete(fn);
  }

  close() {
    this.failAll('Firefox connection closed');
    try {
      this.socket.close();
    } catch {
      // Already closed.
    }
  }
}

/** Opens a socket and resolves a client once it is open. */
export function connectBidi(
  url: string,
  timeoutMs = 10000
): Promise<BidiClient> {
  return new Promise((resolve, reject) => {
    const socket = new WebSocket(url);
    const timer = setTimeout(() => {
      socket.close();
      reject(
        new Error(`Firefox did not accept a connection within ${timeoutMs} ms`)
      );
    }, timeoutMs);
    socket.addEventListener('open', () => {
      clearTimeout(timer);
      resolve(new BidiClient(socket));
    });
    socket.addEventListener('error', () => {
      clearTimeout(timer);
      reject(new Error('Firefox connection failed'));
    });
  });
}
