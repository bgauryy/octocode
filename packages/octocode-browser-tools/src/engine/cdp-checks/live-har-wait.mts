import type { Payload, SendOptions, Session } from '../cdp-connection.mjs';
import {
  boundError,
  closedError,
  errorMessage,
  notSent,
} from '../error-message.mjs';
import type {
  Bound,
  ConnectionClosed,
  SharedWorkerGap,
  UnansweredCall,
  UnobservedSource,
  observeTargetEvents,
} from '../target-events.mjs';
import {
  boundSpentCall,
  boundWait,
  noteClosed,
  passed,
  unansweredCall,
  within,
} from '../target-events.mjs';
import { safeUrl, type summarize } from './live-har-format.mjs';

type Observation = Awaited<ReturnType<typeof observeTargetEvents>>;
/** A capture phase: its setup, its window, or its stop (worker audits, bodies, cleanup). */
export type CapturePhase = 'setup' | 'window' | 'stop';
/**
 * The CDP connection closed during the capture: in `phase`, `afterMs` after it began. What it
 * captured before is kept; the calls that failed for it are not listed one by one.
 */
export type CaptureClosed = {
  phase: CapturePhase;
  afterMs: number;
  reason: string;
};
/** The related sources a capture could not hold in full (read before its observation stops). */
export type SourceGaps = {
  sharedWorkersNotCaptured: SharedWorkerGap[];
  unobserved: UnobservedSource[];
};
/** A capture's gaps as its reply states them (see `captureSetup().gaps`). */
export type CaptureGaps = SourceGaps & {
  /** Setup and cleanup calls whose answers the capture does not have at its bound. */
  unanswered: UnansweredCall[];
  connectionClosed?: CaptureClosed;
};

/** No source gap yet: the value a capture holds before it can read them. */
export const noGaps = (): SourceGaps => ({
  sharedWorkersNotCaptured: [],
  unobserved: [],
});

/**
 * The bound a standalone capture recipe keeps on Chrome's answers beyond its window (setup before
 * it; worker audits, bodies and cleanup after it) when the caller gives none: the same default as
 * dev-check's DEV_TIMEOUT_MS ceiling.
 */
export const CAPTURE_BOUND_MS = 30000;

/** The positive whole-number bound in env `name`, else CAPTURE_BOUND_MS; anything else throws. */
export function captureBound(name: string, env = process.env) {
  const raw = env[name];
  if (raw === undefined || raw === '') return CAPTURE_BOUND_MS;
  const value = Number(raw);
  if (!Number.isSafeInteger(value) || value < 1)
    throw new Error(`${name} must be a positive whole number of ms`);
  return value;
}

/**
 * When the run a capture belongs to began (epoch ms): its bound counts from there. The runner
 * stamps the session it hands a recipe (`runStartedAt`) before its own work on the tab (the new
 * tab's readiness check and navigation), which waits no later than the same bound: one bound, the
 * caller's, for the whole run. A session the runner did not stamp starts the bound now.
 */
export function runStart(cdp: object) {
  const at = (cdp as RunStamp).runStartedAt;
  return typeof at === 'number' ? at : Date.now();
}

/** What the runner stamps on the session it hands a recipe (see runStart, spentBeforeCapture). */
type RunStamp = { runStartedAt?: unknown; runSpentBy?: unknown };

/**
 * What spent the run's bound before the capture began, when the runner's own work on the tab (the
 * readiness check, the navigation) had no answer by it; undefined otherwise.
 */
export function spentBeforeCapture(cdp: object) {
  const by = (cdp as RunStamp).runSpentBy;
  return typeof by === 'string' ? by : undefined;
}

/**
 * Records on the runner's session that its own call `method` (sent for `purpose`) had no answer by
 * the run's bound: the capture's rows then name it as what spent the bound. The first one is kept.
 */
export function noteSpentBeforeCapture(
  cdp: object,
  method: string,
  purpose: string
) {
  const stamp = cdp as RunStamp;
  stamp.runSpentBy ??= `an unanswered ${method} (${purpose})`;
}

