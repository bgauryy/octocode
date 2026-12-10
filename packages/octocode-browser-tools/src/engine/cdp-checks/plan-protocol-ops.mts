// Protocol-level plan steps: raw CDP commands, protocol inventory, event listeners and IO streams.
// Each op takes the plan run state and the current step { step, index, timeout, row, target }.
import { openSync, writeSync, closeSync } from 'node:fs';
import { stageSave } from './plan-save.mjs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { jsonPointer } from './plan-validate.mjs';
import { exceptionMessage, waitCondition } from './plan-condition.mjs';
import { setTimeout as sleep } from 'node:timers/promises';
import type { Handler, Payload, Session } from '../cdp-connection.mjs';
import { gateCdpCall, trySchema } from '../cdp-schema.mjs';
import { BrowserHub, CdpRouter } from '../cdp-scope.mjs';
import { connectCDP } from '../cdp-connection.mjs';
import { cdpHttp } from '../engine-io.mjs';
import {
  isPipeOnlyMethod,
  persistentAction,
  sendChromeHostCommand,
} from '../chrome-host-client.mjs';
import { errorMessage } from '../error-message.mjs';
import type {
  EventStream,
  PendingListener,
  PlanOp,
  PlanScope,
  PlanState,
  StepContext,
} from './plan-types.mjs';

/** Prints an artifact line and its lossless artifact-query continuation. */
export function logQueryContinuation(
  log: (line: string) => void,
  label: string,
  file: string
) {
  log(`[ARTIFACT] ${label} ${file}`);
  log(
    `[NEXT] ${JSON.stringify({
      continue: {
        command: process.execPath,
        args: [
          fileURLToPath(new URL('../artifact-query.mjs', import.meta.url)),
          '--file',
          file,
          '--format',
          'text',
        ],
      },
    })}`
  );
}

function writeAll(fd: number, bytes: Buffer) {
  for (let at = 0; at < bytes.length;)
    at += writeSync(fd, bytes, at, bytes.length - at);
}

async function readChunks(
  fd: number,
  handle: string,
  { step, row, target }: StepContext
) {
  for (;;) {
    const chunk = await target.send('IO.read', {
      handle,
      size: step.size ?? 65536,
    });
    const index = row.chunks ?? 0; // readStream starts the count at 0
    row.chunks = index + 1;
    writeAll(fd, Buffer.from(`${JSON.stringify({ index, ...chunk })}\n`));
    if (chunk.eof) {
      row.complete = true;
      return;
    }
  }
}

// Cleanup has its own bounded deadline, even if the step timed out.
async function closeStream(
  connection: Session,
  handle: string,
  { step, row, target }: StepContext
) {
  if (step.close === false) return null;
  try {
    await connection.send('IO.close', { handle }, target.targetInfo.sessionId, {
      timeoutMs: 1000,
    });
    return null;
  } catch (error) {
    row.cleanupError = errorMessage(error);
    return error;
  }
}

async function readStream(state: PlanState, current: StepContext) {
  const { index, row } = current;
  const handle = state.resolveParams(current.step.handle);
  if (typeof handle !== 'string')
    throw new Error('Stream reference is not a handle');
  const file = join(state.cdp.outputDir, `stream-${index + 1}.jsonl`),
    fd = openSync(file, 'wx', 0o600);
  row.artifact = file;
  row.chunks = 0;
  row.complete = false;
  let readFailed = false,
    readError: unknown;
  try {
    await readChunks(fd, handle, current);
  } catch (error) {
    readFailed = true;
    readError = error;
  }
  const currentSid = current.target.targetInfo.sessionId;
  const owner =
    (currentSid ? state.sessionOwners.get(currentSid) : undefined) ??
    state.connection;
  const cleanupError = await closeStream(owner, handle, current);
  closeSync(fd);
  logQueryContinuation(state.log, 'STREAM', file);
  if (readFailed) throw readError;
  if (cleanupError) throw cleanupError;
}

