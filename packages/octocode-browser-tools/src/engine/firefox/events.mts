// Event buffering for one Firefox run: subscribes to the BiDi log, network and prompt events of one tab,
// keeps what arrives and unsubscribes again, so a run leaves no subscription behind.
import type { BidiClient, BidiEvent } from './bidi.mjs';

export const OBSERVED_EVENTS = [
  'log.entryAdded',
  'network.beforeRequestSent',
  'network.responseCompleted',
  'network.fetchError',
  'browsingContext.userPromptOpened',
] as const;

export type HeaderRow = { name: string; value: string };
export type NetRecord = {
  id: string;
  url: string;
  method: string;
  startedMs: number;
  endedMs?: number;
  requestHeaders: HeaderRow[];
  status?: number;
  statusText?: string;
  protocol?: string;
  mimeType?: string;
  responseHeaders: HeaderRow[];
  bodySize?: number;
  headersSize?: number;
  fromCache?: boolean;
  error?: string;
};
export type LogRecord = {
  type: string;
  level: string;
  text: string;
  timestamp: number;
  url?: string;
  line?: number;
};
export type PromptRecord = {
  type: string;
  message: string;
  defaultValue?: string;
  timestamp: number;
  handled?: boolean;
};

type Record_ = Record<string, unknown>;
const obj = (value: unknown): Record_ =>
  typeof value === 'object' && value !== null ? (value as Record_) : {};
const num = (value: unknown, fallback = 0) =>
  typeof value === 'number' && Number.isFinite(value) ? value : fallback;
const str = (value: unknown, fallback = '') =>
  typeof value === 'string' ? value : fallback;

/** BiDi header rows ({name, value: {type, value}}) as plain strings. */
export function headerRows(raw: unknown): HeaderRow[] {
  if (!Array.isArray(raw)) return [];
  return raw.map(row => {
    const header = obj(row);
    const value = obj(header.value);
    const text = str(value.value);
    return {
      name: str(header.name),
      value:
        value.type === 'base64' ? Buffer.from(text, 'base64').toString() : text,
    };
  });
}

/** Records every observed event of one run; `sink` receives prompt events as they arrive. */
export class EventLog {
  readonly requests = new Map<string, NetRecord>();
  readonly logs: LogRecord[] = [];
  readonly prompts: PromptRecord[] = [];
  private readonly offs: (() => void)[] = [];
  private subscription: string | undefined;
  onPrompt: ((event: Record_) => void) | undefined;

  private constructor(
    private readonly client: BidiClient,
    private readonly context: string
  ) {}

  /** Subscribes to the events of `context`; stop() releases it. */
  static async start(
    client: BidiClient,
    context: string,
    events: readonly string[] = OBSERVED_EVENTS
  ): Promise<EventLog> {
    const log = new EventLog(client, context);
    for (const method of events)
      log.offs.push(client.on(method, event => log.record(event)));
    try {
      const reply = await client.send('session.subscribe', {
        events: [...events],
        contexts: [context],
      });
      log.subscription =
        typeof reply.subscription === 'string' ? reply.subscription : undefined;
    } catch (error) {
      log.release();
      throw error;
    }
    return log;
  }

  private release() {
    for (const off of this.offs.splice(0)) off();
  }

  /** Drops handlers and the subscription; safe to call twice and after the connection closed. */
  async stop() {
    this.release();
    const subscription = this.subscription;
    this.subscription = undefined;
    if (subscription)
      await this.client
        .send('session.unsubscribe', { subscriptions: [subscription] }, 5000)
        .catch(() => undefined);
  }

  private record(event: BidiEvent) {
    const p = event.params;
    switch (event.method) {
      case 'log.entryAdded': {
        const frame = obj(
          Array.isArray(obj(p.stackTrace).callFrames)
            ? (obj(p.stackTrace).callFrames as unknown[])[0]
            : undefined
        );
        this.logs.push({
          type: str(p.type),
          level: str(p.level),
          text: str(p.text),
          timestamp: num(p.timestamp, Date.now()),
          ...(frame.url ? { url: str(frame.url) } : {}),
          ...(frame.lineNumber !== undefined
            ? { line: num(frame.lineNumber) }
            : {}),
        });
        return;
      }
      case 'network.beforeRequestSent': {
        if (p.context !== undefined && p.context !== this.context) return;
        const request = obj(p.request);
        const id = str(request.request);
        // A redirect reuses the request id: the earlier hop is closed by its own response event.
        this.requests.set(`${id}#${num(p.redirectCount)}`, {
          id,
          url: str(request.url),
          method: str(request.method, 'GET'),
          startedMs: num(p.timestamp, Date.now()),
          requestHeaders: headerRows(request.headers),
          responseHeaders: [],
        });
        return;
      }
      case 'network.responseCompleted': {
        const request = obj(p.request);
        const response = obj(p.response);
        const row = this.requests.get(
          `${str(request.request)}#${num(p.redirectCount)}`
        );
        if (!row) return;
        row.endedMs = num(p.timestamp, Date.now());
        row.status = num(response.status);
        row.statusText = str(response.statusText);
        row.protocol = str(response.protocol);
        row.mimeType = str(response.mimeType);
        row.responseHeaders = headerRows(response.headers);
        row.bodySize = num(response.bodySize, -1);
        row.headersSize = num(response.headersSize, -1);
        row.fromCache = response.fromCache === true;
        return;
      }
      case 'network.fetchError': {
        const request = obj(p.request);
        const row = this.requests.get(
          `${str(request.request)}#${num(p.redirectCount)}`
        );
        if (!row) return;
        row.endedMs = num(p.timestamp, Date.now());
        row.error = str(p.errorText, 'fetch error');
        return;
      }
      case 'browsingContext.userPromptOpened': {
        if (p.context !== this.context) return;
        this.prompts.push({
          type: str(p.type),
          message: str(p.message),
          ...(p.defaultValue !== undefined
            ? { defaultValue: str(p.defaultValue) }
            : {}),
          timestamp: Date.now(),
        });
        this.onPrompt?.(p);
      }
    }
  }

  /** Every finished or failed request in start order. */
  network(): NetRecord[] {
    return [...this.requests.values()].sort(
      (a, b) => a.startedMs - b.startedMs
    );
  }
}
