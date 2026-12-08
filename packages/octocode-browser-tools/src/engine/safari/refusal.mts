// What Safari supports, and the one message every other call gets. Pure: no browser, no IO.

export const SAFARI_PLAN_OPS = [
  'goto',
  'reload',
  'history',
  'act',
  'wait',
  'extract',
  'evaluate',
  'screenshot',
  'pdf',
  'snapshot',
] as const;
export const SAFARI_ACTIONS = [
  'click',
  'dblclick',
  'rightclick',
  'hover',
  'fill',
  'type',
  'clear',
  'press',
  'select',
  'check',
  'uncheck',
  'scroll',
  'focus',
  'upload',
  'drag',
] as const;
/** Engine commands a Safari port answers; tabs is `targets`, wait is a one-step run. */
export const SAFARI_COMMANDS = [
  'targets',
  'run',
  'snapshot',
  'screenshot',
] as const;

const SUPPORTED = `Safari supports open (visible window only), cleanup, tabs (list), wait, snapshot, screenshot and run with the ops ${SAFARI_PLAN_OPS.join(', ')} (act: ${SAFARI_ACTIONS.join(', ')}, plus dialog, preview and cache). It speaks W3C WebDriver through safaridriver, not CDP.`;

/** The message for something Safari cannot do: names the thing, lists what works, points to Chrome. */
export const needsChrome = (what: string) =>
  `${what} needs Chrome (open without browser: "safari"). ${SUPPORTED}`;

export function refuseCommand(command: string): string | undefined {
  if ((SAFARI_COMMANDS as readonly string[]).includes(command))
    return undefined;
  const label: Record<string, string> = {
    cdp: 'cdp',
    protocol: 'protocol',
    check: 'check recipes',
    script: 'script',
    flow: 'flow',
    proxy: 'proxy',
    group: 'tab groups',
    'dev-check': 'dev-check',
  };
  return needsChrome(label[command] ?? command);
}

const OPEN_FIELDS_SAFARI = new Set([
  '--browser',
  '--port',
  '--url',
  '--headless',
  '--no-headless',
  '--visible',
  '--cleanup',
  '--dry-run',
  '--prune-days',
]);
const OPEN_VALUE_FLAGS = new Set([
  '--browser',
  '--port',
  '--url',
  '--prune-days',
]);

/** Open fields Safari cannot honour: headless (it has no headless mode) or a Chrome-only field; first one found. */
export function refuseOpenFlags(args: readonly string[]): string | undefined {
  for (let i = 0; i < args.length; i++) {
    const arg = args[i];
    if (!arg.startsWith('--')) continue;
    if (arg === '--headless') {
      const next = args[i + 1];
      if (next && !next.startsWith('--')) i++;
      if (next !== 'false')
        return 'Safari WebDriver runs in a visible window only (safaridriver has no headless mode); omit --headless or pass --no-headless.';
      continue;
    }
    if (OPEN_VALUE_FLAGS.has(arg)) i++;
    if (!OPEN_FIELDS_SAFARI.has(arg))
      return `open ${arg} is a Chrome-only field: with browser "safari" open accepts only port, url and headless: false.`;
  }
  return undefined;
}

const CONNECTION_FLAGS = new Set(['--port', '--target', '--target-url']);
/** Connection selectors Safari cannot map (groups, new tabs, stealth ...). */
export function refuseConnection(args: readonly string[]): string | undefined {
  const own = new Set(['--plan', '--options', '--json']);
  for (let i = 0; i < args.length; i++) {
    const arg = args[i];
    if (!arg.startsWith('--')) continue;
    if (own.has(arg) || CONNECTION_FLAGS.has(arg)) {
      i++;
      continue;
    }
    if (
      ['--strict-target', '--no-reload', '--keep-tab', '--dry-run'].includes(
        arg
      )
    )
      continue;
    return `connection ${arg} is Chrome-only: on Safari a call selects its tab only with connection.port, target (a tabs id) or targetUrl.`;
  }
  return undefined;
}

type Step = Record<string, unknown>;
const STEP_KEYS_UNSUPPORTED = ['frame', 'session'] as const;
const PLAN_KEYS_UNSUPPORTED = [
  'observe',
  'routeFromHar',
  'enable',
  'traceEvents',
  'commandMs',
  'dialog',
] as const;
const ACT_KEYS_UNSUPPORTED = ['holdMs'] as const;

/** A plan Safari cannot run, as one message before any step runs; undefined when every step is supported. */
export function refusePlan(plan: unknown): string | undefined {
  if (typeof plan !== 'object' || plan === null)
    return 'run needs a plan object';
  const record = plan as Record<string, unknown>;
  for (const key of PLAN_KEYS_UNSUPPORTED)
    if (record[key] !== undefined) return needsChrome(`plan.${key}`);
  const steps = record.steps;
  if (!Array.isArray(steps)) return 'run needs plan.steps';
  for (const [index, raw] of steps.entries()) {
    const step = raw as Step;
    const at = `step ${index + 1}`;
    const op = String(step.op);
    if (!(SAFARI_PLAN_OPS as readonly string[]).includes(op))
      return needsChrome(`${at} op ${op}`);
    for (const key of STEP_KEYS_UNSUPPORTED)
      if (step[key] !== undefined) return needsChrome(`${at} ${key}`);
    if (op === 'act') {
      const action = typeof step.action === 'string' ? step.action : '';
      if (!(SAFARI_ACTIONS as readonly string[]).includes(action))
        return needsChrome(`${at} act ${action}`);
      for (const key of ACT_KEYS_UNSUPPORTED)
        if (step[key] !== undefined) return needsChrome(`${at} act ${key}`);
    }
    if (op === 'wait' && step.loadState === 'networkIdle')
      return needsChrome(`${at} wait loadState networkIdle`);
  }
  return undefined;
}

const URL_ALLOWED = /^(?:https?:\/\/|about:blank(?:[?#].*)?$)/i;
/** A refusal for a URL other than http(s) or about:blank, else undefined. */
export const urlRefusal = (url: string, where: string) =>
  URL_ALLOWED.test(url.trim())
    ? undefined
    : `[POLICY] ${where}: Safari loads only http(s) and about:blank URLs (got ${url.trim().split(':')[0]}:).`;
