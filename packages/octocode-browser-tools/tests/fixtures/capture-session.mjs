// A fake page session for capture-bound tests. It answers every call except the ones
// `silent(method, params, sessionId)` names, which it never answers (as a hung renderer does). Like
// the real connection, a call sent with `timeoutMs` fails with a CDP timeout when no answer came by
// then: a silent call always, an answered one when Chrome takes `latencyMs` (default 0) or longer.
// Loading the page optionally starts a shared worker (`sharedWorker`; attaching to it announces its
// session first, as Chrome does) and throws one exception in a script with a source map
// (`exception`). As in Chrome, a script is announced (scriptParsed) while
// Debugger is on, and Debugger.enable replays the scripts of the document the tab holds. Before
// the check the tab holds a blank document, or (`reload`) the page loaded earlier, whose script
// the new load parses again under a new id, or (`previous`) another document with OLD_SCRIPT
// (frame `old`), whose map Chrome never loads. `load: false` keeps the page from firing load.
// Like the real connection, `close(reason)` ends it: every call still unanswered (one Chrome is
// still taking `latencyMs` to answer included) fails, a call sent after that is not written (it is
// missing from `sent` and `calls`) and fails marked `notSent`, and each such error carries
// `connectionClosed`, when the connection closed, and `closedBy`, what first closed it
// (`closeReason`, default 'Session closed'). `closeOn(method, params, sessionId)` closes it when
// that call is sent (Chrome went away while handling it); `closeAfterLoad` closes it once the page
// loaded (during the capture's window). `answers(method, params)` gives a call's answer (undefined:
// the page's own); every call, answered there or not, is held, closed on and listed the same way.
// Each entry of `calls` records when it was sent (`at`).
// `lateWorker` plays a dedicated worker that was still attaching when the page's auto-attach was
// turned off: Chrome delivers it, paused (waitingForDebugger), as that call is written. Given as
// `(method, params, sessionId) => boolean`, the worker attaches as that call is written instead.
// `pausedWorkerAfterMs` plays a dedicated worker the page starts that long after the run's start:
// Chrome delivers it paused (waitingForDebugger) to the root session. The session then stamps that
// start as `runStartedAt`, as the runner does, so the check's bound and the worker count from one
// instant.
// `fetches` lists requests the loaded page makes: while Fetch is on, Chrome pauses each one
// (Fetch.requestPaused, patterns not matched: as with a catch-all pattern) before it is sent, so
// a recipe's fixture answers it (Fetch.fulfillRequest) or lets it through (Fetch.continueRequest).
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

export const PAGE = 'http://app.test/';
export const SCRIPT = `${PAGE}app.js`;
export const SHARED = `${PAGE}shared.js`;
export const OLD_SCRIPT = `${PAGE}old.js`;
const WORKER = 'SHARED-WORKER-TARGET';
const WORKER_SESSION = 'SHARED-WORKER-SESSION';
export const LATE_WORKER_SESSION = 'LATE-WORKER-SESSION';
export const PAUSED_WORKER_SESSION = 'PAUSED-WORKER-SESSION';

/**
 * Run one trial on its own clock. Advance one millisecond at a time and let
 * callbacks and I/O run between ticks. Keep setImmediate and the test runner's
 * watchdog real, so a stalled trial still fails on a busy machine.
 */
export async function onMockedClock(t, work) {
  t.mock.timers.enable({
    apis: ['setTimeout', 'setInterval', 'Date'],
    now: Date.now(),
  });
  try {
    let done = false;
    const settled = () => {
      done = true;
    };
    const running = work();
    running.then(settled, settled);
    while (!done) {
      t.mock.timers.tick(1);
      await new Promise(resolve => setImmediate(resolve));
    }
    return running;
  } finally {
    t.mock.timers.reset();
  }
}

/**
 * The page session; `sent` lists every method in the order it was sent, `calls` each call with its
 * params and session.
 */