/**
 * The bound (ms) a recipe module declares for its whole run (`export function bound()`: its
 * *_TIMEOUT_MS), else undefined. A setting the bound rejects is the recipe's to report when it runs.
 */
export function recipeBound(recipe: { bound?: unknown }): number | undefined {
  if (typeof recipe.bound !== 'function') return undefined;
  try {
    const ms: unknown = recipe.bound();
    return typeof ms === 'number' && Number.isSafeInteger(ms) && ms > 0
      ? ms
      : undefined;
  } catch {
    return undefined;
  }
}

/** Milliseconds left until `deadline` (at least 1, the smallest CDP call timeout). */
export const left = (deadline: number) => Math.max(1, deadline - Date.now());

/**
 * Sends one call and waits for Chrome's answer no later than `deadline` (epoch ms; none: until it
 * answers): the answer, or `{ answered: false, waitedMs }` when none came by then, `waitedMs` being
 * the time the call had (0: the deadline had passed, so it was not sent). The call itself times
 * out at the deadline too. A refusal (a CDP error answer) still rejects.
 */
export async function answerBy(
  cdp: Pick<Session, 'send'>,
  deadline: number | undefined,
  method: string,
  params: object = {},
  sessionId?: string
): Promise<
  { answered: true; result: Payload } | { answered: false; waitedMs: number }
> {
  if (deadline === undefined)
    return {
      answered: true,
      result: await cdp.send(method, params, sessionId),
    };
  const waitedMs = deadline - Date.now();
  if (waitedMs <= 0) return { answered: false, waitedMs: 0 };
  const sent = cdp.send(method, params, sessionId, { timeoutMs: waitedMs });
  if (!(await within(deadline, sent))) return { answered: false, waitedMs };
  try {
    return { answered: true, result: await sent };
  } catch (error) {
    // The connection gave up waiting at the deadline: Chrome did not answer.
    if (errorMessage(error).startsWith('CDP timeout'))
      return { answered: false, waitedMs };
    throw error;
  }
}

/** A call the capture's session sends outside setup: named, when it is, in the stop phase. */
type StopCall = { phase: 'stop'; method: string; sessionId?: string };

/** What is lost when a capture's session does not send a call once its bound is spent. */
const NOT_SENT_CONSEQUENCE =
  'what it would have read or set is missing from this capture';
/** What is lost when a cleanup call is not confirmed, or was not written. */
const CLEANUP_CONSEQUENCE = 'what it turns off may stay on for this connection';

const SETUP_STOPPED =
  'setup stopped here, and what it and the setup calls after it (domain events, navigation, related targets) would have set up is missing from this capture';

/**
 * A capture's own setup calls (domain enables, navigation), each waiting for its answer no later
 * than the bound. Once one is unanswered there, or the bound is spent, setup is spent: later calls
 * are not sent (there is no time left to wait for their answers), the capture skips its window and
 * returns what it has, and `unanswered()` names the call setup stopped at: unanswered, or (when
 * something else spent the bound) the first call not sent, naming what spent it. `bound` is shared
 * with every other wait of the capture (source maps, WebMCP, related targets, the window, cleanup):
 * a wait that reaches the deadline names itself there through `wait`. It owns every row of the
 * capture, its related-target observation's included (`observe`): a reply reads them when it is
 * written (`unanswered()`, `gaps()`), so a call the observation makes for the capture until then (a
 * paused target released after the capture stopped) is in it.
 */
