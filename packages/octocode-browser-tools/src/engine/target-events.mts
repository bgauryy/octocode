import type {
  EventHandler,
  Session,
  WildcardHandler,
} from './cdp-connection.mjs';
import type {
  CdpEvaluateResult,
  CdpEventParams,
  TargetInfoPayload,
} from './cdp-types.mjs';
import {
  closedAt,
  closedCause,
  errorMessage,
  notSent,
} from './error-message.mjs';

const RELATED_TYPES = ['iframe', 'worker', 'shared_worker', 'service_worker'];
const AUTO_ATTACH = {
  autoAttach: true,
  waitForDebuggerOnStart: true,
  flatten: true,
  filter: [...RELATED_TYPES.map(type => ({ type })), { exclude: true }],
};

export type RelatedTarget = {
  sessionId: string;
  parentSessionId: string | null;
  targetId: string;
  type: string;
  url: string;
};
type Failure = {
  targetId?: string;
  sessionId?: string;
  domain?: string;
  error: string;
};
type Prepare = (target: RelatedTarget) => Promise<void>;
/** What one capture's audit found for a shared worker: what it loaded unseen, or why it was not checked. */
type Audit = { missed?: string[]; error?: string };
type Lease = {
  domains: Set<string>;
  prepare?: Prepare;
  active: boolean;
  /** The caller's bound: waits for setup and cleanup answers stop at its deadline. */
  bound: Bound;
  /** When this capture began (epoch ms). */
  startedAt: number;
  /** Set once the shared workers running when this capture began are recorded. */
  watching: boolean;
  /** Each shared worker this capture saw, once: true when it ran before the capture began. */
  workers: Map<string, boolean>;
  audits: Map<string, Audit>;
  /** Calls still unanswered when this capture's setup or stop reached its bound, each once. */
  unanswered: Map<Call, UnansweredCall>;
  /** Its cleanup, once released. */
  cleanup?: Cleanup;
};
/** A protocol call the controller sent for setup or cleanup, while Chrome has not answered it. */
type Call = { method: string; sessionId?: string; sentAt?: number };
/** One cleanup call. */
type Step = {
  call: Call;
  params: object;
  /** The session the call goes to (undefined: the selected target's). */
  session?: string;
  child?: Child;
  /** Where a refusal is reported. */
  domain?: string;
  /** False once the call is not needed any more (its child is gone, or a capture wants it again). */
  needed?: () => boolean;
  /** Runs once Chrome answered: `accepted` false for a refusal. */
  after?: (accepted: boolean) => void;
};
/**
 * A release's cleanup: `plan` names its calls once they are known (after the setup work still
 * running), and `left` holds those not sent yet. They go out one at a time, each after the
 * previous answer, until the bound is spent: then the rest are written at once (`flush`).
 */
type Cleanup = { plan: () => Step[]; left?: Step[] };
type Child = RelatedTarget & {
  waiting: boolean;
  resumeAttempted: boolean;
  resumeAcknowledged: boolean;
  detached: boolean;
  recursive: boolean;
  enabled: Set<string>;
  /** `<Domain>.enable` sent and not answered yet. */
  enabling: Set<string>;
  unavailable: Map<string, string>;
  prepared: Set<Lease>;
  work?: Promise<void>;
  dirty: boolean;
};
/**
 * A shared worker the browser reported while a Network capture listened. Chrome does not
 * auto-attach a shared worker to the page that starts it; the protocol relationship is the page's
 * request for the worker's script, which carries the worker's target id as its request id.
 */
type SharedWorker = {
  targetId: string;
  url: string;
  /** A request on this controller's sessions loaded its script. */
  related: boolean;
  sessionId: string | null;
  /** Attachment or its domain setup is still running: its requests may not be visible yet. */
  settingUp: boolean;
  attachError?: string;
  /** Its script failed to load anywhere in the capture: the worker never ran. */
  scriptFailed: boolean;
  /**
   * Its script finished loading on its own session: Network was on there before the worker ran
   * any code, so no request of its own began unseen.
   */
  observedFromStart: boolean;
  /** Chrome reported the worker gone. */
  destroyed: boolean;
};
export type SharedWorkerGap = {
  targetId: string;
  url: string;
  reason: string;
  missed?: string[];
};
/**
 * A setup or cleanup call whose answer the capture does not have at its bound: in `setup`, what it
 * sets up may be missing from the capture; in `stop`, the capture's cleanup is not confirmed.
 * Either Chrome had `waitedMs` to answer and did not, or the bound was already spent (`spentBy`
 * names by what) before the call: a setup call is then not sent, a cleanup call is sent without
 * waiting for its answer, or (`notSent`) the connection did not write it. Neither says Chrome did
 * not answer.
 */
export type UnansweredCall = {
  phase: 'setup' | 'stop';
  method: string;
  sessionId?: string;
  /** Who sent it: `capture` (its domains and navigation), `sourceMaps`, `relatedTargets`, `WebMCP`. */
  by: string;
  /** How long the call could wait for its answer before the bound, in ms; 0 when spentBy is set. */
  waitedMs: number;
  /** What used the bound up before this call; set only when the call got no time. */
  spentBy?: string;
  /** Why the connection did not write this cleanup call (it was closed): Chrome never received it. */
  notSent?: string;
  reason: string;
};
/** The CDP connection closed (`at`, epoch ms): `reason` is what closed it, as the connection first saw it. */
export type ConnectionClosed = { at: number; reason: string };
/**
 * A capture's bound (`deadline`, epoch ms; none: no bound) and, once a wait or an unanswered call
 * reached it, what used it up; `closed` once a call failed because the connection closed. One
 * object is shared by everything that waits within the capture. `waiting` names the wait in
 * progress (the window, a wait for bodies or source maps; with none, what spent the run's bound
 * before the capture began): the deadline passing during it is spent by it, even for a row made
 * before that wait noticed (see `spender`).
 */
export type Bound = {
  deadline?: number;
  spentBy?: string;
  waiting?: string;
  closed?: ConnectionClosed;
};
/**
 * Records on `bound` that the connection closed when `error` (a call's failure) says so, the first
 * closure kept; true when it did. Such a call gets no row of its own: the closure is named once.
 */