export function session(
  outputDir,
  {
    silent = () => false,
    sharedWorker,
    exception,
    reload,
    previous,
    load: fireLoad = true,
    latencyMs = 0,
    closeOn = () => false,
    closeAfterLoad = false,
    closeReason = 'Session closed',
    answers = () => undefined,
    lateWorker = false,
    pausedWorkerAfterMs,
    fetches = [],
  } = {}
) {
  const handlers = new Map();
  const sent = [];
  const calls = [];
  /** Calls written and not answered yet: the real connection fails each when it closes. */
  const unanswered = new Set();
  let closedAt;
  let closedBy;
  const closedError = (message, written) =>
    Object.assign(new Error(message), {
      connectionClosed: closedAt,
      closedBy,
      ...(written ? {} : { notSent: true }),
    });
  const close = (reason = closeReason) => {
    if (closedAt !== undefined) return;
    closedAt = Date.now();
    closedBy = reason;
    for (const fail of [...unanswered]) fail(closedError(reason, true));
    unanswered.clear();
    handlers.clear();
  };
  /** Chrome takes `latencyMs` to answer; the connection closing first fails the call. */
  const answering = () =>
    new Promise((resolve, reject) => {
      const fail = error => {
        clearTimeout(timer);
        unanswered.delete(fail);
        reject(error);
      };
      unanswered.add(fail);
      const timer = setTimeout(() => {
        unanswered.delete(fail);
        resolve();
      }, latencyMs);
    });
  /** A call Chrome does not answer (by `timeoutMs`, if given): pending until then or the close. */
  const hang = (method, timeoutMs) =>
    new Promise((_, reject) => {
      const fail = error => {
        clearTimeout(timer);
        unanswered.delete(fail);
        reject(error);
      };
      unanswered.add(fail);
      const timer =
        timeoutMs === undefined
          ? undefined
          : setTimeout(
              () =>
                fail(new Error(`CDP timeout (${timeoutMs}ms) for: ${method}`)),
              timeoutMs
            );
    });
  const emit = (event, params) => {
    for (const fn of handlers.get(event) ?? []) fn(params, {});
    for (const fn of handlers.get('*') ?? []) fn(event, params, {});
  };
  const script = (scriptId, url, sourceMapURL, frameId) => ({
    scriptId,
    url,
    sourceMapURL,
    ...(frameId ? { executionContextAuxData: { frameId } } : {}),
  });
  // The scripts of the document the tab holds now.
  let live = [
    ...(previous ? [script('s0', OLD_SCRIPT, 'old.js.map', 'old')] : []),
    ...(reload ? [script('s1', SCRIPT, 'app.js.map')] : []),
  ];
  let debuggerOn = false;
  let fetchOn = false;
  let lateDelivered = false;
  const load = () => {
    emit('Network.requestWillBeSent', {
      requestId: 'doc',
      loaderId: 'doc',
      frameId: 'main',
      type: 'Document',
      request: { url: PAGE, method: 'GET' },
      timestamp: 1,
    });
    emit('Network.responseReceived', {
      requestId: 'doc',
      type: 'Document',
      response: { status: 200, mimeType: 'text/html' },
    });
    emit('Network.loadingFinished', { requestId: 'doc' });
    if (sharedWorker) {
      // new SharedWorker('/shared.js'): the target appears, then the page announces its script.
      emit('Target.targetCreated', {
        targetInfo: { targetId: WORKER, type: 'shared_worker', url: SHARED },
      });
      emit('Network.requestWillBeSent', {
        requestId: WORKER,
        loaderId: '',
        frameId: 'main',
        type: 'Other',
        request: { url: SHARED, method: 'GET' },
        timestamp: 1,
      });
    }
    live =
      exception || reload
        ? [script(reload ? 's2' : 's1', SCRIPT, 'app.js.map')]
        : [];
    if (debuggerOn)
      for (const parsed of live) emit('Debugger.scriptParsed', parsed);
    if (fetchOn)
      fetches.forEach((url, index) =>
        emit('Fetch.requestPaused', {
          requestId: `fetch-${index}`,
          frameId: 'main',
          resourceType: 'Fetch',
          request: { url, method: 'GET' },
        })
      );
    if (exception)
      emit('Runtime.exceptionThrown', {
        timestamp: Date.now(),
        exceptionDetails: {
          text: 'Uncaught Error: boom',
          stackTrace: {
            callFrames: [
              {
                scriptId: reload ? 's2' : 's1',
                url: SCRIPT,
                lineNumber: 0,
                columnNumber: 5,
              },
            ],
          },
        },
      });
    if (fireLoad) emit('Page.loadEventFired', {});
    if (closeAfterLoad) setImmediate(close);
  };
  const runStartedAt =
    pausedWorkerAfterMs === undefined ? undefined : Date.now();
  if (runStartedAt !== undefined)
    setTimeout(() => {
      if (closedAt !== undefined) return;
      emit('Target.attachedToTarget', {
        sessionId: PAUSED_WORKER_SESSION,
        targetInfo: {
          targetId: 'PAUSED-WORKER-TARGET',
          type: 'worker',
          url: `${PAGE}paused-worker.js`,
        },
        waitingForDebugger: true,
      });
    }, pausedWorkerAfterMs).unref();
  return {
    ...(runStartedAt !== undefined && { runStartedAt }),
    outputDir,
    sent,
    calls,
    targetInfo: { url: 'about:blank', type: 'page' },
    close,
    closed: () => closedAt !== undefined,
    on(event, fn) {
      if (!handlers.has(event)) handlers.set(event, new Set());
      handlers.get(event).add(fn);
    },
    off(event, fn) {
      handlers.get(event)?.delete(fn);
    },
    async send(method, params = {}, sessionId, { timeoutMs } = {}) {
      if (closedAt !== undefined)
        throw closedError('Session already closed', false);
      sent.push(method);
      calls.push({ method, params, sessionId, at: Date.now() });
      if (closeOn(method, params, sessionId)) {
        const reply = hang(method);
        close();
        return reply;
      }
      if (
        !lateDelivered &&
        (typeof lateWorker === 'function'
          ? lateWorker(method, params, sessionId)
          : lateWorker &&
            method === 'Target.setAutoAttach' &&
            params.autoAttach === false &&
            !sessionId)
      ) {
        lateDelivered = true;
        emit('Target.attachedToTarget', {
          sessionId: LATE_WORKER_SESSION,
          targetInfo: {
            targetId: 'LATE-WORKER-TARGET',
            type: 'worker',
            url: `${PAGE}late-worker.js`,
          },
          waitingForDebugger: true,
        });
      }
      const silenced = silent(method, params, sessionId);
      if (timeoutMs !== undefined && (silenced || latencyMs >= timeoutMs))
        return hang(method, timeoutMs);
      if (silenced) return hang(method);
      if (latencyMs) await answering();
      const answer = answers(method, params);
      if (answer !== undefined) return answer;
      if (method === 'Page.navigate') {
        setImmediate(load);
        return { frameId: 'main' };
      }
      if (
        method === 'Target.attachToTarget' &&
        sharedWorker &&
        params.targetId === WORKER
      ) {
        emit('Target.attachedToTarget', {
          sessionId: WORKER_SESSION,
          targetInfo: { targetId: WORKER, type: 'shared_worker', url: SHARED },
          waitingForDebugger: false,
        });
        return { sessionId: WORKER_SESSION };
      }
      if (method === 'Debugger.enable' && !debuggerOn) {
        debuggerOn = true;
        for (const parsed of live) emit('Debugger.scriptParsed', parsed);
      }
      if (method === 'Debugger.disable') debuggerOn = false;
      if (method === 'Fetch.enable') fetchOn = true;
      if (method === 'Fetch.disable') fetchOn = false;
      if (method === 'Network.loadNetworkResource' && params.frameId === 'old')
        return hang(method);
      return {};
    },
  };
}