/** The runner's --port: the browser whose installed schema validates raw calls. */
const portArgument = () => {
  const at = process.argv.indexOf('--port');
  return at < 0 ? undefined : process.argv[at + 1];
};

/** The page-method hint when a raw cdp call fell back to the browser because no single tab was chosen. */
function fallbackHint(pages: unknown) {
  if (typeof pages !== 'number') return undefined;
  const why = pages
    ? `${pages} tabs are open and none is selected`
    : 'no tab is open';
  return `${why}, so this ran on the browser target; page methods need connection.target (see tabs) or connection.newTab`;
}

const hubs = new WeakMap<PlanState, BrowserHub>();
const routers = new WeakMap<PlanScope, CdpRouter>();

/** The router of one target: page lane per target, one browser connection per run (opened on first use). */
async function routerFor(state: PlanState, target: PlanScope) {
  const known = routers.get(target);
  if (known) return known;
  const port = portArgument(),
    portNumber = port ?? '9222';
  const commandMs = state.plan.commandMs ?? state.plan.waitMs ?? 8000;
  let hub = hubs.get(state);
  if (!hub) {
    hub = new BrowserHub(async () => {
      const version = await cdpHttp(Number(portNumber), '/json/version');
      const url: unknown = version?.webSocketDebuggerUrl;
      if (typeof url !== 'string')
        throw new Error(
          `Chrome on port ${portNumber} gave no browser WebSocket URL`
        );
      const connection = await connectCDP(url, {
        targetInfo: { type: 'browser' },
        timeoutMs: commandMs,
      });
      const scoped = state.bindConnection(connection);
      state.browserConnection = connection;
      return {
        send: (method, params) => scoped.send(method, params),
        close: () => connection.close(),
      };
    });
    hubs.set(state, hub);
  }
  const { schema } = await trySchema(port);
  const router = new CdpRouter({
    schema,
    page: (method, params) => target.send(method, params),
    pageIsBrowser: target.targetInfo.type === 'browser',
    pageHint: fallbackHint(target.targetInfo.ambiguousPages),
    hub,
    version: async () => {
      const info = await cdpHttp(Number(portNumber), '/json/version').catch(
        () => undefined
      );
      return typeof info?.Browser === 'string' ? info.Browser : undefined;
    },
    log: state.log,
  });
  routers.set(target, router);
  return router;
}

/** Closes the browser connection a run opened for scope routing. */
export function closeRouting(state: PlanState) {
  hubs.get(state)?.close();
  hubs.delete(state);
}

/** Plan-level `enable`: the domains every step may rely on, enabled before step 1. */
export async function enablePlanDomains(state: PlanState) {
  if (!state.plan.enable?.length) return;
  const router = await routerFor(state, state.cdp);
  const { enabled, notes } = await router.enable(state.plan.enable);
  state.log(`[NOTE] plan enabled: ${enabled.join(', ') || 'nothing new'}`);
  for (const note of notes) state.log(`[NOTE] ${note}`);
}

/** Activate one installed subscription; unavailable domains remain disclosed on that listener. */
export async function enableListener(
  state: PlanState,
  { stream, row }: Pick<PendingListener, 'stream' | 'row'>
) {
  let note: string | undefined;
  try {
    const events = await (
      await routerFor(state, stream.target)
    ).ensureEvents(stream.event);
    if (events.enabled.length) row.enabled = events.enabled;
    note = events.note;
  } catch (error) {
    note = `${stream.event}: enabling its domain failed: ${errorMessage(error)}`;
  }
  if (note) row.note = note;
  if (note && note !== stream.activationNote) state.log(`[WARNING] ${note}`);
  stream.activationNote = note;
}