export function noteClosed(bound: Bound, error: unknown) {
  const at = closedAt(error);
  if (at === undefined) return false;
  bound.closed ??= { at, reason: closedCause(error) ?? errorMessage(error) };
  return true;
}
/** True once `bound`'s deadline has passed: a call sent now has no time for its answer. */
export const passed = (bound: Bound) =>
  bound.deadline !== undefined && Date.now() >= bound.deadline;
/**
 * What spent `bound`, once its deadline passed: the first wait or call that named itself, else the
 * wait in progress (`waiting`), which is then recorded as the spender. Undefined while the deadline
 * has not passed, or when nothing named is known.
 */
export function spender(bound: Bound) {
  if (
    bound.spentBy === undefined &&
    bound.waiting !== undefined &&
    passed(bound)
  )
    bound.spentBy = bound.waiting;
  return bound.spentBy;
}
/**
 * Runs `work` as the wait in progress on `bound` (`label`): a row made once the deadline passed,
 * before `work` ends, names `label` as what spent the bound. The label is dropped when `work` ends.
 */
export async function spending<T>(
  bound: Bound,
  label: string,
  work: () => Promise<T>
): Promise<T> {
  const previous = bound.waiting;
  bound.waiting = label;
  try {
    return await work();
  } finally {
    if (bound.waiting === label) bound.waiting = previous;
  }
}
/**
 * Waits for `work` no later than the bound (see `within`); when the bound ends the wait first,
 * `label` names what spent it (the first such wait keeps the name), as it does for a row made
 * while it waited past the deadline.
 */
export async function boundWait(
  bound: Bound,
  label: string,
  work: Promise<unknown>
) {
  const done = await spending(bound, label, () => within(bound.deadline, work));
  if (!done) bound.spentBy ??= label;
  return done;
}
/**
 * The row for a call Chrome had `waitedMs` to answer and did not. Its wait ran to the bound unless
 * `spends` is false (a shorter wait of its own): then it does not name itself as what spent it.
 */
export function unansweredCall(
  bound: Bound,
  call: { phase: UnansweredCall['phase']; method: string; sessionId?: string },
  by: string,
  waitedMs: number,
  consequence: string,
  spends = true
): UnansweredCall {
  if (spends) bound.spentBy ??= `an unanswered ${call.method} (${by})`;
  return {
    ...call,
    by,
    waitedMs,
    reason: `no answer in the ${waitedMs} ms ${spends ? "left of the capture's bound" : 'it waited'}: ${consequence}`,
  };
}
/** The row for a call the capture gave no time: the bound was spent before it. */
export function boundSpentCall(
  bound: Bound,
  call: { phase: UnansweredCall['phase']; method: string; sessionId?: string },
  by: string,
  consequence: string
): UnansweredCall {
  const spentBy = spender(bound) ?? 'the steps before it';
  return {
    ...call,
    by,
    waitedMs: 0,
    spentBy,
    reason: `${call.phase === 'setup' ? 'not sent' : 'sent without waiting for its answer'}: the capture's bound was spent before ${call.method} by ${spentBy}, so Chrome was given no time to answer; ${consequence}`,
  };
}
/**
 * The row for a cleanup call the bound was spent before and the connection did not write (`error`
 * says why): Chrome never received it.
 */
export function notSentCall(
  bound: Bound,
  call: { phase: UnansweredCall['phase']; method: string; sessionId?: string },
  by: string,
  error: string
): UnansweredCall {
  const spentBy = spender(bound) ?? 'the steps before it';
  return {
    ...call,
    by,
    waitedMs: 0,
    spentBy,
    notSent: error,
    reason: `not sent: the capture's bound was spent before ${call.method} by ${spentBy}, and the connection did not write it (${error}), so Chrome never received it; what it turns off (auto-attach, discovery or a domain on a related target) may stay on for this connection`,
  };
}
const CONSEQUENCE = {
  setup:
    'what it sets up (related-target attachment, shared-worker discovery) may be missing from this capture',
  stop: "this capture's cleanup is not confirmed",
} as const;
const BY = 'relatedTargets';
/** Why a paused child is still released once the bound is spent. */
const LATE_RELEASE =
  "a related target attached paused once the capture's bound was spent, and is still released so it does not stay paused; its requests are not in this capture";
/** Why a related target's attach or check is missing: the capture names the closure once. */
const CLOSED_BEFORE = 'the connection closed first (see connectionClosed)';
/** A related source whose requests a capture could not all observe: its window is not proven settled. */
export type UnobservedSource = {
  targetId: string;
  type: string;
  url: string;
  reason: string;
};

/** The worker's own record of what it loaded: one URL and epoch start time per resource timing entry. */
const RESOURCE_TIMING_JS =
  "performance.getEntriesByType('resource').map(entry => ({ name: entry.name, at: performance.timeOrigin + entry.startTime }))";
type ResourceEntry = { name?: unknown; at?: unknown };
const withoutHash = (url: string) => url.split('#')[0];

/** A worker that ran before the capture and that no request in it relates to the page: not a miss. */
const UNRELATED_BEFORE =
  'running before this capture began and no request in it loaded its script: not shown to serve this page, so not attached and not a capture miss';
const LATE =
  'attached after it started running: a request it began before Network was on in its session and never finished is not visible';

/**
 * Resolves true when `work` settles by `deadline` (epoch ms), false when the deadline passes first
 * (then Date.now() has reached it); no deadline waits for `work`. A rejection of `work` counts as
 * settled.
 */
export async function within(
  deadline: number | undefined,
  work: Promise<unknown>
) {
  const done = work.then(
    () => true,
    () => true
  );
  if (deadline === undefined) return done;
  let timer: NodeJS.Timeout | undefined;
  const late = new Promise<false>(resolve => {
    // A timer may fire a millisecond before the clock reaches its time: wait the rest.
    const wait = () => {
      const ms = deadline - Date.now();
      if (ms <= 0) resolve(false);
      else timer = setTimeout(wait, ms);
    };
    wait();
  });
  try {
    return await Promise.race([done, late]);
  } finally {
    clearTimeout(timer);
  }
}

