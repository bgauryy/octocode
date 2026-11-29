import type { chromeCommands } from './contract/chrome.js';

type CommandPolicy = {
  kind: 'readOnly' | 'destructive' | 'other';
  openWorld: boolean;
};

/**
 * One effects owner for public annotations and invocation scheduling.
 * Read-only commands may save capture evidence, but do not change browser, page,
 * profile or system state. Open-world commands reach Chrome, a network or another
 * system; those remain serialized even when their browser operation is read-only.
 * A command is classified by its most powerful action: flow/helper/group retain
 * their write effects, and open can launch or reuse a browser.
 */
export const annotationRules = {
  targets: { kind: 'readOnly', openWorld: true },
  snapshot: { kind: 'readOnly', openWorld: true },
  screenshot: { kind: 'readOnly', openWorld: true },
  protocol: { kind: 'readOnly', openWorld: true },
  schema: { kind: 'readOnly', openWorld: false },
  skill: { kind: 'readOnly', openWorld: false },
  query: { kind: 'readOnly', openWorld: false },
  artifact: { kind: 'readOnly', openWorld: false },
  run: { kind: 'destructive', openWorld: true },
  cdp: { kind: 'destructive', openWorld: true },
  script: { kind: 'destructive', openWorld: true },
  check: { kind: 'destructive', openWorld: true },
  cookies: { kind: 'destructive', openWorld: true },
  helper: { kind: 'destructive', openWorld: true },
  group: { kind: 'destructive', openWorld: true },
  flow: { kind: 'destructive', openWorld: true },
  cleanup: { kind: 'destructive', openWorld: true },
  open: { kind: 'other', openWorld: true },
  'dev-check': { kind: 'other', openWorld: true },
  proxy: { kind: 'other', openWorld: true },
  session: { kind: 'other', openWorld: true },
} as const satisfies Record<keyof typeof chromeCommands, CommandPolicy>;

// Only reviewed file readers are classified here; other canonical helper commands
// default to the browser queue. Query caches publish private UUID staging atomically.
const helperPolicies = {
  'snapshot-query': { kind: 'readOnly', openWorld: false },
  'measure-query': { kind: 'readOnly', openWorld: false },
  'har-pager': { kind: 'readOnly', openWorld: false },
} as const satisfies Record<string, CommandPolicy>;

/** Whether a canonical engine command can run without acquiring browser ownership. */
export function canRunOffline(command: string): boolean {
  const policy = Object.hasOwn(annotationRules, command)
    ? annotationRules[command as keyof typeof annotationRules]
    : Object.hasOwn(helperPolicies, command)
      ? helperPolicies[command as keyof typeof helperPolicies]
      : undefined;
  return policy?.kind === 'readOnly' && !policy.openWorld;
}