export function captureSetup<S extends Pick<Session, 'send'>>(
  cdp: S,
  deadline: number | undefined
) {
  // What the runner's own work spent of the run's bound, if anything, stands for the time used
  // before this capture began until a wait of the capture names itself (see spender).
  const before = spentBeforeCapture(cdp);
  const bound: Bound = { deadline, ...(before ? { waiting: before } : {}) };
  const rows: UnansweredCall[] = [];
  /** The capture's related-target observation, once it began: its rows are the capture's too. */
  let observation: { unanswered(): UnansweredCall[] } | undefined;
  /**
   * When each phase began (epoch ms), and the phase a closure already known when the next one
   * began happened in: the closure is placed in the phase it happened in.
   */
  const began: { setup: number; window?: number; stop?: number } = {
    setup: Date.now(),
  };
  let current: CapturePhase = 'setup';
  let closedIn: CapturePhase | undefined;
  let stopped = false;
  // A closed connection, seen by any wait of the capture, leaves nothing to send.
  const spent = () => stopped || passed(bound) || bound.closed !== undefined;
  /**
   * Every row of the capture now: its own (setup's, then its session's), then the observation's,
   * each once.
   */
  const unanswered = (): UnansweredCall[] => [
    ...rows,
    ...(observation?.unanswered() ?? []).filter(call => !rows.includes(call)),
  ];
  const closedRow = (
    closed: ConnectionClosed | undefined
  ): CaptureClosed | undefined => {
    if (!closed) return undefined;
    const phase =
      closedIn ??
      (began.stop !== undefined && closed.at >= began.stop
        ? 'stop'
        : began.window !== undefined && closed.at >= began.window
          ? 'window'
          : 'setup');
    return {
      phase,
      afterMs: Math.max(0, closed.at - began.setup),
      reason: `the CDP connection closed (${closed.reason}): nothing more was sent, what the capture held then is kept, and no cleanup was needed (Chrome drops what a connection set up when it closes)`,
    };
  };
  /** One setup call `by` a consumer of this capture. */
  async function send<R extends Payload = Payload>(
    by: string,
    method: string,
    params: object = {},
    sessionId?: string
  ): Promise<R | undefined> {
    const call = {
      phase: 'setup' as const,
      method,
      ...(sessionId ? { sessionId } : {}),
    };
    const row = (missing: UnansweredCall) => {
      stopped = true;
      rows.push(missing);
      return undefined;
    };
    if (bound.closed) stopped = true;
    if (spent())
      return stopped
        ? undefined
        : row(boundSpentCall(bound, call, by, SETUP_STOPPED));
    let reply: Awaited<ReturnType<typeof answerBy>>;
    try {
      reply = await answerBy(cdp, deadline, method, params, sessionId);
    } catch (error) {
      // The connection closed: setup stops, and the closure is named once, not this call.
      if (!noteClosed(bound, error)) throw error;
      stopped = true;
      return undefined;
    }
    if (reply.answered) return reply.result as R;
    return row(
      reply.waitedMs
        ? unansweredCall(bound, call, by, reply.waitedMs, SETUP_STOPPED)
        : boundSpentCall(bound, call, by, SETUP_STOPPED)
    );
  }
  /**
   * The capture's session for every call that is not one of its own setup calls (`send`): reads
   * after the window, bodies, source maps, page reads, cleanup. One owner keeps the rules: no call
   * waits past the bound (its timeout ends there); a cleanup call (marked `cleanup`) sent while
   * time is left and not answered when its wait ends is named among `unanswered()` (by `by`);
   * once the bound is spent a call is not sent, or, marked `cleanup`, is written without waiting
   * for its answer, and either is named too; a closed connection is recorded once on the bound,
   * whichever call saw it (an unawaited cleanup call included), and nothing is sent after it. A
   * call the session ends rejects with `boundError` (or the closure): see `capturedFailure`
   * (error-message).
   */
  const sessions = new Map<string, S>();
  const noted = <T,>(
    sent: Promise<T>,
    method: string,
    by: string,
    ms?: number,
    cleanup?: { call: StopCall; timeoutMs?: number; sentAt: number }
  ) =>
    sent.catch((error: unknown) => {
      if (noteClosed(bound, error)) throw error;
      if (!errorMessage(error).startsWith('CDP timeout')) throw error;
      // A cleanup call whose wait ended with no answer: whether Chrome applied it is not known.
      // Its wait ran to the bound (`ms`) unless the caller asked for a shorter one; with neither,
      // the connection's own deadline ended it.
      if (cleanup)
        rows.push(
          unansweredCall(
            bound,
            cleanup.call,
            by,
            cleanup.timeoutMs ?? Date.now() - cleanup.sentAt,
            `whether Chrome applied it is not confirmed: ${CLEANUP_CONSEQUENCE}`,
            ms !== undefined
          )
        );
      // The bound's own timeout ended the wait: the bound is spent by this call.
      if (ms !== undefined) {
        bound.spentBy ??= `an unanswered ${method} (${by})`;
        throw boundError(
          `no answer to ${method} by the capture's bound (${ms} ms left)`,
          error
        );
      }
      throw error;
    });
  function boundSend(
    by: string,
    method: string,
    params: object = {},
    sessionId?: string,
    { cleanup, ...options }: SendOptions = {}
  ): Promise<Payload> {
    if (bound.closed)
      return Promise.reject(
        closedError(
          `not sent: the connection closed before ${method}`,
          bound.closed.at,
          false,
          bound.closed.reason
        )
      );
    const call: StopCall = {
      phase: 'stop',
      method,
      ...(sessionId ? { sessionId } : {}),
    };
    const ms = deadline === undefined ? undefined : deadline - Date.now();
    if (ms === undefined || ms > 0) {
      const timeoutMs =
        ms === undefined
          ? options.timeoutMs
          : Math.min(options.timeoutMs ?? ms, ms);
      return noted(
        cdp.send(
          method,
          params,
          sessionId,
          timeoutMs === undefined ? {} : { timeoutMs }
        ),
        method,
        by,
        ms !== undefined && timeoutMs === ms ? ms : undefined,
        cleanup ? { call, timeoutMs, sentAt: Date.now() } : undefined
      );
    }
    if (!cleanup) {
      const row = boundSpentCall(bound, call, by, NOT_SENT_CONSEQUENCE);
      const notSentRow = {
        ...row,
        notSent: "the capture's bound was spent",
        reason: `not sent: the capture's bound was spent before ${method} by ${row.spentBy}, so Chrome never received it; ${NOT_SENT_CONSEQUENCE}`,
      };
      rows.push(notSentRow);
      return Promise.reject(boundError(notSentRow.reason));
    }
    // Cleanup is written without waiting for its answer, so the tab does not keep what the
    // capture turned on; a failure to write it, or a closure it meets, replaces its row.
    const row = boundSpentCall(
      bound,
      call,
      by,
      `whether Chrome applied it is not confirmed: ${CLEANUP_CONSEQUENCE}`
    );
    rows.push(row);
    const drop = () => {
      const at = rows.indexOf(row);
      if (at >= 0) rows.splice(at, 1);
    };
    const written = cdp.send(method, params, sessionId, options);
    written.catch((error: unknown) => {
      // Chrome drops what a closed connection set up: the closure is named once, not this call.
      if (noteClosed(bound, error)) return drop();
      if (!notSent(error)) return;
      const at = rows.indexOf(row);
      const message = errorMessage(error);
      if (at >= 0)
        rows[at] = {
          ...row,
          notSent: message,
          reason: `not sent: the capture's bound was spent before ${method} by ${row.spentBy}, and the connection did not write it (${message}), so Chrome never received it; ${CLEANUP_CONSEQUENCE}`,
        };
    });
    // One turn of the event loop, so a write that fails at once is named before rows are read.
    return new Promise((_, reject) =>
      setImmediate(() => reject(boundError(row.reason)))
    );
  }
  /** The capture's session for calls `by` sends (see boundSend). */
  const session = (by = 'capture'): S => {
    let made = sessions.get(by);
    if (!made) {
      const bounded = (
        method: string,
        params?: object,
        sessionId?: string,
        options?: SendOptions
      ) => boundSend(by, method, params, sessionId, options);
      // Every other member (events, targetInfo, outputDir, artifacts) reads through to `cdp`.
      made = Object.assign(Object.create(cdp) as S, {
        send: bounded,
      });
      sessions.set(by, made);
    }
    return made;
  };
  return {
    deadline,
    /** The bound every wait of this capture shares; `spentBy` names what used it up. */
    bound,
    spent,
    session,
    /**
     * True once setup stopped short: a call unanswered at the bound, or not sent after it, or the
     * connection closed during setup.
     */
    stopped: () => stopped,
    /** Marks when the capture's window or stop began, so a closure is placed in its phase. */
    begin(phase: Exclude<CapturePhase, 'setup'>) {
      if (began[phase] !== undefined) return;
      if (bound.closed) closedIn ??= current;
      began[phase] = Date.now();
      current = phase;
    },
    /** The connection's closure, once any wait or call of this capture saw it. */
    closed: () => closedRow(bound.closed),
    /**
     * Waits for `work` (no protocol call of setup's own) no later than the bound; when the bound
     * ends the wait, `label` names what spent it.
     */
    wait: (label: string, work: Promise<unknown>) =>
      boundWait(bound, label, work),
    /**
     * Takes the capture's related-target observation in: its rows are the capture's from now on,
     * read whenever the capture's are. Setup stops when the observation's setup was unanswered at
     * the bound or saw the connection close.
     */
    observe(observed: { unanswered(): UnansweredCall[] }) {
      observation = observed;
      if (bound.closed) stopped = true;
      for (const call of observed.unanswered())
        if (call.phase === 'setup' && !rows.includes(call)) {
          rows.push(call);
          stopped = true;
        }
    },
    /**
     * Every call of the capture Chrome had not answered by the bound, or that went unsent or
     * unawaited after it, as of now: setup's, its session's, then its observation's. A reply reads
     * this when it is written.
     */
    unanswered,
    /** The capture's gaps as of now: `sources`, its rows and the connection's closure, if any. */
    gaps(sources: SourceGaps): CaptureGaps {
      const connectionClosed = closedRow(bound.closed);
      return {
        ...sources,
        unanswered: unanswered(),
        ...(connectionClosed ? { connectionClosed } : {}),
      };
    },
    /**
     * The answer to one of the capture's own setup calls; undefined when setup was already spent
     * (not sent) or Chrome did not answer by the bound (named in `unanswered()`).
     */
    send: <R extends Payload = Payload>(
      method: string,
      params: object = {},
      sessionId?: string
    ) => send<R>('capture', method, params, sessionId),
    /** The same setup, for calls another consumer (`by`) of the capture sends: rows name it. */
    for: (by: string) => ({
      send: <R extends Payload = Payload>(
        method: string,
        params: object = {}
      ) => send<R>(by, method, params),
    }),
  };
}
export type CaptureSetup = ReturnType<typeof captureSetup<Session>>;