/** Why a shared worker's requests are not all in this capture; undefined when they are. */
function sharedWorkerGap(
  worker: SharedWorker,
  child: Child | undefined,
  existedBeforeCapture: boolean,
  audit: Audit | undefined
): string | undefined {
  if (!worker.related)
    return existedBeforeCapture
      ? undefined
      : 'no request in the capture loaded its script (another page or target started it), so it was not attached';
  if (worker.scriptFailed) return undefined;
  if (worker.attachError)
    return `attach failed: ${worker.attachError}; its requests are not captured`;
  if (!worker.sessionId)
    return worker.settingUp
      ? 'Target.attachToTarget had no answer when the capture stopped; its requests are not captured'
      : 'the capture ended before it attached; its requests are not captured';
  const network = child?.unavailable.get('Network');
  if (network)
    return `Network events unavailable on its session: ${network}; its requests are not captured`;
  if (audit?.missed?.length)
    return `${audit.missed.length} request(s) it completed started before Network was on in its session and are missing from the capture`;
  if (audit?.error)
    return `its requests could not be checked against its own resource timing: ${audit.error}`;
  return undefined;
}

export type TargetEventSession = Session & {
  targetEventController?: TargetEventController;
};

/** One owner for child attachment and debugger pause/resume; captures and emulation hold independent leases. */
class TargetEventController {
  readonly errors: Failure[] = [];
  readonly children = new Map<string, Child>();
  readonly leases = new Set<Lease>();
  readonly pending = new Set<Promise<void>>();
  /** Setup and cleanup calls sent and not answered yet. */
  readonly awaiting = new Set<Call>();
  phase: 'idle' | 'running' | 'stopping' | 'stopped' = 'idle';
  closing?: Promise<void>;
  starting?: Promise<void>;
  rootAttached = false;
  listening = false;
  /** The last capture stopped at its bound with cleanup still running: its late failures are kept, not printed. */
  quiet = false;
  readonly sharedWorkers = new Map<string, SharedWorker>();
  /** Request ids announced on this capture's own sessions (root and related children). */
  readonly announced = new Set<string>();
  discovery: 'off' | 'starting' | 'on' | 'unavailable' = 'off';
  /**
   * Target.setDiscoverTargets{discover:true} was sent and not refused: cleanup turns discovery off,
   * whether or not the rest of discovery's setup was answered.
   */
  discovering = false;
  browserContextId?: string;
  /** The last lease's cleanup: the controller's close. */
  ending?: Cleanup;
  /**
   * Its connection closed: no call is sent after that (Chrome drops what this connection set up,
   * auto-attach and discovery included, when it closes), and each capture's bound records it once.
   */
  closed?: ConnectionClosed;
  /**
   * Captures stopped at their bound while their cleanup may still be on the wire: a closure seen
   * later (an unawaited cleanup call that hit it) is recorded on their bounds too, and a cleanup
   * call that failed for it is no longer listed as unconfirmed (Chrome dropped what it set up).
   */
  readonly released = new Set<Lease>();

  constructor(readonly cdp: Session) {}

  owns(cdp: Session) {
    const identity = (session: Session) => {
      const info = session.targetInfo ?? {};
      return JSON.stringify([
        info.targetId ?? info.id ?? null,
        info.type ?? null,
        info.sessionId ?? null,
        info.frameId ?? null,
      ]);
    };
    return identity(cdp) === identity(this.cdp);
  }

  fail(error: unknown, child?: Child, domain?: string) {
    if (this.noteClosed(error)) return;
    const message = errorMessage(error);
    this.errors.push({
      ...(child
        ? { targetId: child.targetId, sessionId: child.sessionId }
        : {}),
      ...(domain ? { domain } : {}),
      error: message,
    });
    if (!this.quiet)
      process.stdout.write(
        `[FINDING] TARGET_EVENT_COVERAGE_UNAVAILABLE ${domain ?? 'Target'} ${message}\n`
      );
  }

  /**
   * True when `error` is a call's failure because the connection closed: the closure is recorded
   * on the controller and on the bound of each capture it serves, and nothing else is reported.
   */
  noteClosed(error: unknown) {
    const closed: Bound = {};
    if (!noteClosed(closed, error)) return false;
    this.closed ??= closed.closed;
    for (const lease of this.leases) lease.bound.closed ??= this.closed;
    for (const lease of this.released) lease.bound.closed ??= this.closed;
    return true;
  }

  /**
   * True once every capture this controller serves has spent its bound: a setup call sent now
   * (attaching a related target, enabling its domains) would have no time for its answer.
   */
  spent() {
    return (
      this.leases.size > 0 &&
      [...this.leases].every(lease => passed(lease.bound))
    );
  }

  /** A capture released from this controller learns of a closure seen after it was released. */
  closedInto(bound: Bound) {
    bound.closed ??= this.closed;
  }

  /** Hold `call` among the unanswered setup and cleanup calls until Chrome answers `sent`. */
  watch<T>(call: Call, sent: Promise<T>): Promise<T> {
    call.sentAt = Date.now();
    this.awaiting.add(call);
    return sent.finally(() => this.awaiting.delete(call));
  }

  /**
   * Record each setup or cleanup call still unanswered as `lease` reaches its bound in `phase`:
   * one Chrome had time to answer as unanswered, one sent once the bound was spent as given no time.
   */
  missed(lease: Lease, phase: UnansweredCall['phase']) {
    const { bound } = lease;
    for (const call of this.awaiting) {
      if (lease.unanswered.has(call)) continue;
      const row = {
        phase,
        method: call.method,
        ...(call.sessionId ? { sessionId: call.sessionId } : {}),
      };
      const waitedMs = Math.max(
        0,
        (bound.deadline ?? Date.now()) - (call.sentAt ?? Date.now())
      );
      lease.unanswered.set(
        call,
        waitedMs
          ? unansweredCall(bound, row, BY, waitedMs, CONSEQUENCE[phase])
          : boundSpentCall(bound, row, BY, CONSEQUENCE[phase])
      );
    }
  }

  /** Each `<Domain>.disable` on a child that no active capture still wants the domain on. */
  disableSteps(): Step[] {
    return [...this.children.values()].flatMap(child =>
      child.detached
        ? []
        : [...child.enabled]
            .filter(domain => !this.wanted(domain))
            .map(domain => ({
              call: { method: `${domain}.disable`, sessionId: child.sessionId },
              params: {},
              session: child.sessionId,
              child,
              domain,
              // Another capture may want it again by now, or the child is gone.
              needed: () => !child.detached && !this.wanted(domain),
              after: () => {
                child.enabled.delete(domain);
                if (this.wanted(domain)) void this.schedule(child);
              },
            }))
    );
  }

