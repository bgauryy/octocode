// What Firefox supports, and the one message every other call gets. Pure: no browser, no IO.

export const FIREFOX_PLAN_OPS = [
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
export const FIREFOX_ACTIONS = [
  'click',
  'dblclick',
  'rightclick',
  'fill',
  'type',
  'press',
  'hover',
  'select',
  'check',
  'uncheck',
  'focus',
  'scroll',
  'upload',
] as const;
/** Engine commands a Firefox port answers; tabs is `targets`, wait is a one-step run. */
export const FIREFOX_COMMANDS = [
  'targets',
  'run',
  'snapshot',
  'screenshot',
  'check',
  'dev-check',
  'flow',
  'group',
] as const;
/** check recipes Firefox runs, and the plan op each one is. */
export const FIREFOX_RECIPES: Record<string, string> = {
  'dev-check': 'dev-check',
  'page-snapshot': 'snapshot',
  'page-screenshot': 'screenshot',
  'page-pdf': 'pdf',
};
/** Flows Firefox runs itself over BiDi; every other flow runs its plan and is refused step by step. */
export const FIREFOX_NATIVE_FLOWS = [
  'extension-install',
  'extension-uninstall',
  'save-storage-state',
  'network-mock',
] as const;
/** Engine commands that address a browser port and therefore need Chrome. */
export const BROWSER_COMMANDS = [
  'targets',
  'run',
  'snapshot',
  'screenshot',
  'cdp',
  'protocol',
  'check',
  'script',
  'flow',
  'proxy',
  'group',
  'dev-check',
] as const;

const SUPPORTED = `Firefox (WebDriver BiDi, not CDP) supports open (cookies from a storage-state file, emulation), cleanup, tabs (list, groups, open, add, close), wait, check (${Object.keys(FIREFOX_RECIPES).join(', ')}), flow (list, show, save, run: extension-install, extension-uninstall, save-storage-state, network-mock and flows made of Firefox plan steps) and run with the ops ${FIREFOX_PLAN_OPS.join(', ')} (act: ${FIREFOX_ACTIONS.join(', ')}; observe.network, routeFromHar, dialog, preview, cache).`;

/** The message for something Firefox cannot do: names the thing, lists what works, points to Chrome. */
export const needsChrome = (what: string) =>
  `${what} needs Chrome (open without browser: "firefox"). ${SUPPORTED}`;

export function refuseCommand(command: string): string | undefined {
  if ((FIREFOX_COMMANDS as readonly string[]).includes(command))
    return undefined;
  const label: Record<string, string> = {
    cdp: 'cdp',
    protocol: 'protocol',
    script: 'script',
    proxy: 'proxy',
  };
  return needsChrome(label[command] ?? command);
}

const OPEN_FIELDS_FIREFOX = new Set([
  '--browser',
  '--port',
  '--url',
  '--headless',
  '--no-headless',
  '--visible',
  '--cleanup',
  '--dry-run',
  '--prune-days',
  '--cookies',
  '--emulation',
  '--acknowledge',
]);
const OPEN_VALUE_FLAGS = new Set([
  '--browser',
  '--port',
  '--url',
  '--prune-days',
  '--cookies',
  '--emulation',
]);

/** Open fields that only Chrome has: the first one found in the argv, as a message. */
export function refuseOpenFlags(args: readonly string[]): string | undefined {
  for (let i = 0; i < args.length; i++) {
    const arg = args[i];
    if (!arg.startsWith('--')) continue;
    if (arg === '--headless' && args[i + 1] && !args[i + 1].startsWith('--'))
      i++;
    else if (OPEN_VALUE_FLAGS.has(arg)) i++;
    if (!OPEN_FIELDS_FIREFOX.has(arg))
      return `open ${arg} is a Chrome-only field: with browser "firefox" open accepts only port, url, headless, cookies (a storage-state file), emulation and acknowledge.`;
  }
  return undefined;
}

const CONNECTION_FLAGS = new Set([
  '--port',
  '--target',
  '--target-url',
  '--group',
  '--group-index',
]);
/** Value flags a command owns besides the connection ones (run: --plan; flow: --params ...). */
const OWN_VALUE_FLAGS = ['--plan', '--options', '--json', '--params'];
/** Connection selectors Firefox cannot map (new tabs, stealth ...); `own` adds the command's own flags. */
export function refuseConnection(
  args: readonly string[],
  own: { values?: readonly string[]; booleans?: readonly string[] } = {}
): string | undefined {
  const values = new Set([...OWN_VALUE_FLAGS, ...(own.values ?? [])]);
  for (let i = 0; i < args.length; i++) {
    const arg = args[i];
    if (!arg.startsWith('--')) continue;
    if (values.has(arg) || CONNECTION_FLAGS.has(arg)) {
      i++;
      continue;
    }
    // Boolean engine defaults the invocation always adds.
    if (
      [
        '--strict-target',
        '--no-reload',
        '--keep-tab',
        '--dry-run',
        ...(own.booleans ?? []),
      ].includes(arg)
    )
      continue;
    return `connection ${arg} is Chrome-only: on Firefox a call selects its tab only with connection.port, target (a tabs id), targetUrl or group.`;
  }
  return undefined;
}

type Step = Record<string, unknown>;
const STEP_KEYS_UNSUPPORTED = ['frame', 'session'] as const;
const PLAN_KEYS_UNSUPPORTED = ['enable', 'traceEvents', 'commandMs'] as const;
const ACT_KEYS_UNSUPPORTED = ['holdMs', 'toRef', 'toSelector'] as const;

/** A plan Firefox cannot run, as one message before any step runs; undefined when every step is supported. */
export function refusePlan(plan: unknown): string | undefined {
  if (typeof plan !== 'object' || plan === null)
    return 'run needs a plan object';
  const record = plan as Record<string, unknown>;
  for (const key of PLAN_KEYS_UNSUPPORTED)
    if (record[key] !== undefined) return needsChrome(`plan.${key}`);
  const observe = record.observe as Record<string, unknown> | undefined;
  if (observe?.downloads !== undefined)
    return needsChrome('plan.observe.downloads');
  const routed = record.routeFromHar as Record<string, unknown> | undefined;
  if (routed && routed.acknowledge !== true)
    return 'plan.routeFromHar needs acknowledge: true (replaying recorded responses stands in for the network)';
  const steps = record.steps;
  if (!Array.isArray(steps)) return 'run needs plan.steps';
  for (const [index, raw] of steps.entries()) {
    const step = raw as Step;
    const at = `step ${index + 1}`;
    const op = String(step.op);
    if (!(FIREFOX_PLAN_OPS as readonly string[]).includes(op))
      return needsChrome(`${at} op ${op}`);
    for (const key of STEP_KEYS_UNSUPPORTED)
      if (step[key] !== undefined) return needsChrome(`${at} ${key}`);
    if (op === 'act') {
      const action = String(step.action);
      if (!(FIREFOX_ACTIONS as readonly string[]).includes(action))
        return needsChrome(`${at} act ${action}`);
      for (const key of ACT_KEYS_UNSUPPORTED)
        if (step[key] !== undefined) return needsChrome(`${at} act ${key}`);
    }
    if (op === 'wait' && step.loadState === 'networkIdle')
      return needsChrome(`${at} wait loadState networkIdle`);
  }
  return undefined;
}