/**
 * A fixed window is settled when it ran in full, the connection stayed open, every related source
 * was observed throughout and no setup call went unanswered.
 */
export const windowSettled = (ran: boolean, gaps: CaptureGaps) =>
  ran &&
  !gaps.connectionClosed &&
  !gaps.unobserved.length &&
  !gaps.unanswered.some(call => call.phase === 'setup');

/**
 * Before a capture stops: check its shared workers' own resource timing against the URLs it
 * recorded per session, then name every shared worker whose requests it does not hold in full and
 * every related source it could not observe throughout, with redacted URLs.
 */
export async function captureGaps(
  observation: Observation,
  captured: (sessionId: string) => Iterable<string>
): Promise<SourceGaps> {
  await observation.audit(captured);
  return {
    sharedWorkersNotCaptured: observation
      .sharedWorkersNotCaptured()
      .map(row => ({
        ...row,
        url: safeUrl(row.url),
        ...(row.missed ? { missed: row.missed.map(safeUrl) } : {}),
      })),
    unobserved: observation
      .unobserved()
      .map(row => ({ ...row, url: safeUrl(row.url) })),
  };
}

/**
 * A call Chrome had time for and did not answer is CAPTURE_UNANSWERED; one the capture gave no
 * time (the bound was spent before it) is CAPTURE_NOT_SENT in setup, CAPTURE_NOT_AWAITED in cleanup
 * (sent, its answer not awaited), and CAPTURE_NOT_SENT for a read after the bound or a cleanup
 * call the connection did not write (`notSent`).
 */