  /** Sends one cleanup call; a refusal is reported (the returned send still rejects with it). */
  post(step: Step): Promise<unknown> {
    const sent = this.watch(
      step.call,
      this.cdp.send(step.call.method, step.params, step.session)
    );
    sent.then(
      () => step.after?.(true),
      error => {
        step.after?.(false);
        if (closedAt(error) !== undefined)
          for (const lease of this.released)
            if (lease.unanswered.get(step.call)?.phase === 'stop')
              lease.unanswered.delete(step.call);
        this.fail(error, step.child, step.domain);
      }
    );
    return sent;
  }

  /** Sends `cleanup`'s calls not sent yet one at a time, each after the previous answer. */
  async sendInTurn(cleanup: Cleanup) {
    const left = (cleanup.left ??= cleanup.plan());
    for (let step = left.shift(); step && !this.closed; step = left.shift())
      if (step.needed?.() !== false) await this.post(step).catch(() => {});
  }

  /**
   * Writes every call of `cleanup` not sent yet now, in order, without waiting for any answer:
   * each is on the connection before the caller can close it. Planned now if it was not yet.
   */
  flush(cleanup: Cleanup) {
    return (cleanup.left ??= cleanup.plan())
      .splice(0)
      .filter(step => !this.closed && step.needed?.() !== false)
      .map(step => ({ call: step.call, sent: this.post(step) }));
  }

  track(task: Promise<void>) {
    this.pending.add(task);
    void task.finally(() => this.pending.delete(task));
    return task;
  }

  async drain() {
    while (this.pending.size) await Promise.allSettled(this.pending);
  }

  wanted(domain: string) {
    return [...this.leases].some(
      lease => lease.active && lease.domains.has(domain)
    );
  }

  readonly attached: EventHandler<CdpEventParams['Target.attachedToTarget']> = (
    event,
    meta = {}
  ) => {
    const parentSessionId = meta.sessionId ?? null;
    const rootSessionId = this.cdp.targetInfo?.sessionId ?? null;
    const parent =
      parentSessionId === rootSessionId || parentSessionId === null
        ? undefined
        : this.children.get(parentSessionId);
    // The event's owning session proves the chain. A same-origin URL does not.
    if (parentSessionId !== rootSessionId && !parent) return;
    if (this.children.has(event.sessionId)) return;
    const info = event.targetInfo;
    if (
      typeof event.sessionId !== 'string' ||
      typeof info?.targetId !== 'string'
    )
      return;
    const child: Child = {
      sessionId: event.sessionId,
      parentSessionId,
      targetId: info.targetId,
      type: info.type ?? 'other',
      url: info.url ?? '',
      waiting: event.waitingForDebugger,
      resumeAttempted: false,
      resumeAcknowledged: false,
      detached: false,
      recursive: false,
      enabled: new Set(),
      enabling: new Set(),
      unavailable: new Map(),
      prepared: new Set(),
      dirty: false,
    };
    this.children.set(child.sessionId, child);
    // Even an unexpected target paused by our owning session must be released.
    if (!RELATED_TYPES.includes(child.type) || parent?.detached)
      child.detached = true;
    void this.schedule(child);
  };

  /** True when an event came from the selected target or a related child this controller attached. */
  inCapture(sessionId: string | undefined) {
    const root = this.cdp.targetInfo?.sessionId ?? null;
    const session = sessionId ?? null;
    return session === root || this.children.has(session ?? '');
  }

  readonly created: EventHandler<{ targetInfo?: TargetInfoPayload }> = (
    event,
    meta = {}
  ) => {
    const info = event.targetInfo;
    // Discovery runs on the selected target's own session only.
    if (
      (meta.sessionId ?? null) !== (this.cdp.targetInfo?.sessionId ?? null) ||
      info?.type !== 'shared_worker' ||
      typeof info.targetId !== 'string' ||
      this.sharedWorkers.has(info.targetId)
    )
      return;
    if (
      this.browserContextId &&
      info.browserContextId &&
      info.browserContextId !== this.browserContextId
    )
      return;
    const worker: SharedWorker = {
      targetId: info.targetId,
      url: info.url ?? '',
      related: false,
      sessionId: null,
      settingUp: false,
      scriptFailed: false,
      observedFromStart: false,
      destroyed: false,
    };
    this.sharedWorkers.set(worker.targetId, worker);
    // Started while these captures ran: each lists it once, as its own.
    for (const lease of this.leases)
      if (lease.watching && !lease.workers.has(worker.targetId))
        lease.workers.set(worker.targetId, false);
    if (this.announced.has(worker.targetId)) this.relate(worker);
  };

  readonly requested: EventHandler<
    CdpEventParams['Network.requestWillBeSent']
  > = (event, meta = {}) => {
    if (!this.inCapture(meta.sessionId) || typeof event.requestId !== 'string')
      return;
    this.announced.add(event.requestId);
    const worker = this.sharedWorkers.get(event.requestId);
    if (worker) this.relate(worker);
  };

  /** One listener for discovery's events, beside whatever else listens to the same events. */
  readonly discovered: WildcardHandler = (method, params, meta) => {
    if (method === 'Target.targetCreated') this.created(params, meta);
    else if (method === 'Target.targetDestroyed') {
      const worker = this.sharedWorkers.get(String(params.targetId));
      if (worker) worker.destroyed = true;
    } else if (method === 'Network.requestWillBeSent')
      this.requested(
        params as CdpEventParams['Network.requestWillBeSent'],
        meta
      );
    else if (method === 'Network.loadingFinished') {
      // A shared worker's script is announced under the worker's target id and finishes on the
      // worker's own session. Seen there, Network was on before the worker ran any code.
      const worker = this.sharedWorkers.get(String(params.requestId));
      const child = this.children.get(meta?.sessionId ?? '');
      if (worker && child?.targetId === worker.targetId)
        worker.observedFromStart = true;
    } else if (method === 'Network.loadingFailed')
      this.failed(params as CdpEventParams['Network.loadingFailed'], meta);
  };

