import {
  spawn,
  spawnSync,
  type ChildProcess,
  type ChildProcessWithoutNullStreams,
} from 'node:child_process';
import {
  existsSync,
  mkdirSync,
  openSync,
  writeSync,
  closeSync,
  statSync,
  appendFileSync,
  readFileSync,
} from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { randomUUID } from 'node:crypto';
import { setTimeout as sleep } from 'node:timers/promises';
import {
  captureResult,
  type ExitStatus,
  type CapturedOutput,
} from './engine/capture-result.mjs';
import { helpers } from './engine/cli-catalog.mjs';
import { packageTmpDir } from './engine/engine-io.mjs';
import {
  type AttachDecision,
  approvedLaunch,
  callConsent,
} from './engine/attach-consent.mjs';
import {
  defaultPortKey,
  heldPortEnv,
  withPortLocks,
} from './engine/port-lock.mjs';
import { propagateOctocodeEnvIfAvailable } from './engine/session-registry.mjs';
import { BROWSER_COMMANDS } from './engine/firefox/refusal.mjs';
import { firefoxSessionForArgs } from './engine/firefox/registry.mjs';
import { safariSessionForArgs } from './engine/safari/registry.mjs';
import type { WarmJobRequest, WarmJobResponse } from './engine/warm-runner.mjs';
import type { ChromeInvocation } from './contract/chrome.js';
import { canRunOffline } from './command-policy.js';
import {
  SCRIPT_RESULT_ENV,
  SCRIPT_RESULT_NAME,
} from './engine/script-result.mjs';
import {
  type TargetCandidate,
  targetCandidates,
} from './engine/cdp-runner-session.mjs';
const scripts = join(dirname(fileURLToPath(import.meta.url)), 'engine');
const flags = (input?: Record<string, string | number | boolean | undefined>) =>
  Object.entries(input ?? {})
    .filter(([, value]) => value !== undefined)
    .flatMap(([key, value]) =>
      value === false
        ? []
        : [
            `--${key.replace(/[A-Z]/g, letter => `-${letter.toLowerCase()}`)}`,
            ...(value === true ? [] : [String(value)]),
          ]
    );
const typedFlagCommands = ['query', 'open', 'cleanup', 'session'];
/** The whole engine deadline, covering a dev-check wait ceiling. */
const engineDeadline = (input: ChromeInvocation) =>
  Math.max(300000, (input.timeoutMs ?? 0) + 60000) + 10000;
const CAUSE_CHARS = 300;
const oneLine = (text: string) =>
  text.replace(/\s+/g, ' ').trim().slice(0, CAUSE_CHARS);