/**
 * The same session with what dev-check reads after its window answered: the page's state
 * (`complete`, or `interactive` while the page never fires load), its URL and title, and a
 * screenshot.
 */
export function devCheckSession(outputDir, options, saved) {
  const readyState = options?.load === false ? 'interactive' : 'complete';
  const page = (method, params) => {
    if (method === 'Page.captureScreenshot')
      return { data: Buffer.from('png').toString('base64') };
    if (method !== 'Runtime.evaluate') return undefined;
    const expression = String(params?.expression);
    if (expression === 'document.readyState')
      return { result: { value: readyState } };
    if (expression.includes('location.href'))
      return { result: { value: { url: PAGE, title: 'app' } } };
    return undefined;
  };
  const cdp = session(outputDir, {
    ...options,
    // Answers the caller gives (`options.answers`) come after the page's own.
    answers: (method, params) =>
      page(method, params) ?? options?.answers?.(method, params),
  });
  cdp.saveArtifact = (name, data) => {
    const file = join(outputDir, name);
    writeFileSync(file, JSON.stringify(data));
    if (name === 'dev-check.json') saved.report = data;
    return { file };
  };
  return cdp;
}

/** Runs `body` with tagged stdout lines collected and a scratch output dir. */
export async function captured(t, body) {
  const lines = [];
  t.mock.method(console, 'log', (...items) => lines.push(items.join(' ')));
  const write = process.stdout.write;
  process.stdout.write = (chunk, ...rest) =>
    String(chunk).startsWith('[')
      ? (lines.push(String(chunk).trimEnd()), true)
      : write.call(process.stdout, chunk, ...rest);
  const dir = mkdtempSync(join(tmpdir(), 'octo-capture-'));
  try {
    return { ...(await body(dir)), lines };
  } finally {
    process.stdout.write = write;
    t.mock.restoreAll();
    rmSync(dir, { recursive: true, force: true });
  }
}

/** Sets each env entry for the test and removes it after. */
export function withEnv(t, env) {
  for (const [key, value] of Object.entries(env)) {
    process.env[key] = value;
    t.after(() => delete process.env[key]);
  }
}