  /** Its script failed to load: the worker never ran. */
  readonly failed: EventHandler<CdpEventParams['Network.loadingFailed']> = (
    event,
    meta = {}
  ) => {
    const worker = this.sharedWorkers.get(event.requestId);
    if (worker && this.inCapture(meta.sessionId)) worker.scriptFailed = true;
  };

  /** Attach to a shared worker this capture proved related, so its requests join the capture. */
  relate(worker: SharedWorker) {
    if (worker.related) return;
    worker.related = true;
    // After the bound it is not attached: its row says the capture ended before it attached.
    if (this.phase !== 'running' || this.spent() || this.closed) return;
    worker.settingUp = true;
    void this.track(
      (async () => {
        try {
          const { sessionId } = await this.cdp.send('Target.attachToTarget', {
            targetId: worker.targetId,
            flatten: true,
          });
          worker.sessionId = sessionId;
          // Target.attachedToTarget (delivered before this reply) scheduled its domain setup.
          const child = this.children.get(sessionId);
          if (child?.work) await child.work;
        } catch (error) {
          // A closure is named once, by the capture: the worker's row only points to it.
          if (this.noteClosed(error)) {
            worker.attachError = CLOSED_BEFORE;
            return;
          }
          worker.attachError = errorMessage(error);
          this.fail(
            new Error(
              `shared worker ${worker.targetId}: ${worker.attachError}`,
              { cause: error }
            ),
            undefined,
            'Target.attachToTarget'
          );
        } finally {
          worker.settingUp = false;
        }
      })()
    );
  }

  /**
   * Compare each attached shared worker's own resource timing with what the capture recorded on
   * its session. A worker runs while it is attached, so a request it made before Network was on
   * there is missing from the capture: it is named, not assumed absent. A worker that has not
   * answered by the capture's bound is named as unchecked.
   */
  async audit(lease: Lease, captured: (sessionId: string) => Iterable<string>) {
    await Promise.all(
      [...lease.workers.keys()].map(async targetId => {
        const worker = this.sharedWorkers.get(targetId);
        const child = this.children.get(worker?.sessionId ?? '');
        if (!worker?.related || !child || !child.enabled.has('Network')) return;
        try {
          if (child.detached) throw new Error('its session ended');
          if (this.closed) throw new Error(CLOSED_BEFORE);
          // No time is left for its answer: the read is not sent, and the row says why.
          if (passed(lease.bound))
            throw new Error(
              `not read: the capture's bound was spent before its resource timing was read, by ${spender(lease.bound) ?? 'the steps before it'}`
            );
          let reply: CdpEvaluateResult | undefined;
          const answered = await boundWait(
            lease.bound,
            'shared-worker audit',
            this.cdp
              .send<unknown>(
                'Runtime.evaluate',
                { expression: RESOURCE_TIMING_JS, returnByValue: true },
                child.sessionId
              )
              .then(value => (reply = value))
          );
          if (!answered)
            throw new Error(
              'it did not answer before the capture reached its bound'
            );
          const entries = reply?.result?.value;
          if (!Array.isArray(entries))
            throw new Error(
              reply?.exceptionDetails?.text ?? 'no resource timing returned'
            );
          const seen = new Set([...captured(child.sessionId)].map(withoutHash));
          // A worker that ran before this capture loaded earlier resources outside it: those are
          // not this capture's. Chrome and this process read the same machine clock.
          lease.audits.set(targetId, {
            missed: (entries as ResourceEntry[])
              .filter(
                entry =>
                  !(typeof entry?.at === 'number' && entry.at < lease.startedAt)
              )
              .map(entry => String(entry?.name))
              .filter(name => !seen.has(withoutHash(name))),
          });
        } catch (error) {
          lease.audits.set(targetId, {
            error: this.noteClosed(error) ? CLOSED_BEFORE : errorMessage(error),
          });
        }
      })
    );
  }

  /** Discover shared workers so a Network capture can attach to the ones its page starts. */
  async discover() {
    if (this.discovery !== 'off' || !this.listening) return;
    this.discovery = 'starting';
    this.cdp.on('*', this.discovered);
    try {
      const own = await this.watch(
        { method: 'Target.getTargetInfo' },
        this.cdp.send('Target.getTargetInfo')
      );
      this.browserContextId = own?.targetInfo?.browserContextId;
    } catch {
      // Without its context id every reported shared worker is listed; none is attached unproven.
    }
    try {
      // Chrome reports every running target before it answers: those ran before this capture.
      this.discovering = true;
      await this.watch(
        { method: 'Target.setDiscoverTargets' },
        this.cdp.send('Target.setDiscoverTargets', { discover: true })
      ).catch(error => {
        this.discovering = false;
        throw error;
      });
      // Discovery already on for this connection reports nothing again: list what runs now.
      const running = await this.watch(
        { method: 'Target.getTargets' },
        this.cdp.send('Target.getTargets')
      ).catch(() => ({ targetInfos: [] }));
      const root = this.cdp.targetInfo?.sessionId;
      for (const targetInfo of running?.targetInfos ?? [])
        this.created({ targetInfo }, root ? { sessionId: root } : {});
      this.discovery = 'on';
    } catch (error) {
      this.discovery = 'unavailable';
      this.fail(error, undefined, 'Target.setDiscoverTargets');
    }
  }

  readonly detached: EventHandler<CdpEventParams['Target.detachedFromTarget']> =
    event => {
      const child = this.children.get(event.sessionId);
      if (child) child.detached = true;
    };

  /**
   * Send `<Domain>.enable` on the child for each domain an active lease wants and nobody sent yet.
   * Sent now; the answers join `answers`.
   */
  enable(child: Child, answers: Promise<unknown>[]) {
    const domains = new Set(
      [...this.leases]
        .filter(lease => lease.active)
        .flatMap(lease => [...lease.domains])
    );
    // A child that is already running (not paused for setup, such as a shared worker)
    // makes requests nobody sees until Network is on: enable it first.
    const ordered = child.waiting
      ? [...domains]
      : [...domains].toSorted(
          (a, b) => Number(b === 'Network') - Number(a === 'Network')
        );
    for (const domain of ordered) {
      if (
        child.enabled.has(domain) ||
        child.unavailable.has(domain) ||
        child.enabling.has(domain)
      )
        continue;
      child.enabling.add(domain);
      answers.push(
        this.cdp
          .send(`${domain}.enable`, {}, child.sessionId)
          .then(
            () => {
              child.enabled.add(domain);
            },
            error => {
              // A closure is named once, by the capture: the child's row only points to it.
              child.unavailable.set(
                domain,
                this.noteClosed(error) ? CLOSED_BEFORE : errorMessage(error)
              );
              this.fail(error, child, domain);
            }
          )
          .finally(() => child.enabling.delete(domain))
      );
    }
  }