async function listen(
  state: PlanState,
  { step, row, target, timeout }: StepContext
) {
  const { id, event } = step;
  if (id === undefined || event === undefined)
    throw new Error('listen needs id and event'); // validatePlan requires both
  const file = join(state.cdp.outputDir, `events-${id}.jsonl`),
    fd = openSync(file, 'wx', 0o600);
  const handler: Handler = (params, meta: { sessionId?: string } = {}) => {
    if (
      event === 'Target.attachedToTarget' &&
      typeof params.sessionId === 'string'
    ) {
      const targetSid = target.targetInfo.sessionId;
      state.sessionOwners.set(
        params.sessionId,
        (targetSid ? state.sessionOwners.get(targetSid) : undefined) ??
          state.connection
      );
    }
    writeAll(
      fd,
      Buffer.from(
        `${JSON.stringify({
          at: new Date().toISOString(),
          params,
          sessionId: meta.sessionId ?? null,
        })}\n`
      )
    );
    stream.observed++;
    if (
      Object.entries(step.where || {}).every(
        ([path, expected]) => jsonPointer(params, path) === expected
      )
    ) {
      stream.matched++;
      stream.last = params;
    }
  };
  const stream: EventStream = {
    target,
    file,
    fd,
    observed: 0,
    matched: 0,
    last: undefined,
    event,
    handler,
  };
  row.artifact = file;
  try {
    target.on(event, handler);
    state.streams.set(id, stream);
    row.status = 'pending';
    state.pendingListeners.push({
      stream,
      row,
      deadline: Date.parse(row.startedAt) + timeout,
    });
  } catch (error) {
    target.off(event, handler);
    closeSync(fd);
    throw error;
  }
}

async function waitEvent(
  state: PlanState,
  { step, timeout, row }: StepContext
) {
  const stream =
      step.listener === undefined
        ? undefined
        : state.streams.get(step.listener),
    begin = Date.now();
  // validatePlan only accepts a listener registered by an earlier listen step.
  if (!stream) throw new Error('waitEvent needs an earlier listener');
  await enableListener(state, { stream, row });
  while (stream.matched < (step.count ?? 1)) {
    if (Date.now() - begin >= timeout)
      throw new Error(
        `Event condition timed out${stream.activationNote ? `; ${stream.activationNote}` : ''}`
      );
    await sleep(50);
  }
  row.observed = stream.observed;
  row.matched = stream.matched;
}

async function cdpCommand(state: PlanState, current: StepContext) {
  const { step, index, timeout, row, target } = current;
  if (step.method === undefined) throw new Error('cdp needs Domain.method'); // validatePlan requires it
  const params = state.resolveParams(step.params || {});
  if (typeof params !== 'object' || params === null || Array.isArray(params))
    throw new Error('CDP params must resolve to an object');
  const typedParams = params as Payload;
  const hostAction = isPipeOnlyMethod(step.method)
    ? 'cdpPipe'
    : persistentAction(step.method, step.scope);
  const schemaParams =
    hostAction === 'screencast.start'
      ? Object.fromEntries(
          Object.entries(typedParams).filter(([k]) => k !== 'maxFrames')
        )
      : typedParams;
  const refusal = await gateCdpCall(
    {
      method: step.method,
      params: schemaParams,
      acknowledge: step.acknowledge,
    },
    portArgument(),
    state.log
  );
  if (refusal) throw new Error(refusal);
  const router = hostAction ? undefined : await routerFor(state, target),
    scope = step.scope ?? 'auto';
  const explicit =
    router && step.enable?.length
      ? await router.enable(step.enable, scope)
      : { enabled: [], notes: [] };
  const outcome = router
    ? await router.route(step.method, typedParams, scope)
    : {
        result: await sendChromeHostCommand(
          portArgument() ?? '9222',
          hostAction ?? 'cdpPipe',
          hostAction === 'cdpPipe'
            ? { method: step.method, params: typedParams }
            : {
                ...typedParams,
                ...(target.targetInfo.type === 'page' &&
                typeof target.targetInfo.targetId === 'string'
                  ? { targetId: target.targetInfo.targetId }
                  : {}),
              }
        ),
        scope: 'browser' as const,
        enabled: [] as string[],
      };
  const result = outcome.result;
  if (
    ['Target.attachToTarget', 'Target.attachToBrowserTarget'].includes(
      step.method
    ) &&
    typeof result.sessionId === 'string'
  ) {
    const targetSid = target.targetInfo.sessionId;
    const owner =
      outcome.scope === 'browser'
        ? target.targetInfo.type === 'browser'
          ? state.connection
          : state.browserConnection
        : ((targetSid ? state.sessionOwners.get(targetSid) : undefined) ??
          state.connection);
    if (!owner)
      throw new Error('Attached session has no owning browser connection');
    state.sessionOwners.set(result.sessionId, owner);
  }
  const enabled = [...explicit.enabled, ...outcome.enabled];
  if (outcome.scope === 'browser') row.scope = 'browser';
  if (enabled.length) row.enabled = enabled;
  if (explicit.notes.length) row.note = explicit.notes.join('; ');
  const artifact = state.cdp.saveArtifact(`cdp-${index + 1}.json`, result).file;
  row.artifact = artifact;
  state.artifacts.set(index + 1, artifact);
  if (result.exceptionDetails)
    throw new Error(
      exceptionMessage(result.exceptionDetails as CdpExceptionDetails)
    );
  if (step.after) {
    const remaining = Math.max(
      0,
      Date.parse(row.startedAt) + timeout - Date.now()
    );
    row.condition = await waitCondition(
      target,
      step.after,
      remaining,
      state.log
    );
  }
  stageSave(current, result);
}