const capturedCode = (call: UnansweredCall) =>
  call.spentBy === undefined
    ? 'CAPTURE_UNANSWERED'
    : call.phase === 'setup' || call.notSent !== undefined
      ? 'CAPTURE_NOT_SENT'
      : 'CAPTURE_NOT_AWAITED';

/**
 * One finding line for the connection's closure, then one per shared worker a capture missed, per
 * source it could not observe and per setup or cleanup call whose answer it does not have at its
 * bound.
 */
export function printCaptureGaps(
  {
    sharedWorkersNotCaptured,
    unobserved,
    unanswered,
    connectionClosed,
  }: CaptureGaps,
  write: (line: string) => void = line => process.stdout.write(`${line}\n`)
) {
  if (connectionClosed)
    write(
      `[FINDING] CAPTURE_CONNECTION_CLOSED phase=${connectionClosed.phase} afterMs=${connectionClosed.afterMs} reason=${connectionClosed.reason}`
    );
  for (const gap of sharedWorkersNotCaptured)
    write(
      `[FINDING] SHARED_WORKER_NOT_CAPTURED url=${gap.url} reason=${gap.reason}${gap.missed ? ` missed=${gap.missed.join(' ')}` : ''}`
    );
  for (const source of unobserved)
    write(
      `[FINDING] UNOBSERVED_SOURCE type=${source.type} url=${source.url} reason=${source.reason}`
    );
  for (const call of unanswered)
    write(
      `[FINDING] ${capturedCode(call)} phase=${call.phase} method=${call.method}${call.sessionId ? ` session=${call.sessionId}` : ''} by=${call.by} waitedMs=${call.waitedMs} reason=${call.reason}`
    );
}