  /** Start each active lease's preparation of the child; its first command goes out now. */
  prepare(child: Child, answers: Promise<unknown>[]) {
    for (const lease of this.leases) {
      if (!lease.active || !lease.prepare || child.prepared.has(lease))
        continue;
      child.prepared.add(lease);
      let prepared: Promise<void>;
      try {
        prepared = lease.prepare(child);
      } catch (error) {
        prepared = Promise.reject(error);
      }
      answers.push(prepared.catch(error => this.fail(error, child)));
    }
  }

  /**
   * Sends `call`, which releases a paused child: it is sent even once a capture's bound is spent
   * (a target that attached paused then must not stay paused), and each such capture names it as
   * cleanup sent without waiting for its answer. A call that met the closure is not named: the
   * closure is, once.
   */
  unpause(call: Call, params: object, sessionId?: string) {
    const late = [...this.leases, ...this.released].filter(lease =>
      passed(lease.bound)
    );
    for (const lease of late)
      lease.unanswered.set(
        call,
        boundSpentCall(
          lease.bound,
          {
            phase: 'stop',
            method: call.method,
            ...(call.sessionId ? { sessionId: call.sessionId } : {}),
          },
          BY,
          LATE_RELEASE
        )
      );
    const sent = this.cdp.send(call.method, params, sessionId);
    sent.catch(error => {
      if (closedAt(error) !== undefined)
        for (const lease of late) lease.unanswered.delete(call);
    });
    return sent;
  }

  /** Release the child's debugger pause; a pause that cannot be released is detached instead. */
  async resume(child: Child) {
    child.resumeAttempted = true;
    try {
      await this.unpause(
        {
          method: 'Runtime.runIfWaitingForDebugger',
          sessionId: child.sessionId,
        },
        {},
        child.sessionId
      );
      child.resumeAcknowledged = true;
    } catch (error) {
      this.fail(error, child, 'Runtime.resume');
      // A capture must not retain a debugger pause it could not release.
      // Detach on the parent that owns this flattened child session.
      try {
        await this.unpause(
          { method: 'Target.detachFromTarget', sessionId: child.sessionId },
          { sessionId: child.sessionId },
          child.parentSessionId ?? undefined
        );
        child.detached = true;
      } catch (detachError) {
        this.fail(detachError, child, 'Target.detach');
      }
    }
  }

  /**
   * Set the child up for every active lease, then release its pause. Each setup command goes out
   * at once, in order, on the child's own session, and the resume follows them on that session, so
   * Chrome applies the setup before the child runs; the answers are awaited after the resume. A
   * service worker installing for the first time answers Network.enable only once it runs:
   * awaiting that answer before the resume would hold it paused until the command timed out.
   */
  schedule(child: Child) {
    child.dirty = true;
    if (child.work) return child.work;
    const answers: Promise<unknown>[] = [];
    const task = (async () => {
      try {
        do {
          child.dirty = false;
          // Once every capture's bound is spent no setup is sent; a paused child is still resumed.
          if (this.phase !== 'running' || child.detached || this.spent()) break;
          // A paused child is prepared before its events flow; a running one is observed first.
          if (!child.waiting) this.enable(child, answers);
          this.prepare(child, answers);
          this.enable(child, answers);
          if (!child.recursive) {
            // Mark an attempted recursion so a refused method is not retried for each lease.
            child.recursive = true;
            answers.push(
              this.cdp
                .send('Target.setAutoAttach', AUTO_ATTACH, child.sessionId)
                .catch(error => this.fail(error, child, 'Target'))
            );
          }
          if (child.waiting && !child.resumeAttempted)
            answers.push(this.resume(child));
          await Promise.all(answers.splice(0));
        } while (child.dirty);
      } finally {
        if (child.waiting && !child.resumeAttempted)
          answers.push(this.resume(child));
        await Promise.allSettled(answers);
      }
    })()
      .catch(error => this.fail(error, child))
      .finally(() => {
        child.work = undefined;
        // A new lease can arrive while resume acknowledgement is pending, after
        // the setup loop ended. Its work still belongs to the next setup pass.
        if (child.dirty && this.phase === 'running') void this.schedule(child);
      });
    child.work = task;
    return this.track(task);
  }

  /** The shared worker rows of one Network capture: each worker it saw, once. */
  workerRows(lease: Lease) {
    return [...lease.workers].flatMap(([targetId, existedBeforeCapture]) => {
      const worker = this.sharedWorkers.get(targetId);
      if (!worker) return [];
      const child = this.children.get(worker.sessionId ?? '');
      const audit = lease.audits.get(targetId);
      const reason = sharedWorkerGap(
        worker,
        child,
        existedBeforeCapture,
        audit
      );
      const unrelatedBefore = !worker.related && existedBeforeCapture;
      // Attached while it ran: a request it began before then and never finished stays unseen.
      const unobserved =
        reason ??
        (worker.related &&
        !worker.scriptFailed &&
        !existedBeforeCapture &&
        !worker.observedFromStart
          ? LATE
          : undefined);
      return [
        {
          worker,
          existedBeforeCapture,
          audit,
          reason,
          unrelatedBefore,
          unobserved: worker.related ? unobserved : undefined,
        },
      ];
    });
  }

  /** Related children whose Network setup is unanswered or refused: their requests may be missing. */
  childGaps() {
    return [...this.children.values()].flatMap(child => {
      if (!RELATED_TYPES.includes(child.type) || child.detached) return [];
      const refused = child.unavailable.get('Network');
      if (refused)
        return [{ child, reason: `Network events unavailable: ${refused}` }];
      if (!child.enabled.has('Network'))
        return [
          {
            child,
            reason:
              'its Network setup was unanswered when the window closed: its requests may be missing',
          },
        ];
      return [];
    });
  }