import type {
  CdpExceptionDetails,
  CdpProtocolDomain,
  CdpProtocolEntry,
} from '../cdp-types.mjs';

function protocolMember(domain: CdpProtocolDomain, member: string) {
  return {
    domain: domain.domain,
    commands:
      domain.commands?.filter((c: CdpProtocolEntry) => c.name === member) || [],
    events:
      domain.events?.filter((e: CdpProtocolEntry) => e.name === member) || [],
    types: domain.types || [],
  };
}

async function protocol(state: PlanState, { step, index, row }: StepContext) {
  if (!state.protocol) {
    state.protocol = await state.cdp.protocol();
    state.cdp.saveArtifact('installed-protocol.json', state.protocol);
  }
  const domain = state.protocol.domains.find(d => d.domain === step.domain);
  if (!domain) throw new Error('Protocol domain not found');
  const selected = step.member ? protocolMember(domain, step.member) : domain;
  if (
    step.member &&
    !(selected.commands?.length ?? 0) &&
    !(selected.events?.length ?? 0)
  )
    throw new Error('Protocol member not found');
  row.artifact = state.cdp.saveArtifact(
    `protocol-${index + 1}.json`,
    selected
  ).file;
}

/** Typed page-state read: Runtime.evaluate by value in the step's target, frame or session. */
async function evaluate(state: PlanState, current: StepContext) {
  const { step, index, timeout, row, target } = current;
  const evaluated = await target.send(
    'Runtime.evaluate',
    {
      expression: step.expression,
      returnByValue: true,
      awaitPromise: step.awaitPromise !== false,
    },
    undefined,
    { timeoutMs: timeout }
  );
  if (evaluated.exceptionDetails) {
    row.artifact = state.cdp.saveArtifact(
      `evaluate-error-${index + 1}.json`,
      evaluated
    ).file;
    throw new Error(exceptionMessage(evaluated.exceptionDetails));
  }
  row.data = { result: evaluated.result?.value };
  if (step.after) {
    const remaining = Math.max(
      0,
      Date.parse(row.startedAt) + timeout - Date.now()
    );
    row.condition = await waitCondition(
      target,
      step.after,
      remaining,
      state.log
    );
  }
  stageSave(current, evaluated.result?.value);
}

export const protocolOps: Record<string, PlanOp> = {
  readStream,
  evaluate,
  listen,
  waitEvent,
  cdp: cdpCommand,
  protocol,
};