/** First actionable cause plus the exact next call that reads the rest. */
type FailedResult = {
  error?: unknown;
  // Engines that report a refusal as JSON on stdout (open, group, proxy, flow ...) carry it here.
  data?: unknown;
  flow?: {
    failure?: { step?: number; error?: unknown };
    failedOptionalSteps?: { step?: number; error?: unknown }[];
  };
  stdout?: unknown;
  summary?: unknown;
  timedOut?: boolean;
  cancelled?: boolean;
  exitCode?: number | null;
  next?: Record<string, { tool?: string; query?: unknown } | undefined>;
};
// Engine stderr opens with the sandbox banner and Node warnings; the cause is a later line.
const NOISE =
  /sandboxed \(node |ExperimentalWarning|--trace-warnings|^\[CDP_SANDBOX\]|^\[CDP_RUNNER\] (Using |.*\btarget\b)|^\[CDP_CLI\] No port given:|^\[BROWSER\] (Launching Chrome:|Visible isolated profile\b)/;
const CAUSE_MARK =
  /\[POLICY\]|FATAL|Refusing|blocked|Ambiguous|not found|No Chrome|Error:/i;
// A [FINDING]/[ERROR] line that opens with an UPPER_SNAKE code (SOURCEMAP_POSITION_INVALID ...) names the cause exactly.
const CODED_FINDING = /^\[(FINDING|ERROR)\] [A-Z][A-Z0-9]*_[A-Z0-9_]+/;
const nonNoise = (text: string) =>
  text
    .split('\n')
    .map(line => line.trim())
    .filter(line => line && !NOISE.test(line));
/** The line of multi-line stderr that names the failure: a finding, else a marked line, else the first non-noise one. */
function causeLine(text: string) {
  const lines = nonNoise(text);
  return (
    lines.find(line => CODED_FINDING.test(line)) ??
    lines.find(line => /^\[(FINDING|ERROR)\]/.test(line)) ??
    lines.find(line => CAUSE_MARK.test(line)) ??
    lines[0] ??
    text
  );
}
/** A coded finding the failed call printed to stdout (inline `stdout` or reply `summary` lines), for stderr without a cause. */
function stdoutFinding(result: FailedResult) {
  const text = [
    typeof result.stdout === 'string' ? result.stdout : '',
    ...(Array.isArray(result.summary) ? result.summary : []),
  ].join('\n');
  return nonNoise(text).find(line => CODED_FINDING.test(line));
}
const hasCause = (line: string) =>
  CAUSE_MARK.test(line) || /^\[(FINDING|ERROR)\]/.test(line);
/** The one-line first cause of a failure: stderr, else the failed plan step, else timeout, cancellation or exit status. */
export function failureCause(result: FailedResult) {
  const failed = result.flow?.failure;
  const rawError = typeof result.error === 'string' ? result.error.trim() : '';
  if (rawError && nonNoise(rawError).length > 0) {
    const line = causeLine(rawError);
    // Stderr with no named cause yields to a coded finding the stdout carries.
    return oneLine((!hasCause(line) && stdoutFinding(result)) || line);
  }
  const dataMessage =
    result.data &&
    typeof result.data === 'object' &&
    'message' in result.data &&
    typeof result.data.message === 'string'
      ? result.data.message
      : undefined;
  return stdoutFinding(result) && !failed
    ? oneLine(stdoutFinding(result) as string)
    : typeof failed?.error === 'string' && failed.error.trim()
      ? `step ${failed.step ?? '?'}: ${oneLine(failed.error)}`
      : dataMessage?.trim()
        ? oneLine(dataMessage)
        : result.timedOut
          ? 'timed out'
          : result.cancelled
            ? 'cancelled'
            : rawError
              ? oneLine(causeLine(rawError))
              : `exit ${result.exitCode ?? 'unknown'}`;
}
/** The single most useful continuation of a failure: the stderr reader, else the capture manifest. */
const failureNext = (result: FailedResult) =>
  result.next?.stderr ?? result.next?.capture;
/** One line: the cause, skipped optional steps, and (unless `withNext` is false) the call that reads the rest. */
export function failureSummary(result: FailedResult, withNext = true) {
  const cause = failureCause(result);
  const call = withNext ? failureNext(result) : undefined;
  const diag = (
    result.flow?.failure as
      { diagnostics?: Record<string, unknown> } | undefined
  )?.diagnostics;
  const diagNote = diag ? `; diagnostics: ${JSON.stringify(diag)}` : '';
  const skipped = Array.isArray(result.flow?.failedOptionalSteps)
    ? result.flow.failedOptionalSteps
        .map(
          step =>
            `step ${step.step ?? '?'}: ${oneLine(typeof step.error === 'string' ? step.error : '')}`
        )
        .join('; ')
    : '';
  return `Failed: ${cause}${diagNote}${skipped ? `; optional steps failed earlier: ${skipped}` : ''}${
    call?.tool ? `; next: ${call.tool} ${JSON.stringify(call.query)}` : ''
  }`;
}
/**
 * What a failed call throws: the summary, status, first cause and the one continuation that reads the
 * rest. The capture envelope (logs, search scope, artifacts, other continuations) stays behind that
 * continuation; a plan failure or a skipped optional step also keeps its `flow` summary, and an
 * engine's JSON reply (a refusal) keeps its `data`.
 */
export function failurePayload(
  result: FailedResult & { ok?: boolean; errorCode?: unknown }
) {
  const next = failureNext(result);
  const flow = result.flow;
  const keepFlow = Boolean(flow?.failure || flow?.failedOptionalSteps?.length);
  const status: Record<string, unknown> = {
    timedOut: result.timedOut,
    cancelled: result.cancelled,
    outcomeUncertain: (result as { outcomeUncertain?: boolean })
      .outcomeUncertain,
  };
  return {
    // The payload carries `next` itself; the summary does not repeat it.
    summary: failureSummary(result, false),
    ok: false,
    exitCode: result.exitCode,
    error: failureCause(result),
    ...(typeof result.errorCode === 'string' && result.errorCode
      ? { errorCode: result.errorCode }
      : {}),
    ...Object.fromEntries(
      Object.entries(status).filter(([, value]) => value === true)
    ),
    ...(next ? { next } : {}),
    ...(keepFlow ? { flow } : {}),
    // An engine's own JSON reply (a refusal's status and message) stays whole, as on success.
    ...(result.data !== undefined ? { data: result.data } : {}),
  };
}

/**
 * The failure a call throws: its payload as message and structured content. An ambiguous target
 * selection also carries every candidate tab the runner listed in its stderr (`stderrFile`, read
 * whole, so a long list is not cut by the inline stderr limit).
 */
function failureError(
  result: Parameters<typeof failurePayload>[0],
  stderrFile: string
) {
  const payload: ReturnType<typeof failurePayload> & {
    candidates?: TargetCandidate[];
  } = failurePayload(result);
  let stderr = '';
  try {
    stderr = readFileSync(stderrFile, 'utf8');
  } catch {
    // No stderr file: the failure names no candidates.
  }
  const candidates = targetCandidates(stderr);
  if (candidates.length) payload.candidates = candidates;
  return Object.assign(Error(JSON.stringify(payload)), {
    exitCode: result.exitCode,
    structuredContent: payload,
  });
}

/** Connection fields that pick a tab; a candidate's call replaces them with its own id. */
const TAB_SELECTORS = ['target', 'targetUrl', 'group', 'groupIndex', 'newTab'];

/**
 * An ambiguous selection's candidates, each with the executable call that repeats this call on
 * that tab: the same tool and input, the connection's tab selector replaced by the candidate id.
 */
export function withCandidateCalls(
  error: unknown,
  tool: string,
  input: ChromeInvocation
) {
  const payload = (error as { structuredContent?: Record<string, unknown> })
    ?.structuredContent;
  const rows = payload?.candidates;
  if (
    !(error instanceof Error) ||
    !payload ||
    !Array.isArray(rows) ||
    !rows.length
  )
    return error;
  const connection = Object.fromEntries(
    Object.entries(input.connection ?? {}).filter(
      ([key]) => !TAB_SELECTORS.includes(key)
    )
  );
  payload.candidates = (rows as TargetCandidate[]).map(row => ({
    ...row,
    next: {
      tool,
      query: { ...input, connection: { ...connection, target: row.id } },
    },
  }));
  error.message = JSON.stringify(payload);
  return error;
}

export function createCancelledError(reason?: unknown): Error & {
  errorCode: 'CANCELLED';
  cancelled: true;
  structuredContent: {
    summary: string;
    ok: false;
    errorCode: 'CANCELLED';
    cancelled: true;
    error: string;
  };
} {
  const detail =
    reason instanceof Error && reason.message && reason.name !== 'AbortError'
      ? reason.message
      : typeof reason === 'string' && reason.trim()
        ? reason.trim()
        : 'cancelled';
  const payload = {
    summary: `Failed: ${detail}`,
    ok: false as const,
    errorCode: 'CANCELLED' as const,
    cancelled: true as const,
    error: detail,
  };
  const err = new Error(JSON.stringify(payload));
  err.name = 'AbortError';
  return Object.assign(err, {
    errorCode: 'CANCELLED' as const,
    cancelled: true as const,
    structuredContent: payload,
  });
}

function throwIfCancelled(signal?: AbortSignal): void {
  if (signal?.aborted) throw createCancelledError(signal.reason);
}

const children = new Map<ChildProcessWithoutNullStreams, () => void>();
let shuttingDown = false;

// Serialize browser-affecting calls per port (in-process and across OS processes) so concurrent
// calls cannot race on the same tab while separate ports and offline readers run in parallel.
const portQueues = new Map<string, Promise<void>>();
const PORT_VALUE_FLAGS = new Set(['--port', '--from-port', '--to-port']);

/** The port a call names (`connection.port`, or `port` on tabs), if any; the runner resolves the rest. */
function connectionPort(input: ChromeInvocation): string | undefined {
  const port = input.connection?.port ?? input.port;
  return port === undefined || port === null ? undefined : String(port);
}

export function targetPortKeys(input: ChromeInvocation): string[] {
  const argPorts: string[] = [];
  const args = input.args ?? [];
  for (let i = 0; i < args.length; i++) {
    const token = args[i];
    if (PORT_VALUE_FLAGS.has(token)) {
      const next = args[i + 1];
      if (next !== undefined && next.trim() !== '' && !next.startsWith('-')) {
        argPorts.push(next.trim());
        i++;
      }
      continue;
    }
    const eq = token.indexOf('=');
    if (eq > 0 && PORT_VALUE_FLAGS.has(token.slice(0, eq))) {
      const val = token.slice(eq + 1).trim();
      if (val !== '') argPorts.push(val);
    }
  }
  const openCookieFrom = (
    input.cookies as
      { from?: { port?: number; sourcePort?: number } } | undefined
  )?.from;
  const explicit = [
    input.port,
    input.connection?.port,
    openCookieFrom?.port,
    openCookieFrom?.sourcePort,
    ...argPorts,
  ]
    .filter(v => v !== undefined && v !== null && String(v).trim() !== '')
    .map(v => String(v).trim());
  return explicit.length ? [...new Set(explicit)].sort() : [defaultPortKey()];
}

function enqueuePortSlot<T>(
  ports: readonly string[],
  index: number,
  task: () => Promise<T>,
  signal?: AbortSignal
): Promise<T> {
  if (index >= ports.length) return task();
  const key = ports[index];
  const previous = portQueues.get(key) ?? Promise.resolve();
  const next = previous.then(() => {
    throwIfCancelled(signal);
    return enqueuePortSlot(ports, index + 1, task, signal);
  });
  const settled = next.then(
    () => {},
    () => {}
  );
  portQueues.set(key, settled);
  void settled.then(() => {
    if (portQueues.get(key) === settled) portQueues.delete(key);
  });
  return next;
}

function serialized<T>(
  ports: readonly string[],
  task: () => Promise<T>,
  signal?: AbortSignal
): Promise<T> {
  throwIfCancelled(signal);
  let cancelled: (() => void) | undefined;
  const detach = () => {
    if (cancelled) signal?.removeEventListener('abort', cancelled);
  };
  const next = enqueuePortSlot(
    ports,
    0,
    async () => {
      // Once ownership starts, withPortLocks and invokeEngine own cancellation and captured evidence.
      detach();
      throwIfCancelled(signal);
      try {
        return await withPortLocks(ports, task, signal);
      } catch (error) {
        if (
          signal?.aborted &&
          error instanceof Error &&
          error.name === 'AbortError' &&
          !('structuredContent' in error)
        ) {
          throw createCancelledError(signal.reason);
        }
        throw error;
      }
    },
    signal
  );
  if (!signal) return next;
  return new Promise<T>((resolve, reject) => {
    cancelled = () => {
      detach();
      reject(createCancelledError(signal.reason));
    };
    signal.addEventListener('abort', cancelled, { once: true });
    if (signal.aborted) cancelled();
    // A cancelled queue slot still waits for its predecessor before it releases
    // ownership to the next browser command, but its caller need not wait.
    next.then(resolve, reject);
  });
}

const isStringList = (value: unknown): value is string[] =>
  Array.isArray(value) &&
  value.length > 0 &&
  value.every(item => typeof item === 'string');
/** Typed value flags that name their value list singularly; arrays travel as comma lists. */
const listFlagNames: Record<string, string> = { allowOrigins: 'allowOrigin' };
/** Typed `open` launch fields whose engine flag is not the kebab-case of the field name. */
const launchFlagNames: Record<string, string> = {
  enableFeatures: '--enableFeatures',
  disableFeatures: '--disableFeatures',
  blinkFeatures: '--blinkFeatures',
  windowSize: '--windowSize',
  userAgent: '--userAgent',
  chromePath: '--chromePath',
  chromeFlags: '--chrome-flags',
};
/** `proxy` object keys and the engine flags they travel as. */
const proxyFlagNames: Record<string, string> = {
  server: '--proxyServer',
  bypassList: '--proxyBypassList',
  pacUrl: '--proxyPacUrl',
};
/** Typed value flags of one `open` entry; the proxy object expands to its three engine flags. */
const openEntryFlags = (key: string, value: unknown): string[] => {
  if (key === 'proxy')
    return Object.entries(value as Record<string, string>).flatMap(
      ([name, text]) => [proxyFlagNames[name], text]
    );
  if (key === 'headless')
    return value === false || value === 'false'
      ? ['--no-headless']
      : ['--headless'];
  if (key === 'group')
    return value === false || value === 'false'
      ? ['--no-group']
      : [
          '--group',
          value === true || value === 'true' ? 'Octocode🐙' : String(value),
        ];
  const flag =
    launchFlagNames[key] ??
    `--${(listFlagNames[key] ?? key).replace(/[A-Z]/g, c => `-${c.toLowerCase()}`)}`;
  return [
    flag,
    ...(value === true
      ? []
      : [
          isStringList(value)
            ? value.join(',')
            : typeof value === 'string'
              ? value
              : JSON.stringify(value),
        ]),
  ];
};
/** Engine argv of a typed `proxy` call: action, then the browser and listen ports. */
export function proxyArgs(input: ChromeInvocation): string[] {
  return [
    input.action!,
    ...flags({
      port: input.port,
      listenPort: input.listenPort,
      log: input.log,
    }),
  ];
}
/** Engine argv of a typed `flow` call; a saved plan travels on stdin as --plan -. */
export function flowArgs(input: ChromeInvocation): string[] {
  return [
    input.action!,
    ...(input.name === undefined ? [] : [input.name]),
    // Params ride on stdin (a secret must not sit in the process argument list); a saved plan owns stdin.
    ...(input.params === undefined
      ? []
      : input.plan === undefined
        ? ['--params', '-']
        : ['--params', JSON.stringify(input.params)]),
    ...(input.plan === undefined ? [] : ['--plan', '-']),
  ];
}
/** Engine argv of a typed `tabs` call when mutating or listing tab groups (`action !== 'list'`). */
export function tabsGroupArgs(input: ChromeInvocation): string[] {
  const groupAction = input.action === 'groups' ? 'list' : input.action!;
  return [
    groupAction,
    ...flags({
      name: input.name,
      urls: input.urls?.join(','),
      noPrivate: input.private === false,
      background: input.background,
      newWindow: input.newWindow,
      tab: input.tab,
      port: input.port ?? 9222,
    }),
  ];
}
const inferredQueryFormat = (
  file: unknown
): 'jsonl' | 'text' | 'binary' | undefined => {
  if (typeof file !== 'string') return undefined;
  if (/\.(?:jsonl|ndjson)$/i.test(file)) return 'jsonl';
  if (/\.(?:csv|tsv|txt|log|md|html?|mhtml|xml|svg|css|m?js)$/i.test(file))
    return 'text';
  if (/\.(?:png|jpe?g|webp|gif|pdf|zip|wasm|bin)$/i.test(file)) return 'binary';
  return undefined;
};
/** A `query` call is window mode (an artifact page) when it names a window, a non-row format, or a plain text/binary capture with no row filters. */
const isWindowQuery = (input: ChromeInvocation) => {
  if (
    input.offset !== undefined ||
    input.length !== undefined ||
    input.format === 'text' ||
    input.format === 'binary'
  ) {
    return true;
  }
  if (
    input.format === undefined &&
    input.where === undefined &&
    input.select === undefined &&
    input.cursor === undefined &&
    input.pointer === undefined
  ) {
    const inferred = inferredQueryFormat(input.file);
    return inferred === 'text' || inferred === 'binary';
  }
  return false;
};
const WAIT_BROWSER_KEYS = [
  'ref',
  'selector',
  'role',
  'name',
  'value',
  'text',
  'url',
  'expression',
  'loadState',
  'frame',
] as const;
const isPureTimerWait = (input: ChromeInvocation) =>
  input.connection === undefined &&
  typeof input.ms === 'number' &&
  WAIT_BROWSER_KEYS.every(key => input[key] === undefined);

const isPureTimerPlan = (input: ChromeInvocation): number[] | null => {
  if (input.connection !== undefined) return null;
  const plan = input.plan as
    | {
        steps?: Record<string, unknown>[];
        observe?: unknown;
        routeFromHar?: unknown;
      }
    | undefined;
  if (
    !plan ||
    plan.observe ||
    plan.routeFromHar ||
    !Array.isArray(plan.steps) ||
    !plan.steps.length
  )
    return null;
  const durations: number[] = [];
  for (const step of plan.steps) {
    if (
      step.op !== 'wait' ||
      typeof step.ms !== 'number' ||
      Object.keys(step).some(
        key => !['op', 'ms', 'timeoutMs', 'optional'].includes(key)
      )
    )
      return null;
    durations.push(step.ms);
  }
  return durations;
};

/** Engine command, argv and stdin of one typed call. */
export function engineArgs(command: string, input: ChromeInvocation) {
  // `query` is one MCP tool over two engine readers: row filtering and byte windows.
  if (command === 'query' && isWindowQuery(input)) {
    const { file, format, pointer, offset, length, sha256 } = input;
    const resolvedFormat = format ?? inferredQueryFormat(input.file);
    return {
      command: 'artifact',
      args: flags({
        file,
        format: resolvedFormat === 'jsonl' ? 'text' : resolvedFormat,
        pointer,
        offset,
        length,
        sha256,
      }),
      stdin: undefined,
    };
  }
  // `wait` with browser conditions translates to a 1-step `run` plan.
  if (command === 'wait') {
    const { connection: waitConn, timeoutMs, ...waitFields } = input;
    const step = Object.fromEntries(
      Object.entries({ op: 'wait', timeoutMs, ...waitFields }).filter(
        ([, value]) => value !== undefined
      )
    );
    return {
      command: 'run',
      args: [...flags(waitConn), '--plan', '-'],
      stdin: JSON.stringify({
        ...(timeoutMs !== undefined ? { waitMs: timeoutMs } : {}),
        steps: [step],
      }),
    };
  }
  // `schema` with `topic` / `offset` / `length` reads the named package operating guide.
  if (
    command === 'schema' &&
    (input.topic !== undefined ||
      input.offset !== undefined ||
      input.length !== undefined)
  ) {
    return {
      command: 'skill',
      args: [
        input.topic,
        ...flags({ offset: input.offset, length: input.length }),
      ].filter((value): value is string => value !== undefined),
      stdin: undefined,
    };
  }
  // `tabs` merges `targets` (default action: "list") and `group` ("groups" | "open" | "add" | "close").
  if (command === 'tabs') {
    if (!input.action || input.action === 'list') {
      return {
        command: 'targets',
        args: flags({ port: input.port }),
        stdin: undefined,
      };
    }
    return {
      command: 'group',
      args: tabsGroupArgs(input),
      stdin: undefined,
    };
  }
  // `check` with `recipe: "dev-check"` auto-launches isolated Chrome via `dev-check` unless a specific tab selector was given.
  const conn = input.connection as Record<string, unknown> | undefined;
  if (
    command === 'check' &&
    input.recipe === 'dev-check' &&
    !conn?.target &&
    !conn?.targetUrl &&
    !conn?.group &&
    !conn?.newTab
  ) {
    const opt: Record<string, unknown> = input.options ?? {};
    return {
      command: 'dev-check',
      args: flags({
        url: typeof opt.DEV_URL === 'string' ? opt.DEV_URL : undefined,
        port: typeof conn?.port === 'number' ? conn.port : undefined,
        waitUntil:
          typeof opt.DEV_WAIT_UNTIL === 'string'
            ? opt.DEV_WAIT_UNTIL
            : undefined,
        idleMs:
          typeof opt.DEV_IDLE_MS === 'number' ||
          typeof opt.DEV_IDLE_MS === 'string'
            ? String(opt.DEV_IDLE_MS)
            : undefined,
        timeoutMs:
          typeof opt.DEV_TIMEOUT_MS === 'number' ||
          typeof opt.DEV_TIMEOUT_MS === 'string'
            ? String(opt.DEV_TIMEOUT_MS)
            : undefined,
        fullPage:
          opt.SHOT_FULL === true || opt.SHOT_FULL === '1' ? true : undefined,
        keepTab: typeof conn?.keepTab === 'boolean' ? conn.keepTab : undefined,
      }),
      stdin: undefined,
    };
  }
  // The `helper` gateway runs the named helper's engine command with its own arguments.
  if (command === 'helper')
    return {
      command: input.name!,
      args: [...(input.args ?? [])],
      stdin: undefined,
    };
  let args = flags(input.connection),
    stdin: string | undefined;
  if (command === 'run') {
    stdin = JSON.stringify(input.plan);
    args.push('--plan', '-');
  } else if (command === 'cdp') {
    args.unshift(input.method!, '--params', '-');
    if (input.acknowledge) args.push('--acknowledge');
    if (input.enable?.length) args.push('--enable', input.enable.join(','));
    if (input.scope) args.push('--scope', input.scope);
    stdin = JSON.stringify(input.params ?? {});
  } else if (command === 'protocol') {
    if (input.member) args.unshift(input.member);
    if (input.search) args.push('--search', input.search);
  } else if (command === 'check') args.unshift(input.recipe!);
  else if (command === 'proxy') args = proxyArgs(input);
  else if (command === 'flow') {
    args = [...flowArgs(input), ...args];
    if (input.plan !== undefined) stdin = JSON.stringify(input.plan);
    else if (input.params !== undefined) stdin = JSON.stringify(input.params);
  } else if (command === 'script' && input.file) {
    args.push(input.file);
    if (input.acknowledge)
      args.push('--acknowledge', 'user-acknowledged-mcp-script');
  } else if (command === 'schema')
    args = [input.command, input.recipe ?? input.operation].filter(
      (value): value is string => value !== undefined
    );
  if (typedFlagCommands.includes(command)) {
    // `open.launch` flattens to the same engine flags the fields once had.
    const { launch, remote, ...typed } = input;
    const entries = Object.entries({ ...typed, ...launch }).filter(
      ([key, value]) =>
        value !== undefined &&
        (value !== false || key === 'group' || key === 'headless')
    );
    args.push(...entries.flatMap(([key, value]) => openEntryFlags(key, value)));
    // A remote browser URL carries an API key: stdin, never argv (ps shows argv).
    if (command === 'open' && typeof remote === 'string') {
      args.push('--remote', '-');
      stdin = remote;
    }
  }
  if (input.options !== undefined)
    args.push('--options', JSON.stringify(input.options));
  return { command, args, stdin };
}

type WarmSpawnConfig = { execArgs: string[]; env: NodeJS.ProcessEnv };
type WarmWorker = {
  key: string;
  child: ChildProcess;
  startupErr: Buffer[];
  startupErrBytes: number;
  busy: boolean;
  idleTimer?: NodeJS.Timeout;
  terminate: () => void;
};

const WARM_COMMANDS = new Set<string>([
  'targets',
  'run',
  'cdp',
  'snapshot',
  'screenshot',
]);
const WARM_IDLE_MS = 30_000;
const MAX_WARM_WORKERS = 4;
const MAX_TOTAL_WARM_WORKERS = 8;
const warmPool = new Map<string, WarmWorker>();
const activeWarmWorkers = new Set<WarmWorker>();
const warmWorkerWaiters: (() => void)[] = [];
const ownedIsolatedBrowsers = new Map<string, { cwd: string; port: string }>();
let warmJobSeq = 0;

function notifyWarmWorkerWaiters() {
  while (warmWorkerWaiters.length > 0) {
    warmWorkerWaiters.shift()?.();
  }
}

function waitForWarmWorkerSlot(signal?: AbortSignal): Promise<void> {
  throwIfCancelled(signal);
  return new Promise<void>((resolve, reject) => {
    const onWake = () => {
      signal?.removeEventListener('abort', onAbort);
      resolve();
    };
    const onAbort = () => {
      const idx = warmWorkerWaiters.indexOf(onWake);
      if (idx >= 0) warmWorkerWaiters.splice(idx, 1);
      reject(createCancelledError(signal?.reason));
    };
    warmWorkerWaiters.push(onWake);
    signal?.addEventListener('abort', onAbort, { once: true });
  });
}
let warmConfigModulePromise:
  | Promise<{ warmSandboxSpawnConfig: (cwd?: string) => WarmSpawnConfig }>
  | undefined;

function loadWarmConfig(cwd: string): Promise<WarmSpawnConfig> {
  warmConfigModulePromise ??= import(
    pathToFileURL(join(scripts, 'cdp-sandbox.mjs')).href
  ) as Promise<{ warmSandboxSpawnConfig: (cwd?: string) => WarmSpawnConfig }>;
  return warmConfigModulePromise.then(m => m.warmSandboxSpawnConfig(cwd));
}

function setWorkerRef(child: ChildProcess, referenced: boolean) {
  const channel = (
    child as ChildProcess & {
      channel?: { ref?: () => void; unref?: () => void };
    }
  ).channel;
  const stderr = child.stderr as
    (NodeJS.ReadableStream & { ref?: () => void; unref?: () => void }) | null;
  if (referenced) {
    child.ref();
    channel?.ref?.();
    stderr?.ref?.();
  } else {
    stderr?.unref?.();
    channel?.unref?.();
    child.unref();
  }
}

async function getOrSpawnWarmWorker(
  cwd: string,
  portKey: string,
  signal?: AbortSignal
): Promise<WarmWorker> {
  const key = `${cwd}:${portKey}`;
  for (;;) {
    throwIfCancelled(signal);
    if (shuttingDown) throw Error('Chrome adapter is shutting down');
    const existing = warmPool.get(key);
    const existingAlive = Boolean(
      existing &&
      existing.child.connected &&
      existing.child.exitCode === null &&
      existing.child.signalCode === null
    );
    if (existing && existingAlive && !existing.busy) {
      return existing;
    }
    if (existing && !existingAlive && !existing.busy) {
      warmPool.delete(key);
      existing.terminate();
    }
    if (existing && existingAlive && existing.busy) {
      await waitForWarmWorkerSlot(signal);
      continue;
    }
    if (
      warmPool.size >= MAX_WARM_WORKERS ||
      activeWarmWorkers.size >= MAX_TOTAL_WARM_WORKERS
    ) {
      let evicted = false;
      for (const [oldKey, oldWorker] of warmPool) {
        if (!oldWorker.busy) {
          warmPool.delete(oldKey);
          oldWorker.terminate();
          evicted = true;
          break;
        }
      }
      if (!evicted && activeWarmWorkers.size >= MAX_TOTAL_WARM_WORKERS) {
        await waitForWarmWorkerSlot(signal);
        continue;
      }
    }
    break;
  }
  const config = await loadWarmConfig(cwd);
  const active = spawn(process.execPath, config.execArgs, {
    cwd,
    stdio: ['ignore', 'ignore', 'pipe', 'ipc'],
    env: config.env,
  });
  let force: NodeJS.Timeout | undefined;
  const worker: WarmWorker = {
    key,
    child: active,
    startupErr: [],
    startupErrBytes: 0,
    busy: false,
    terminate: () => {
      clearTimeout(worker.idleTimer);
      if (force) return;
      active.kill('SIGTERM');
      force = setTimeout(() => active.kill('SIGKILL'), 2000);
      force.unref();
    },
  };
  activeWarmWorkers.add(worker);
  active.stderr?.on('data', (chunk: Buffer) => {
    if (worker.startupErrBytes < 8192) {
      worker.startupErr.push(chunk);
      worker.startupErrBytes += chunk.length;
    }
  });
  const evict = () => {
    clearTimeout(worker.idleTimer);
    clearTimeout(force);
    activeWarmWorkers.delete(worker);
    if (warmPool.get(key) === worker) warmPool.delete(key);
    notifyWarmWorkerWaiters();
  };
  active.once('exit', evict);
  active.once('error', evict);
  warmPool.set(key, worker);
  return worker;
}

async function invokeWarmEngine(
  prepared: ReturnType<typeof engineArgs>,
  input: ChromeInvocation,
  consent: AttachDecision,
  signal?: AbortSignal,
  lockedPorts?: readonly string[]
) {
  throwIfCancelled(signal);
  if (shuttingDown) throw Error('Chrome adapter is shutting down');
  propagateOctocodeEnvIfAvailable(process.cwd());
  const { command, args, stdin } = prepared;
  const directory = join(packageTmpDir(), 'adapter', randomUUID());
  mkdirSync(directory, { recursive: true, mode: 0o700 });
  const stdoutFile = join(directory, 'stdout.txt');
  const stderrFile = join(directory, 'stderr.txt');
  closeSync(openSync(stdoutFile, 'wx', 0o600));
  closeSync(openSync(stderrFile, 'wx', 0o600));
  const outputs: Record<'stdout' | 'stderr', CapturedOutput> = {
    stdout: { file: stdoutFile, bytes: 0 },
    stderr: { file: stderrFile, bytes: 0 },
  };
  const worker = await getOrSpawnWarmWorker(
    process.cwd(),
    lockedPorts?.[0] ?? defaultPortKey(),
    signal
  );
  throwIfCancelled(signal);
  if (shuttingDown) throw Error('Chrome adapter is shutting down');

  clearTimeout(worker.idleTimer);
  worker.busy = true;
  setWorkerRef(worker.child, true);
  const jobId = ++warmJobSeq;

  let timer: NodeJS.Timeout | undefined,
    timedOut = false,
    aborted = false,
    abort: (() => void) | undefined;

  try {
    const status = await new Promise<ExitStatus>(resolve => {
      let settled = false;
      const finish = (
        exitStatus: ExitStatus,
        reply?: WarmJobResponse,
        err?: Error
      ) => {
        if (settled) return;
        settled = true;
        worker.child.off('message', onMessage);
        worker.child.off('close', onClose);
        worker.child.off('error', onError);
        if (reply) {
          outputs.stdout.bytes = reply.stdoutBytes;
          outputs.stderr.bytes = reply.stderrBytes;
          // Clear any buffered startup stderr once a job completes so it never poisons later jobs.
          worker.startupErr.length = 0;
          worker.startupErrBytes = 0;
          if (reply.recycle || shuttingDown) {
            if (warmPool.get(worker.key) === worker)
              warmPool.delete(worker.key);
            setWorkerRef(worker.child, false);
            notifyWarmWorkerWaiters();
          } else {
            worker.busy = false;
            worker.idleTimer = setTimeout(() => {
              if (!worker.busy && warmPool.get(worker.key) === worker) {
                warmPool.delete(worker.key);
                worker.terminate();
              }
            }, WARM_IDLE_MS);
            worker.idleTimer.unref();
            setWorkerRef(worker.child, false);
            notifyWarmWorkerWaiters();
          }
        } else {
          if (warmPool.get(worker.key) === worker) warmPool.delete(worker.key);
          try {
            outputs.stdout.bytes = statSync(stdoutFile).size;
          } catch {
            // Capture file may already be gone.
          }
          try {
            outputs.stderr.bytes = statSync(stderrFile).size;
          } catch {
            // Capture file may already be gone.
          }
          if (
            outputs.stderr.bytes === 0 &&
            (err || worker.startupErr.length > 0)
          ) {
            const extra = err
              ? Buffer.from(err.message)
              : Buffer.concat(worker.startupErr);
            try {
              appendFileSync(stderrFile, extra);
              outputs.stderr.bytes = extra.length;
            } catch {
              // Ignore ENOSPC/EPIPE while capturing startup diagnostics.
            }
          }
          worker.startupErr.length = 0;
          worker.startupErrBytes = 0;
          notifyWarmWorkerWaiters();
        }
        resolve(exitStatus);
      };

      const onMessage = (raw: unknown) => {
        const msg = raw as WarmJobResponse;
        if (!msg || typeof msg !== 'object' || msg.id !== jobId) return;
        finish({ exitCode: msg.exitCode }, msg);
      };
      const onClose = (
        code: number | null,
        closeSignal: NodeJS.Signals | null
      ) => {
        finish({
          exitCode: code ?? (closeSignal === 'SIGINT' ? 130 : 143),
          signal: closeSignal,
        });
      };
      const onError = (error: Error) => {
        finish({ exitCode: 1 }, undefined, error);
      };

      worker.child.on('message', onMessage);
      worker.child.once('close', onClose);
      worker.child.once('error', onError);

      abort = () => {
        aborted = true;
        if (warmPool.get(worker.key) === worker) warmPool.delete(worker.key);
        worker.terminate();
      };
      signal?.addEventListener('abort', abort, { once: true });
      if (signal?.aborted) {
        abort();
        return;
      }
      if (command !== 'run') {
        timer = setTimeout(() => {
          timedOut = true;
          if (warmPool.get(worker.key) === worker) warmPool.delete(worker.key);
          worker.terminate();
        }, engineDeadline(input));
      }

      const job: WarmJobRequest = {
        id: jobId,
        command: command as WarmJobRequest['command'],
        args,
        ...(stdin !== undefined ? { stdin } : {}),
        stdoutFile,
        stderrFile,
        // The warm runner connects only to the browser launch the consent check approved.
        browserEndpoint: approvedLaunch(consent),
      };
      worker.child.send(job, sendErr => {
        if (sendErr) onError(sendErr);
      });
    });

    const result = await captureResult(
      {
        ...status,
        ...(timedOut ? { timedOut: true, outcomeUncertain: true } : {}),
        ...(aborted ? { cancelled: true, outcomeUncertain: true } : {}),
      },
      outputs,
      directory,
      command,
      scripts
    );
    if (!result.ok) throw failureError(result, outputs.stderr.file);
    return result;
  } finally {
    if (abort) signal?.removeEventListener('abort', abort);
    clearTimeout(timer);
  }
}

function hasUnstubbedCli(): boolean {
  try {
    return statSync(join(scripts, 'cli.mjs')).size >= 2048;
  } catch {
    return false;
  }
}

async function invokeEngine(
  prepared: ReturnType<typeof engineArgs>,
  input: ChromeInvocation,
  signal?: AbortSignal,
  lockedPorts?: readonly string[]
) {
  throwIfCancelled(signal);
  if (shuttingDown) throw Error('Chrome adapter is shutting down');
  propagateOctocodeEnvIfAvailable(process.cwd());
  const { command, args, stdin } = prepared;
  const unstubbed = hasUnstubbedCli();
  const isOfflineFlow = command === 'flow' && input.action !== 'run';
  // A port opened with browser "firefox" runs its calls through the Firefox engine (WebDriver BiDi), outside the Chrome runner.
  const firefoxEntry =
    !input.dryRun &&
    !isOfflineFlow &&
    (BROWSER_COMMANDS as readonly string[]).includes(command) &&
    existsSync(join(scripts, 'firefox/cli.mjs')) &&
    firefoxSessionForArgs(args, process.cwd()) !== undefined
      ? join(scripts, 'firefox/cli.mjs')
      : undefined;
  const safariEntry =
    !input.dryRun &&
    !isOfflineFlow &&
    !firefoxEntry &&
    (BROWSER_COMMANDS as readonly string[]).includes(command) &&
    existsSync(join(scripts, 'safari/cli.mjs')) &&
    safariSessionForArgs(args, process.cwd()) !== undefined
      ? join(scripts, 'safari/cli.mjs')
      : undefined;
  const altEngineEntry = firefoxEntry ?? safariEntry;
  const hasRouteFromHar =
    command === 'run' &&
    Boolean(
      (input.plan as { routeFromHar?: unknown } | undefined)?.routeFromHar
    );
  // A browser that needs consent, or a call that names another browser's DevTools endpoint, goes
  // the cold way, whose runner refuses it with the reason.
  const warmConsent =
    !input.dryRun &&
    !altEngineEntry &&
    !hasRouteFromHar &&
    unstubbed &&
    WARM_COMMANDS.has(command) &&
    process.env.OCTO_DISABLE_WARM_RUNNER !== '1' &&
    existsSync(join(scripts, 'warm-runner.mjs'))
      ? await callConsent(connectionPort(input), input)
      : undefined;
  if (warmConsent && !warmConsent.refusal)
    return invokeWarmEngine(prepared, input, warmConsent, signal, lockedPorts);
  const helperEntry = Object.hasOwn(helpers, command)
    ? join(scripts, helpers[command][0])
    : undefined;
  const openEntry =
    unstubbed &&
    ((command === 'open' && !input.dryRun) || command === 'cleanup') &&
    existsSync(join(scripts, 'open-browser.mjs'))
      ? join(scripts, 'open-browser.mjs')
      : undefined;
  const childArgv = altEngineEntry
    ? [altEngineEntry, command, ...args]
    : helperEntry && existsSync(helperEntry)
      ? [helperEntry, ...args]
      : openEntry
        ? [openEntry, ...(command === 'cleanup' ? ['--cleanup'] : []), ...args]
        : [join(scripts, 'cli.mjs'), command, ...args];
  const directory = join(packageTmpDir(), 'adapter', randomUUID());
  mkdirSync(directory, { recursive: true, mode: 0o700 });
  const childEnv = {
    ...process.env,
    ...(lockedPorts?.length
      ? { OCTO_PORT_LOCK_HELD: heldPortEnv(lockedPorts) }
      : {}),
    // A script's run(cdp) value lands in this call's capture folder, where captureResult reads it.
    ...(command === 'script'
      ? { [SCRIPT_RESULT_ENV]: join(directory, SCRIPT_RESULT_NAME) }
      : {}),
  };
  const outputs = Object.fromEntries(
    ['stdout', 'stderr'].map(name => [
      name,
      {
        file: join(directory, `${name}.txt`),
        fd: openSync(join(directory, `${name}.txt`), 'wx', 0o600),
        bytes: 0,
      },
    ])
  ) as Record<'stdout' | 'stderr', CapturedOutput & { fd: number }>;
  const write = (name: 'stdout' | 'stderr', chunk: Buffer) => {
    const out = outputs[name];
    try {
      for (let at = 0; at < chunk.length;)
        at += writeSync(out.fd, chunk, at, chunk.length - at);
      out.bytes += chunk.length;
    } catch {
      // ENOSPC / EPIPE while capturing child output must not crash the MCP server.
    }
  };
  let child: ChildProcessWithoutNullStreams | undefined,
    timer: NodeJS.Timeout | undefined,
    force: NodeJS.Timeout | undefined,
    timedOut = false,
    aborted = false,
    abort: (() => void) | undefined;
  try {
    const status = await new Promise<ExitStatus>(resolve => {
      const active = spawn(process.execPath, childArgv, {
        stdio: ['pipe', 'pipe', 'pipe'],
        env: childEnv,
      });
      child = active;
      const terminate = () => {
        if (force) return;
        active.kill('SIGTERM');
        force = setTimeout(() => active.kill('SIGKILL'), 5000);
      };
      children.set(active, terminate);
      abort = () => {
        aborted = true;
        terminate();
      };
      signal?.addEventListener('abort', abort, { once: true });
      if (signal?.aborted) abort();
      // Finite plans own their step deadlines and observation window. An unrelated
      // aggregate limit would cancel valid longer plans; cancellation still terminates them.
      if (command !== 'run' && !(command === 'flow' && input.action === 'run'))
        timer = setTimeout(() => {
          timedOut = true;
          terminate();
        }, engineDeadline(input));
      child.stdout.on('data', chunk => write('stdout', chunk));
      child.stderr.on('data', chunk => write('stderr', chunk));
      child.stdin.on('error', () => {});
      child.stdin.end(stdin);
      child.once('error', error => {
        write('stderr', Buffer.from(error.message));
        resolve({ exitCode: 1 });
      });
      child.once('close', (code, signal) =>
        resolve({ exitCode: code ?? (signal === 'SIGINT' ? 130 : 143), signal })
      );
    });
    const result = await captureResult(
      {
        ...status,
        ...(timedOut ? { timedOut: true, outcomeUncertain: true } : {}),
        ...(aborted ? { cancelled: true, outcomeUncertain: true } : {}),
      },
      outputs,
      directory,
      command,
      scripts
    );
    if (!result.ok) throw failureError(result, outputs.stderr.file);
    return result;
  } finally {
    if (abort) signal?.removeEventListener('abort', abort);
    clearTimeout(timer);
    clearTimeout(force);
    if (child) children.delete(child);
    for (const out of Object.values(outputs)) {
      try {
        closeSync(out.fd);
      } catch {
        // Ignore close error during cleanup.
      }
    }
  }
}

export const invoke = async (
  command: string,
  input: ChromeInvocation,
  signal?: AbortSignal
) => {
  if (command === 'run') {
    const timers = isPureTimerPlan(input);
    if (timers) {
      throwIfCancelled(signal);
      let total = 0;
      const steps = [];
      try {
        for (const [index, ms] of timers.entries()) {
          await sleep(ms, undefined, { signal });
          total += ms;
          steps.push({
            step: index + 1,
            op: 'wait',
            status: 'complete',
            data: { mode: 'timer', waitedMs: ms },
          });
        }
      } catch (error) {
        if (
          signal?.aborted ||
          (error instanceof Error && error.name === 'AbortError')
        ) {
          throw createCancelledError(signal?.reason ?? error);
        }
        throw error;
      }
      return {
        ok: true,
        summary: [`[WAIT] timer ${total}ms complete`],
        flow: {
          requestedSteps: timers.length,
          completedSteps: timers.length,
          steps,
        },
      };
    }
  }
  if (command === 'wait' && isPureTimerWait(input)) {
    throwIfCancelled(signal);
    const ms = input.ms!;
    try {
      await sleep(ms, undefined, { signal });
    } catch (error) {
      if (
        signal?.aborted ||
        (error instanceof Error && error.name === 'AbortError')
      ) {
        throw createCancelledError(signal?.reason ?? error);
      }
      throw error;
    }
    return {
      ok: true,
      summary: [`[WAIT] timer ${ms}ms complete`],
      data: { mode: 'timer', waitedMs: ms },
    };
  }
  const prepared = engineArgs(command, input);
  if (canRunOffline(prepared.command))
    return invokeEngine(prepared, input, signal);
  const ports = targetPortKeys(input);
  const cwd = process.cwd();
  const result = await serialized(
    ports,
    () => invokeEngine(prepared, input, signal, ports),
    signal
  ).catch((error: unknown) => {
    throw withCandidateCalls(error, command, input);
  });
  if (prepared.command === 'open' && !input.dryRun) {
    const data = (
      result as {
        data?: {
          isolated?: boolean;
          defaultBrowser?: boolean;
          bridgeMode?: string;
          reused?: boolean;
          port?: string | number;
        };
      }
    )?.data;
    if (
      (data?.isolated === true ||
        data?.defaultBrowser === true ||
        data?.bridgeMode === 'remote') &&
      data?.reused === false &&
      data?.port
    ) {
      const port = String(data.port);
      ownedIsolatedBrowsers.set(`${cwd}:${port}`, { cwd, port });
    }
  } else if (prepared.command === 'dev-check' && !input.dryRun) {
    const browser = (
      result as {
        data?: {
          browser?: {
            isolated?: boolean;
            reused?: boolean;
            port?: string | number;
          };
        };
      }
    )?.data?.browser;
    if (
      browser?.isolated === true &&
      browser?.reused === false &&
      browser?.port
    ) {
      const port = String(browser.port);
      ownedIsolatedBrowsers.set(`${cwd}:${port}`, { cwd, port });
    }
  } else if (prepared.command === 'cleanup' && !input.dryRun) {
    for (const port of ports) ownedIsolatedBrowsers.delete(`${cwd}:${port}`);
  }
  return result;
};
export function stopEngine() {
  shuttingDown = true;
  for (const terminate of children.values()) terminate();
  for (const worker of activeWarmWorkers) worker.terminate();
  for (const worker of warmPool.values()) worker.terminate();
  warmPool.clear();
  notifyWarmWorkerWaiters();
}
export function closeOwnedChromeSync(): void {
  stopEngine();
  const owned = [...ownedIsolatedBrowsers.values()];
  ownedIsolatedBrowsers.clear();
  const openScript = join(scripts, 'open-browser.mjs');
  if (owned.length && existsSync(openScript)) {
    for (const { cwd, port } of owned) {
      spawnSync(process.execPath, [openScript, '--cleanup', '--port', port], {
        cwd: existsSync(cwd) ? cwd : process.cwd(),
        stdio: 'ignore',
        timeout: 6000,
        env: {
          ...process.env,
          OCTO_PORT_LOCK_HELD: heldPortEnv([port]),
        },
      });
    }
  }
  shuttingDown = false;
}
/** Stops this server's engines; a host that owns browser cleanup can retain Chrome across MCP connections. */
export async function closeChromeSession(
  browserLifetime: 'server' | 'host' = 'server'
): Promise<void> {
  const activeChildren = [...children.keys()].filter(
    c => c.exitCode === null && c.signalCode === null
  );
  const childrenExited = activeChildren.length
    ? Promise.race([
        Promise.allSettled(
          activeChildren.map(
            c =>
              new Promise<void>(resolve => {
                if (c.exitCode !== null || c.signalCode !== null) resolve();
                else {
                  c.once('close', () => resolve());
                  c.once('error', () => resolve());
                }
              })
          )
        ),
        sleep(500),
      ])
    : Promise.resolve();
  stopEngine();
  await childrenExited;
  const owned = [...ownedIsolatedBrowsers.values()];
  ownedIsolatedBrowsers.clear();
  if (browserLifetime === 'host') return;
  const openScript = join(scripts, 'open-browser.mjs');
  if (owned.length && existsSync(openScript)) {
    await Promise.allSettled(
      owned.map(({ cwd, port }) =>
        enqueuePortSlot(
          [port],
          0,
          () =>
            new Promise<void>(resolve => {
              const child = spawn(
                process.execPath,
                [openScript, '--cleanup', '--port', port],
                {
                  cwd: existsSync(cwd) ? cwd : process.cwd(),
                  stdio: 'ignore',
                  env: {
                    ...process.env,
                    OCTO_PORT_LOCK_HELD: heldPortEnv([port]),
                  },
                }
              );
              const timer = setTimeout(() => {
                child.kill('SIGTERM');
                setTimeout(() => child.kill('SIGKILL'), 1000).unref();
              }, 6000);
              timer.unref();
              child.once('error', () => {
                clearTimeout(timer);
                resolve();
              });
              child.once('close', () => {
                clearTimeout(timer);
                resolve();
              });
            })
        )
      )
    );
  }
}