  async acquire(domains: string[], prepare?: Prepare, bound: Bound = {}) {
    const lease: Lease = {
      domains: new Set(domains),
      prepare,
      active: true,
      bound,
      startedAt: Date.now(),
      watching: false,
      workers: new Map(),
      audits: new Map(),
      unanswered: new Map(),
    };
    this.leases.add(lease);
    if (this.phase === 'idle') {
      this.phase = 'running';
      this.starting = this.start();
    }
    // Setup waits for Chrome's answers no later than the caller's bound; what is still
    // unanswered then is named, and the capture goes on with what it has. Once the bound is
    // spent, no further setup call is sent: it would have no time for its answer.
    // A wait that reaches the bound names the call it was waiting for as what spent it.
    const setupWait = 'related-target setup';
    if (
      !(await spending(bound, setupWait, () =>
        within(bound.deadline, this.starting ?? Promise.resolve())
      ))
    ) {
      this.missed(lease, 'setup');
      bound.spentBy ??= setupWait;
    }
    const network = lease.domains.has('Network');
    if (network) {
      const discoveryWait = 'shared-worker discovery';
      if (
        !passed(bound) &&
        !this.closed &&
        !(await spending(bound, discoveryWait, () =>
          within(bound.deadline, this.discover())
        ))
      ) {
        this.missed(lease, 'setup');
        bound.spentBy ??= discoveryWait;
      }
      // Workers still running when this capture begins: listed once, as running before it.
      for (const worker of this.sharedWorkers.values())
        if (!worker.destroyed) lease.workers.set(worker.targetId, true);
      lease.watching = true;
    }
    for (const child of this.children.values()) void this.schedule(child);
    await boundWait(bound, "related targets' domain setup", this.drain());
    let stopped: Promise<void> | undefined;
    return {
      coverage: () => ({
        targets: [...this.children.values()]
          .filter(child => RELATED_TYPES.includes(child.type))
          .map(child => ({
            sessionId: child.sessionId,
            parentSessionId: child.parentSessionId,
            targetId: child.targetId,
            type: child.type,
            url: child.url,
            detached: child.detached,
            initiallyPaused: child.waiting,
            resumeAcknowledged: child.waiting ? child.resumeAcknowledged : null,
            enabledDomains: [...child.enabled].filter(domain =>
              lease.domains.has(domain)
            ),
            unavailableDomains: [...child.unavailable]
              .filter(([domain]) => lease.domains.has(domain))
              .map(([domain, error]) => ({ domain, error })),
          })),
        errors: this.errors,
        relationship: 'selected target and protocol-reported related children',
        initialTargetEventsMayPrecedeAttachment: true,
        newTargetsPausedDuringSetup: true,
        debuggerPauseMayAffectTiming: true,
        sharedAndServiceWorkersRequireProtocolRelationship: true,
        ...(network
          ? {
              sharedWorkerDiscovery: this.discovery,
              // A page cannot hold a shared worker paused while it attaches: a request the worker
              // started before then is missing, and only a completed one shows in its own timing.
              sharedWorkersAttachWhileRunning: true,
              sharedWorkers: this.workerRows(lease).map(row => ({
                targetId: row.worker.targetId,
                url: row.worker.url,
                related: row.worker.related,
                sessionId: row.worker.sessionId,
                existedBeforeCapture: row.existedBeforeCapture,
                captured: row.reason === undefined && !row.unrelatedBefore,
                observedFromStart: row.worker.observedFromStart,
                verified: Boolean(row.audit && !row.audit.error),
                ...(row.reason !== undefined
                  ? { reason: row.reason }
                  : row.unrelatedBefore
                    ? { reason: UNRELATED_BEFORE }
                    : {}),
              })),
            }
          : {}),
      }),
      /** Check attached shared workers' own resource timing against the URLs captured per session. */
      audit: (captured: (sessionId: string) => Iterable<string>) =>
        network ? this.audit(lease, captured) : Promise.resolve(),
      /** Related sources still being set up: their requests may not be visible yet. */
      settling: () =>
        network
          ? [...this.sharedWorkers.values()].filter(worker => worker.settingUp)
              .length +
            [...this.children.values()].filter(
              child =>
                RELATED_TYPES.includes(child.type) &&
                !child.detached &&
                child.enabling.has('Network')
            ).length
          : 0,
      /**
       * Related sources whose requests this capture could not all observe: a child whose Network
       * setup is unanswered or refused, and a related shared worker attached after it started
       * running or not at all. A window with one is not proven settled.
       */
      unobserved: (): UnobservedSource[] => {
        if (!network) return [];
        const rows = new Map<string, UnobservedSource>();
        for (const { child, reason } of this.childGaps())
          rows.set(child.targetId, {
            targetId: child.targetId,
            type: child.type,
            url: child.url,
            reason,
          });
        for (const row of this.workerRows(lease))
          if (row.unobserved)
            rows.set(row.worker.targetId, {
              targetId: row.worker.targetId,
              type: 'shared_worker',
              url: row.worker.url,
              reason: row.unobserved,
            });
        return [...rows.values()];
      },
      /** Every shared worker of this capture whose requests it does not hold in full. */
      sharedWorkersNotCaptured: (): SharedWorkerGap[] =>
        network
          ? this.workerRows(lease).flatMap(row =>
              row.reason === undefined
                ? []
                : [
                    {
                      targetId: row.worker.targetId,
                      url: row.worker.url,
                      reason: row.reason,
                      ...(row.audit?.missed?.length
                        ? { missed: row.audit.missed }
                        : {}),
                    },
                  ]
            )
          : [],
      /**
       * Release this lease; waits for setup and cleanup answers no later than the caller's bound.
       * A cleanup call still unanswered then is named among `unanswered()`.
       */
      stop: () =>
        (stopped ??= (async () => {
          // The connection closed: Chrome dropped what it set up, so no cleanup call is sent.
          this.closed ??= bound.closed;
          const spent = passed(bound);
          const releasing = this.release(lease);
          if (!spent && (await within(bound.deadline, releasing)))
            return this.closedInto(bound);
          void releasing.catch(error => this.fail(error));
          this.released.add(lease);
          // The bound is spent: the cleanup calls not sent yet go out now, all at once and none
          // awaited, so each is on the connection before the caller closes it (the tab must not
          // keep auto-attach or discovery on). Each call still unanswered is named: one sent
          // before the bound as unanswered, one written now as given no time.
          const written = lease.cleanup ? this.flush(lease.cleanup) : [];
          this.missed(lease, 'stop');
          this.quiet = this.phase !== 'running';
          if (!written.length) return this.closedInto(bound);
          // A call the connection did not write fails at once: named as not sent, or (it was
          // closed) left to the one closure the bound records.
          for (const { call, sent } of written)
            sent.catch(error => {
              // Recorded by post() as the connection's one closure; the call's row went with it.
              if (closedAt(error) !== undefined) return;
              if (!notSent(error) || !lease.unanswered.has(call)) return;
              lease.unanswered.set(
                call,
                notSentCall(
                  bound,
                  {
                    phase: 'stop',
                    method: call.method,
                    ...(call.sessionId ? { sessionId: call.sessionId } : {}),
                  },
                  BY,
                  errorMessage(error)
                )
              );
            });
          // One turn of the event loop, so each such failure is named before the rows are read;
          // no answer is waited for.
          await new Promise(resolve => setImmediate(resolve));
          this.closedInto(bound);
        })()),
      /** Setup and cleanup calls Chrome had not answered when this capture reached its bound. */
      unanswered: (): UnansweredCall[] => [...lease.unanswered.values()],
    };
  }

