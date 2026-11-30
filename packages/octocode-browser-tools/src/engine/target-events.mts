import type { EventHandler, Session } from './cdp-connection.mjs';
import type { CdpEventParams } from './cdp-types.mjs';
import { errorMessage } from './error-message.mjs';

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
type Lease = { domains: Set<string>; prepare?: Prepare; active: boolean };
type Child = RelatedTarget & {
  waiting: boolean;
  resumeAttempted: boolean;
  resumeAcknowledged: boolean;
  detached: boolean;
  recursive: boolean;
  enabled: Set<string>;
  unavailable: Map<string, string>;
  prepared: Set<Lease>;
  work?: Promise<void>;
  dirty: boolean;
};
export type TargetEventSession = Session & {
  targetEventController?: TargetEventController;
};

/** One owner for child attachment and debugger pause/resume; captures and emulation hold independent leases. */
class TargetEventController {
  readonly errors: Failure[] = [];
  readonly children = new Map<string, Child>();
  readonly leases = new Set<Lease>();
  readonly pending = new Set<Promise<void>>();
  phase: 'idle' | 'running' | 'stopping' | 'stopped' = 'idle';
  closing?: Promise<void>;
  starting?: Promise<void>;
  rootAttached = false;
  listening = false;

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
    const message = errorMessage(error);
    this.errors.push({
      ...(child
        ? { targetId: child.targetId, sessionId: child.sessionId }
        : {}),
      ...(domain ? { domain } : {}),
      error: message,
    });
    process.stdout.write(
      `[FINDING] TARGET_EVENT_COVERAGE_UNAVAILABLE ${domain ?? 'Target'} ${message}\n`
    );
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

  readonly detached: EventHandler<CdpEventParams['Target.detachedFromTarget']> =
    event => {
      const child = this.children.get(event.sessionId);
      if (child) child.detached = true;
    };

  schedule(child: Child) {
    child.dirty = true;
    if (child.work) return child.work;
    const task = Promise.resolve()
      .then(async () => {
        try {
          do {
            child.dirty = false;
            if (this.phase !== 'running' || child.detached) break;
            for (const lease of this.leases) {
              if (!lease.active || !lease.prepare || child.prepared.has(lease))
                continue;
              child.prepared.add(lease);
              try {
                await lease.prepare(child);
              } catch (error) {
                this.fail(error, child);
              }
              if (this.phase !== 'running' || child.detached) break;
            }
            const domains = new Set(
              [...this.leases]
                .filter(lease => lease.active)
                .flatMap(lease => [...lease.domains])
            );
            for (const domain of domains) {
              if (this.phase !== 'running' || child.detached) break;
              if (child.enabled.has(domain) || child.unavailable.has(domain))
                continue;
              try {
                await this.cdp.send(`${domain}.enable`, {}, child.sessionId);
                child.enabled.add(domain);
              } catch (error) {
                child.unavailable.set(domain, errorMessage(error));
                this.fail(error, child, domain);
              }
            }
            if (
              this.phase === 'running' &&
              !child.detached &&
              !child.recursive
            ) {
              // Mark an attempted recursion so a refused method is not retried for each lease.
              child.recursive = true;
              try {
                await this.cdp.send(
                  'Target.setAutoAttach',
                  AUTO_ATTACH,
                  child.sessionId
                );
              } catch (error) {
                this.fail(error, child, 'Target');
              }
            }
          } while (child.dirty);
        } finally {
          if (child.waiting && !child.resumeAttempted) {
            child.resumeAttempted = true;
            try {
              await this.cdp.send(
                'Runtime.runIfWaitingForDebugger',
                {},
                child.sessionId
              );
              child.resumeAcknowledged = true;
            } catch (error) {
              this.fail(error, child, 'Runtime.resume');
              // A capture must not retain a debugger pause it could not release.
              // Detach on the parent that owns this flattened child session.
              try {
                await this.cdp.send(
                  'Target.detachFromTarget',
                  { sessionId: child.sessionId },
                  child.parentSessionId ?? undefined
                );
                child.detached = true;
              } catch (detachError) {
                this.fail(detachError, child, 'Target.detach');
              }
            }
          }
        }
      })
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

  async acquire(domains: string[], prepare?: Prepare) {
    const lease: Lease = { domains: new Set(domains), prepare, active: true };
    this.leases.add(lease);
    if (this.phase === 'idle') {
      this.phase = 'running';
      this.starting = this.start();
    }
    await this.starting;
    for (const child of this.children.values()) void this.schedule(child);
    await this.drain();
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
      }),
      stop: () => (stopped ??= this.release(lease)),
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
        await this.cdp.send('Target.setAutoAttach', AUTO_ATTACH);
      } catch (error) {
        this.fail(error);
      }
    }
  }

  release(lease: Lease): Promise<void> {
    lease.active = false;
    this.leases.delete(lease);
    if (!this.leases.size) {
      this.phase = 'stopping';
      return (this.closing ??= this.close());
    }
    return this.track(
      (async () => {
        // Do not wait on pending here: this release task is itself tracked.
        await Promise.allSettled(
          [...this.children.values()].flatMap(child =>
            child.work ? [child.work] : []
          )
        );
        for (const child of this.children.values()) {
          if (child.detached) continue;
          for (const domain of child.enabled) {
            if (this.wanted(domain)) continue;
            try {
              await this.cdp.send(`${domain}.disable`, {}, child.sessionId);
            } catch (error) {
              this.fail(error, child, domain);
            }
            child.enabled.delete(domain);
            if (this.wanted(domain)) void this.schedule(child);
          }
        }
      })().catch(error => this.fail(error))
    );
  }

  async close() {
    await this.drain();
    // Children stop deepest-first; root detachment cannot strand child setup work.
    for (const child of [...this.children.values()].reverse()) {
      if (!child.recursive || child.detached) continue;
      try {
        await this.cdp.send(
          'Target.setAutoAttach',
          { autoAttach: false, waitForDebuggerOnStart: false, flatten: true },
          child.sessionId
        );
      } catch (error) {
        this.fail(error, child, 'Target.cleanup');
      }
    }
    if (this.rootAttached) {
      try {
        await this.cdp.send('Target.setAutoAttach', {
          autoAttach: false,
          waitForDebuggerOnStart: false,
          flatten: true,
        });
      } catch (error) {
        this.fail(error, undefined, 'Target.cleanup');
      }
    }
    // Detachment may deliver a late paused child; release it before removing handlers.
    await this.drain();
    if (this.listening) {
      this.cdp.off('Target.attachedToTarget', this.attached);
      this.cdp.off('Target.detachedFromTarget', this.detached);
    }
    this.phase = 'stopped';
  }
}

/** Observe supported domains on related child targets. Stop releases this lease, preserving other owners. */
export async function observeTargetEvents(
  cdp: TargetEventSession,
  domains = ['Network'],
  prepare?: Prepare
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
  return cdp.targetEventController.acquire(domains, prepare);
}
