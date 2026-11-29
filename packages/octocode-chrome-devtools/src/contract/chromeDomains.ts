/**
 * The CDP domain map: which domains an agent can read at once, which need an
 * `enable` in the same call, which stream events, and which hold state. One
 * data constant; the instructions render from it and a test compares it with
 * the installed Chrome's own protocol so it cannot drift.
 */
export type ChromeDomainEntry = {
  name: string;
  /** `E` needs <Domain>.enable first, `E!` also returns empty data without it, `E+DOM` also needs DOM enabled. */
  mark?: 'E' | 'E!' | 'E+DOM';
  note?: string;
};
export type ChromeDomainFamily = {
  family: string;
  label: string;
  /** Heading of the compact instruction line; a family without one stays out of the instructions (docs/cdp-domains.md still classifies by it). */
  brief?: string;
  domains: readonly ChromeDomainEntry[];
};
const d = (
  name: string,
  mark?: ChromeDomainEntry['mark'],
  note?: string
): ChromeDomainEntry => ({
  name,
  ...(mark ? { mark } : {}),
  ...(note ? { note } : {}),
});

export const chromeDomainFamilies: readonly ChromeDomainFamily[] = [
  {
    family: 'read',
    label: 'Read-now (no enable)',
    domains: [
      d('Runtime', undefined, 'evaluate'),
      d('DOM', undefined, 'query'),
      d('Page', undefined, 'tree, layout, resources'),
      d('Network', undefined, 'cookie'),
      d('Accessibility'),
      d('DOMStorage'),
      d('IndexedDB'),
      d('Storage'),
      d('Browser'),
      d('SystemInfo'),
      d('Memory'),
      d('Target'),
    ],
  },
  {
    family: 'needs-enable',
    label: 'Needs E before use',
    brief: 'Enable first (E!: empty without; E+DOM: DOM too)',
    domains: [
      d('Performance', 'E!'),
      d('CSS', 'E+DOM'),
      d('Overlay', 'E+DOM'),
      d('Profiler', 'E'),
      d('Debugger', 'E'),
      d('HeapProfiler', 'E'),
      d('ServiceWorker', 'E'),
      d('Fetch', 'E'),
      d('WebAuthn', 'E'),
      d('WebMCP', 'E'),
    ],
  },
  {
    family: 'events',
    label:
      'Event streams (enable BEFORE the action; Network/Page/DOM/DOMStorage never replay, Runtime/Log/Debugger/CSS/Audits/Animation/Media/ServiceWorker do)',
    brief:
      'Event streams (enable BEFORE the action; Network, Page, DOM, DOMStorage never replay late)',
    domains: [
      d('Network'),
      d('Page'),
      d('Log'),
      d('Audits'),
      d('Animation'),
      d('Media'),
      d('WebAudio'),
      d('ServiceWorker'),
      d('PerformanceTimeline'),
      d('Preload'),
    ],
  },
  {
    family: 'overrides',
    label: 'State overrides (die at disconnect; persist with open.emulation)',
    domains: [
      d('Emulation'),
      d('Network', undefined, 'set*'),
      d('Page', undefined, 'set*'),
      d('Overlay'),
      d('DeviceOrientation'),
    ],
  },
  {
    family: 'sessions',
    label: 'Sessions (start/stop in one run, streams via IO)',
    domains: [
      d('Debugger'),
      d('Profiler'),
      d('HeapProfiler'),
      d('Tracing'),
      d('Fetch'),
    ],
  },
  {
    family: 'virtual',
    label: 'Virtual devices (flows)',
    domains: [
      d('WebAuthn'),
      d('BluetoothEmulation'),
      d('SmartCardEmulation'),
      d('FedCm'),
      d('DeviceAccess'),
    ],
  },
];

/** The rules under the map, one line each; `tool` limits a rule to presets that have that tool. */
export const chromeDomainRules: readonly { text: string; tool?: string }[] = [
  {
    text: 'Overrides (Emulation, Network/Page set*) and sessions (Debugger, Profiler, HeapProfiler, Tracing, Fetch) live in one connection: start and stop in one run; overrides die at disconnect (open.emulation persists).',
  },
  {
    text: 'Ids (nodeId, objectId, scriptId, requestId) die on navigation; wait for load first (SPA: networkIdle) and fetch response bodies before leaving.',
  },
  {
    text: '`check --recipe cdp-domain` dumps or records any domain to files.',
    tool: 'check',
  },
];

const entryText = ({ name, mark, note }: ChromeDomainEntry) => {
  // Plain `E` is the family heading; only the exceptions carry their mark.
  const parts = [mark === 'E' ? undefined : mark, note]
    .filter(Boolean)
    .join(', ');
  return parts ? `${name}(${parts})` : name;
};

/** The map as instruction text, rendered from the data. */
export const chromeDomainMapText = (toolNames: readonly string[]) =>
  [
    "CDP map: `cdp` reaches every protocol method (scope and enable are automatic; `enable:[..]` adds domains); `protocol member:'*'` lists domains, `protocol <Domain>` its commands, enable need and playbook. Each call is a fresh connection.",
    ...chromeDomainFamilies
      .filter(({ brief }) => brief)
      .map(
        ({ brief, domains }) => `${brief}: ${domains.map(entryText).join(' ')}`
      ),
    ...chromeDomainRules
      .filter(({ tool }) => !tool || toolNames.includes(tool))
      .map(({ text }) => text),
  ].join('\n');