/**
 * Waits the whole window, or with waitUntil until the page loaded (load) or loaded and
 * kept no request in flight (unanswered, or answered with its body still loading) for idleMs
 * (networkIdle), never past monitorMs from start. Returns whether the condition was met.
 */
export async function waitWindow(
  {
    waitUntil,
    monitorMs,
    idleMs,
    startedAt,
  }: {
    waitUntil?: 'load' | 'networkIdle';
    monitorMs: number;
    idleMs: number;
    startedAt: number;
  },
  loaded: () => boolean,
  inFlight: () => number
) {
  if (!waitUntil) {
    await new Promise(resolve => setTimeout(resolve, monitorMs));
    return false;
  }
  for (let idleSince: number | undefined; ;) {
    const now = Date.now();
    idleSince = loaded() && !inFlight() ? (idleSince ?? now) : undefined;
    const settled =
      waitUntil === 'load'
        ? loaded()
        : idleSince !== undefined && now - idleSince >= idleMs;
    if (settled) return true;
    if (now - startedAt >= monitorMs) return false;
    await new Promise(resolve => setTimeout(resolve, 50));
  }
}

/** Prints the first failed and slow requests of a monitor summary. */
export function printFindings(
  summary: ReturnType<typeof summarize>,
  limit: number
) {
  for (const failure of summary.failures.slice(0, limit))
    process.stdout.write(
      `[NETWORK_ERROR] status=${failure.status} method=${failure.method} url=${failure.url}\n`
    );
  for (const slow of summary.slow.slice(0, limit))
    process.stdout.write(
      `[METRIC] slow status=${slow.status} method=${slow.method} ms=${slow.ms} type=${slow.type} url=${slow.url}\n`
    );
}