  async start() {
    if (
      this.cdp.targetInfo?.type === 'browser' ||
      this.cdp.targetInfo?.type === 'tab'
    ) {
      this.fail(
        new Error(
          'Related event capture needs a selected page or worker target; browser-wide auto-attach is not permitted'
        )
      );
    } else if (
      this.cdp.targetInfo?.frameId ||
      this.cdp.targetInfo?.type === 'session'
    ) {
      this.fail(
        new Error(
          'Related event capture needs a direct page, iframe or worker target connection; a scoped view cannot prove descendant-only event ownership'
        )
      );
    } else {
      this.cdp.on('Target.attachedToTarget', this.attached);
      this.cdp.on('Target.detachedFromTarget', this.detached);
      this.listening = true;
      this.rootAttached = true;
      try {
        await this.watch(
          { method: 'Target.setAutoAttach' },
          this.cdp.send('Target.setAutoAttach', AUTO_ATTACH)
        );
      } catch (error) {
        this.fail(error);
      }
    }
  }

  release(lease: Lease): Promise<void> {
    lease.active = false;
    lease.watching = false;
    this.leases.delete(lease);
    if (!this.leases.size) {
      this.phase = 'stopping';
      lease.cleanup = this.ending ??= { plan: () => this.closeSteps() };
      return (this.closing ??= this.close(this.ending));
    }
    const cleanup: Cleanup = { plan: () => this.disableSteps() };
    lease.cleanup = cleanup;
    return this.track(
      (async () => {
        // Do not wait on pending here: this release task is itself tracked.
        await Promise.allSettled(
          [...this.children.values()].flatMap(child =>
            child.work ? [child.work] : []
          )
        );
        await this.sendInTurn(cleanup);
      })().catch(error => this.fail(error))
    );
  }

  /**
   * The controller's close calls, in order: children stop deepest-first (root detachment cannot
   * strand child setup work), shared workers attached on demand are detached, then discovery and
   * the root's auto-attach are turned off.
   */
  closeSteps(): Step[] {
    const off = {
      autoAttach: false,
      waitForDebuggerOnStart: false,
      flatten: true,
    };
    return [
      ...[...this.children.values()]
        .reverse()
        .filter(child => child.recursive && !child.detached)
        .map(child => ({
          call: { method: 'Target.setAutoAttach', sessionId: child.sessionId },
          params: off,
          session: child.sessionId,
          child,
          domain: 'Target.cleanup',
          // A child detached by an earlier step needs no call of its own.
          needed: () => !child.detached,
        })),
      ...[...this.sharedWorkers.values()].flatMap(worker => {
        const child = this.children.get(worker.sessionId ?? '');
        return !child || child.detached
          ? []
          : [
              {
                call: {
                  method: 'Target.detachFromTarget',
                  sessionId: child.sessionId,
                },
                params: { sessionId: child.sessionId },
                child,
                domain: 'Target.detach',
                needed: () => !child.detached,
                after: (accepted: boolean) => {
                  if (accepted) child.detached = true;
                },
              },
            ];
      }),
      ...(this.discovering
        ? [
            {
              call: { method: 'Target.setDiscoverTargets' },
              params: { discover: false },
              domain: 'Target.cleanup',
            },
          ]
        : []),
      ...(this.rootAttached
        ? [
            {
              call: { method: 'Target.setAutoAttach' },
              params: off,
              domain: 'Target.cleanup',
            },
          ]
        : []),
    ];
  }

  async close(cleanup: Cleanup) {
    await this.drain();
    await this.sendInTurn(cleanup);
    // Detachment may deliver a late paused child; release it before removing handlers.
    await this.drain();
    if (this.listening) {
      this.cdp.off('Target.attachedToTarget', this.attached);
      this.cdp.off('Target.detachedFromTarget', this.detached);
    }
    if (this.discovery !== 'off') this.cdp.off('*', this.discovered);
    this.phase = 'stopped';
  }
}

/**
 * Observe supported domains on related child targets. Stop releases this lease, preserving other
 * owners. `bound` is the caller's (shared with its other waits): setup and stop wait for answers
 * no later than its deadline, and a wait that reaches it names itself there as what spent it.
 */
export async function observeTargetEvents(
  cdp: TargetEventSession,
  domains = ['Network'],
  prepare?: Prepare,
  bound: Bound = {}
) {
  if (cdp.targetEventController && !cdp.targetEventController.owns(cdp))
    cdp.targetEventController = undefined;
  if (cdp.targetEventController?.closing)
    await cdp.targetEventController.closing;
  if (
    !cdp.targetEventController ||
    cdp.targetEventController.phase === 'stopped'
  )
    cdp.targetEventController = new TargetEventController(cdp);
  return cdp.targetEventController.acquire(domains, prepare, bound);
}
