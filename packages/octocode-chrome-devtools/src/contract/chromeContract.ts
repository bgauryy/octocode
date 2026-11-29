import { z } from 'zod';
import {
  chromeCommands,
  chromeGuideTopics,
  chromeHelperNames,
  chromePlanOperations,
  chromeSessionStore,
} from './chromeCommands.js';
import {
  cdpEnable,
  cdpScope,
  chromePlan,
  chromePlanStep,
} from './chromePlan.js';
import {
  chromeCheckOptions,
  chromeRecipeOptionNames,
  chromeRecipeOptions,
  deniedChromeFlag,
  foreignRecipeOptions,
  requiredRecipeOptions,
} from './chromeOptions.js';

export {
  chromePlan,
  chromePlanStep,
  chromeRecipeOptionNames,
  chromeRecipeOptions,
};

const commands = chromeCommands;
const guideTopics = chromeGuideTopics;
const checks = chromeRecipeOptions;
const positive = z.number().int().positive();
/** The full connection a call may carry; validated at call time. */
const connection = z.strictObject({
  port: positive.max(65535).optional(),
  target: z.string().min(1).optional(),
  targetUrl: z.string().min(1).optional(),
  group: z.string().min(1).optional(),
  groupIndex: z.number().int().nonnegative().optional(),
  newTab: z.string().min(1).optional(),
  closeTab: z.boolean().optional(),
  keepTab: z.boolean().optional(),
  stealth: z.boolean().optional(),
});
const portField = positive
  .max(65535)
  .optional()
  .describe('Debugging port; default 9222.');
/**
 * The connection as advertised: the selectors and the port. closeTab, keepTab
 * and stealth stay accepted (the strict `connection` validates every call)
 * but are not advertised.
 */
const advertisedConnection = z
  .looseObject({
    port: portField,
    target: z.string().min(1).optional().describe('Tab id from targets.'),
    targetUrl: z.string().min(1).optional().describe('Unique URL substring.'),
    group: z.string().min(1).optional().describe('Group name from group.'),
    groupIndex: z
      .number()
      .int()
      .nonnegative()
      .optional()
      .describe('Tab position in the group; default 0.'),
    newTab: z.string().min(1).optional().describe('Open this URL in a tab.'),
  })
  .describe(
    'One selector: target, targetUrl, newTab or group.'
  ) as unknown as typeof connection;
/** For tools that list or read the browser and ignore tab selectors. */
const portShape = { port: portField };
const portConnection = z
  .looseObject(portShape)
  .describe('Browser to read.') as unknown as z.ZodObject<
  typeof portShape,
  z.core.$strict
>;
const listItem = z
  .string()
  .min(1)
  .regex(/^[^,]+$/, 'One entry per item; no commas');
const params = z
  .record(z.string(), z.unknown())
  .describe(
    'Open CDP params. A value may be a reference {"$step":N,"pointer":"/root/nodeId"} to an earlier cdp result (not wrapped in /result), or {"$event":id,"pointer":...}.'
  );
const origin = z
  .string()
  .regex(/^https?:\/\/[^\s/?#,]+$/, 'http(s) origin with no path')
  .refine(value => {
    try {
      return new URL(value).origin === value;
    } catch {
      return false;
    }
  }, 'Use an origin such as https://app.example.com');
const featureName = z
  .string()
  .regex(/^[A-Za-z][A-Za-z0-9_]*$/, 'Plain feature name; no commas or spaces');
const featureList = (what: string) =>
  z.array(featureName).min(1).optional().describe(what);
const launchOnlyNote =
  ' Fresh launch only (not with attach); a running browser reports launchFlagsIgnored.';
const launchOnly = (text: string) => `${text}${launchOnlyNote}`;
const chromeFlag = z
  .string()
  .regex(
    /^--[a-z][a-z0-9-]*(=[^\s,]*)?$/,
    'Use --name or --name=value; no spaces or commas'
  )
  .superRefine((entry, ctx) => {
    const denied = deniedChromeFlag(entry);
    if (denied)
      ctx.addIssue({
        code: 'custom',
        message: `${entry.split('=')[0]} is refused: ${denied.reason}`,
      });
  });
/**
 * Advanced fresh-launch options. `open.launch` advertises a plain object; the
 * contract validates it against this schema, so attach refuses it.
 */
export const chromeLaunchSchema = z.strictObject({
  enableFeatures: featureList(
    launchOnly('Chrome features to enable, plain names such as WebMCP.')
  ),
  disableFeatures: featureList(
    launchOnly('Chrome features to disable, plain names.')
  ),
  blinkFeatures: featureList(
    launchOnly(
      'Blink runtime features to enable (--enable-blink-features), plain names.'
    )
  ),
  windowSize: z
    .string()
    .regex(/^\d{2,5}x\d{2,5}$/, 'WIDTHxHEIGHT, such as 1280x800')
    .optional()
    .describe(launchOnly('Browser window size, WIDTHxHEIGHT.')),
  userAgent: z
    .string()
    .regex(/^[^\r\n]+$/, 'One line')
    .optional()
    .describe(launchOnly('User-Agent override.')),
  proxy: z
    .strictObject({
      server: z.string().min(1).regex(/^\S+$/).optional(),
      bypassList: z.string().min(1).regex(/^\S+$/).optional(),
      pacUrl: z.string().min(1).regex(/^\S+$/).optional(),
    })
    .refine(value => Object.keys(value).length > 0, 'Give at least one key')
    .optional()
    .describe(launchOnly('Browser proxy: server, bypassList and pacUrl.')),
  chromePath: z
    .string()
    .regex(/^[^\r\n]+$/, 'One line')
    .optional()
    .describe(launchOnly('Browser executable to launch.')),
  chromeFlags: z
    .array(chromeFlag)
    .min(1)
    .optional()
    .describe(
      launchOnly(
        'Extra browser flags, each --name or --name=value; flags that weaken isolation or that a typed field owns are refused. The reply lists appliedFlags.'
      )
    ),
});
const launchFieldKeys = Object.keys(chromeLaunchSchema.shape);
/**
 * Emulation kept for a browser and applied on every later call. `open.emulation`
 * advertises a plain object; the contract validates it against this schema.
 */
export const chromeEmulationSchema = z.strictObject({
  width: positive.optional().describe('Viewport width in CSS pixels.'),
  height: positive.optional().describe('Viewport height in CSS pixels.'),
  deviceScaleFactor: z.number().positive().optional().describe('Pixel ratio.'),
  mobile: z.boolean().optional().describe('Mobile viewport semantics.'),
  userAgent: z
    .string()
    .regex(/^[^\r\n]+$/, 'One line')
    .optional()
    .describe('User-Agent override.'),
  colorScheme: z
    .enum(['light', 'dark', 'no-preference'])
    .optional()
    .describe('prefers-color-scheme.'),
  reducedMotion: z.boolean().optional().describe('prefers-reduced-motion.'),
  timezone: z.string().min(1).optional().describe('IANA zone, Europe/Paris.'),
  locale: z.string().min(1).optional().describe('BCP 47 tag, fr-FR.'),
  geolocation: z
    .strictObject({
      latitude: z.number().min(-90).max(90),
      longitude: z.number().min(-180).max(180),
      accuracy: z.number().nonnegative().optional(),
    })
    .optional()
    .describe('Spoofs location; needs acknowledge: true on open.'),
  cpuThrottle: z.number().min(1).optional().describe('CPU slowdown factor.'),
  touch: z.boolean().optional().describe('Touch events.'),
  reset: z.boolean().optional().describe('true clears all; excludes others.'),
});
const openUrl = z
  .string()
  .regex(
    /^(https?:\/\/[^\s,]+|about:blank)$/,
    'http(s) or about:blank; no commas'
  );
const core = { connection: advertisedConnection.optional() };
const portOnly = { connection: portConnection.optional() };
/** The cookie sources, validated at call time; `from` advertises one opaque object. */
const cookieSource = z
  .union([
    z.strictObject({
      default: z
        .literal(true)
        .describe(
          'Auto-resolve default cookies: workspace .octocode/storage-state.json, Chrome DevToolsActivePort, or unlocked Default profile.'
        ),
    }),
    z.strictObject({
      port: positive.max(65535).describe('Live Chrome port to read from.'),
    }),
    z.strictObject({
      profile: z
        .string()
        .min(1)
        .describe(
          'Real profile name; its browser must be fully quit. Not Google Chrome 136+.'
        ),
      sourcePort: positive
        .max(65535)
        .optional()
        .describe(
          'Port the profile launches on; default 9333, must differ from to.port.'
        ),
      chromePath: z
        .string()
        .min(1)
        .optional()
        .describe('Browser that owns the profile.'),
    }),
    z.strictObject({
      storageState: z
        .string()
        .min(1)
        .describe('Playwright-style storage-state JSON file.'),
    }),
  ])
  .describe(
    'Exactly one cookie source: default, port, profile or storageState.'
  );
const groupNamePattern =
  /^(?:[\p{L}\p{N}\p{Extended_Pictographic}])(?:[\p{L}\p{N}\p{Extended_Pictographic}._-]|\uFE0F|\u200D| (?=[\p{L}\p{N}\p{Extended_Pictographic}])){0,63}$/u;
const groupName = z
  .string()
  .regex(
    groupNamePattern,
    '1-64 chars (letters, digits, emoji, . _ -, or single internal spaces)'
  );
const openCookiesSchema = z.strictObject({
  domains: z
    .array(listItem)
    .min(1)
    .optional()
    .describe('Confirmed registrable domains, e.g. ["github.com"].'),
  from: z
    .union([z.literal('default'), cookieSource])
    .optional()
    .describe('Cookie source; defaults to "default".'),
  urls: z.array(listItem).optional(),
});
/**
 * The plan as advertised: ordered steps that each need an `op`, plus the
 * plan-level options. The contract validates the plan against the strict
 * `chromePlan` at call time, so the advertised JSON schema stays small.
 */
const advertisedEnable = z
  .array(z.string())
  .optional()
  .describe('CDP domains to enable first, in dependency order.');
const {
  observe: _observe,
  routeFromHar: _routeFromHar,
  traceEvents: _traceEvents,
  commandMs: _commandMs,
  settleMs: _settleMs,
  ...advertisedPlanOptions
} = chromePlan.shape;
const advertisedPlan = z
  .looseObject({
    ...advertisedPlanOptions,
    enable: advertisedEnable,
    steps: z
      .array(
        z.looseObject({
          op: z.enum(Object.keys(chromePlanOperations)).describe('Operation.'),
        })
      )
      .min(1)
      .describe(
        'Run in order; stop at the first failing step that is not optional. Fields per op: schema with command run and operation.'
      ),
  })
  .describe(
    'Typed plan. Also accepts observe, traceEvents, commandMs and settleMs; schema with command run lists them.'
  );
export const chromeShapes = {
  open: {
    port: positive
      .max(65535)
      .optional()
      .describe('Debugging port; default 9222.'),
    url: z.string().min(1).optional().describe('Page to open first.'),
    headless: z
      .boolean()
      .optional()
      .describe(
        'Headless window (default true; false when visible requested; defaultBrowser always visible).'
      ),
    group: groupName
      .optional()
      .describe(
        "Group ('Octocode🐙' mandatory on defaultBrowser, default on cookies/profile; 'false' disables)."
      ),
    cookies: z
      .looseObject({})
      .optional()
      .describe(
        'Import approved cookies/localStorage ({domains, from?}); needs acknowledge: true.'
      ),
    allowOrigins: z
      .array(origin)
      .min(1)
      .optional()
      .describe(
        'Allowed navigation origins, e.g. https://app.example.com (mistake guard).'
      ),
    attach: z
      .boolean()
      .optional()
      .describe(
        'Attach to Chrome on port (never launches); needs port + acknowledge.'
      ),
    defaultBrowser: z
      .boolean()
      .optional()
      .describe(
        "Connect to user's default Chrome (visible, 'Octocode🐙'); needs acknowledge: true."
      ),
    acknowledge: z
      .literal(true)
      .optional()
      .describe(
        'Explicit user consent for attach, defaultBrowser, cookies or geolocation.'
      ),
    noSandbox: z
      .boolean()
      .optional()
      .describe('Disable Chrome sandbox (opt-in for non-root Linux).'),
    launch: z
      .record(z.string(), z.unknown())
      .optional()
      .describe('Advanced launch options; see schema --command open.'),
    emulation: z
      .looseObject({})
      .optional()
      .describe(
        'Persistent viewport, colorScheme, userAgent, timezone, locale, geolocation, cpuThrottle, touch; {reset:true} clears.'
      ),
  },
  group: {
    action: z
      .enum(['open', 'add', 'list', 'close'])
      .describe(
        'open creates a group; add opens more tabs in it; list shows groups; close ends one tab or the group.'
      ),
    name: groupName
      .optional()
      .describe("Group name (e.g. 'Octocode🐙'); required by add and close."),
    urls: z
      .array(openUrl)
      .min(1)
      .optional()
      .describe('open or add: http(s) or about:blank URLs, one tab each.'),
    private: z
      .boolean()
      .optional()
      .describe(
        'open: true (default) isolates cookies and storage in a context disposed on close; false uses the default context.'
      ),
    background: z
      .boolean()
      .optional()
      .describe('open or add: do not focus tabs.'),
    newWindow: z.boolean().optional().describe('open only: use a new window.'),
    tab: z
      .string()
      .min(1)
      .optional()
      .describe('close only: close this targetId, not the group.'),
    port: positive.max(65535).describe('Debugging port of the browser.'),
  },
  cleanup: {
    port: positive
      .max(65535)
      .optional()
      .describe('Debugging port of the browser to stop.'),
    dryRun: z.boolean().optional().describe('List only; stop nothing.'),
  },
  artifact: {
    file: z
      .string()
      .min(1)
      .optional()
      .describe('Saved file path from files or evidence.'),
    format: z
      .enum(['text', 'json', 'binary'])
      .optional()
      .describe('Read as text, parsed JSON or base64 binary.'),
    pointer: z.string().optional().describe('JSON pointer into the file.'),
    offset: z
      .number()
      .int()
      .nonnegative()
      .optional()
      .describe('Start position, in source bytes.'),
    length: positive
      .max(20000)
      .optional()
      .describe('Window size in source bytes; max 20000.'),
    sha256: z
      .string()
      .regex(/^[a-f0-9]{64}$/)
      .optional()
      .describe('Pin the expected file hash.'),
  },
  query: {
    file: z
      .string()
      .min(1)
      .optional()
      .describe('Saved file path from files or evidence.'),
    format: z
      .enum(['json', 'jsonl', 'text', 'binary'])
      .optional()
      .describe(
        'Rows mode: json (one document) or jsonl (one row per line). Window mode: text, json (parsed) or binary (base64).'
      ),
    pointer: z
      .string()
      .optional()
      .describe(
        'JSON pointer: rows mode, to the row array; window mode, to the value to read.'
      ),
    cursor: z
      .number()
      .int()
      .nonnegative()
      .optional()
      .describe('Rows mode: row offset to start at.'),
    limit: positive
      .max(300)
      .optional()
      .describe('Rows mode: rows per page; max 300.'),
    where: z
      .array(
        z.strictObject({
          path: z.string().describe('Dotted path or JSON pointer in a row.'),
          op: z
            .enum(['eq', 'ne', 'contains', 'gte', 'lte', 'exists'])
            .describe(
              'Comparison; ne is eq negated; exists needs no value (value false means absent).'
            ),
          value: z
            .unknown()
            .optional()
            .describe('Value to compare; only exists may omit it.')
            .superRefine((value, ctx) => {
              if (
                typeof value === 'number' &&
                (!Number.isFinite(value) ||
                  (Number.isInteger(value) && !Number.isSafeInteger(value)))
              )
                ctx.addIssue({
                  code: 'custom',
                  message:
                    'Use an integer string for exact values outside the safe integer range',
                });
            }),
        })
      )
      .optional()
      .describe('Rows mode: row filters, all must match.'),
    select: z
      .array(z.string())
      .optional()
      .describe('Rows mode: row paths to keep.'),
    offset: z
      .number()
      .int()
      .nonnegative()
      .optional()
      .describe('Window mode: start position, in source bytes.'),
    length: positive
      .max(20000)
      .optional()
      .describe('Window mode: window size in source bytes; max 20000.'),
    sha256: z
      .string()
      .regex(/^[a-f0-9]{64}$/)
      .optional()
      .describe('Pin the expected file hash.'),
  },
  cookies: {
    from: z
      .record(z.string(), z.unknown())
      .optional()
      .describe(
        'Exactly one source: {port} of a live Chrome; {profile, sourcePort?, chromePath?} of a real profile whose browser is fully quit (not Google Chrome 136+; sourcePort default 9333, differs from to.port); or {storageState} Playwright-style JSON file. Prefer storageState, then port.'
      ),
    to: z
      .strictObject({
        port: positive.max(65535).describe('Chrome port that receives them.'),
      })
      .optional()
      .describe('Inject into this isolated Chrome and read back.'),
    confirmDomains: z
      .array(listItem)
      .optional()
      .describe(
        'Required, at least one, for from.port and from.profile: registrable domains whose cookies (and subdomains) move. No wildcards, schemes, ports or public suffixes.'
      ),
    urls: z
      .array(listItem)
      .optional()
      .describe('Keep only cookies that domain-match these URLs.'),
    exportStorageState: z
      .string()
      .min(1)
      .optional()
      .describe(
        'Write a storage-state file (mode 0600) under the workspace output directory.'
      ),
    dryRun: z.boolean().optional().describe('Count and names only; no inject.'),
    acknowledgeSecrets: z
      .literal(true)
      .optional()
      .describe(
        'Required with typed fields: true after the user approves moving session secrets. Values are never printed.'
      ),
  },
  script: {
    ...core,
    file: z
      .string()
      .min(1)
      .optional()
      .describe('Module (.mjs or .js) exporting async run(cdp).'),
    acknowledge: z
      .literal(true)
      .optional()
      .describe(
        "Required with file: true. Runs custom code with full CDP access: only for the user's task and with the user's consent."
      ),
  },
  skill: {
    topic: z
      .enum(guideTopics)
      .optional()
      .describe('Guide topic; default operating.'),
    offset: z
      .number()
      .int()
      .nonnegative()
      .optional()
      .describe('Start position, in source bytes.'),
    length: positive
      .max(20000)
      .optional()
      .describe('Source bytes to read; max 20000.'),
  },
  run: { ...core, plan: advertisedPlan },
  cdp: {
    ...core,
    method: z
      .string()
      .regex(/^[A-Za-z_][A-Za-z0-9_]*\.[A-Za-z_][A-Za-z0-9_]*$/)
      .describe('Domain.method; protocol looks names up.'),
    params: params.optional(),
    acknowledge: z
      .boolean()
      .optional()
      .describe('true after the user approves a sensitive method.'),
    enable: advertisedEnable,
    scope: cdpScope.describe(
      'auto retries browser-level methods on the browser target; page or browser forces one. Without a tab in connection, browser needs no tab and auto uses the browser when several or no tabs are open.'
    ),
  },
  protocol: {
    ...portOnly,
    member: z
      .string()
      .min(1)
      .optional()
      .describe(
        "Domain, Domain.member, or '*' to list every domain and the enable each needs."
      ),
    search: z
      .string()
      .min(1)
      .optional()
      .describe(
        "Keyword across domains, methods, events and types; for the domain index use member: '*'."
      ),
  },
  targets: portOnly,
  snapshot: {
    ...core,
    options: z.strictObject(checks['page-snapshot']).optional(),
  },
  screenshot: {
    ...core,
    options: z.strictObject(checks['page-screenshot']).optional(),
  },
  check: {
    ...core,
    recipe: z.enum(Object.keys(checks)).describe('Recipe name.'),
    options: z
      .record(z.string(), z.unknown())
      .optional()
      .describe(
        'Recipe options; schema with command check and recipe lists the fields.'
      ),
  },
  'dev-check': {
    url: z
      .string()
      .regex(/^https?:\/\/\S+$/)
      .describe('http(s) page to load.'),
    port: positive
      .max(65535)
      .optional()
      .describe('Isolated Chrome port; default 9222.'),
    visible: z
      .boolean()
      .optional()
      .describe('Launch a visible window; default headless.'),
    waitUntil: z
      .enum(['load', 'networkIdle'])
      .optional()
      .describe(
        'load (default), or networkIdle: load, then no pending request for idleMs.'
      ),
    idleMs: z
      .number()
      .int()
      .nonnegative()
      .optional()
      .describe('Quiet window for networkIdle; default 500.'),
    timeoutMs: positive
      .optional()
      .describe('Wait ceiling; default 30000. Evidence so far is returned.'),
    keepTab: z
      .boolean()
      .optional()
      .describe('Keep the tab for later calls; default closes it.'),
  },
  session: {
    action: z
      .enum(['start', 'list', 'show', 'close'])
      .describe(
        'start binds a new session to the Chrome on port; list, show and close read or end existing sessions.'
      ),
    id: z
      .string()
      .regex(new RegExp(chromeSessionStore.sessionIdPattern))
      .optional()
      .describe('Session id from start or list; required by show and close.'),
    port: positive
      .max(65535)
      .optional()
      .describe('Chrome debugging port start binds; default 9222.'),
  },
  proxy: {
    action: z
      .enum(['start', 'status', 'stop'])
      .describe(
        'start serves a loopback-only, token-protected CDP passthrough to the browser on port; status and stop read or end it.'
      ),
    port: positive
      .max(65535)
      .describe('Browser CDP port the proxy forwards to.'),
    listenPort: positive
      .max(65535)
      .optional()
      .describe(
        'Loopback port the proxy listens on; start only; default any free port.'
      ),
    log: z
      .boolean()
      .optional()
      .describe('start only: save the CDP method log as a capture.'),
  },
  flow: {
    ...core,
    action: z
      .enum(['list', 'show', 'run', 'save'])
      .describe(
        "list names built-in and saved flows; show returns one flow's params, postconditions and plan; run executes it; save stores plan under name in the workspace."
      ),
    name: z
      .string()
      .regex(/^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/, 'Letters, digits, . _ -')
      .optional()
      .describe('Flow name; required by show, run and save.'),
    params: z
      .record(z.string(), z.union([z.string(), z.number(), z.boolean()]))
      .optional()
      .describe('Flow parameter values.'),
    plan: z
      .record(z.string(), z.unknown())
      .optional()
      .describe(
        "save only: a plan shaped like run's plan (schema --command run); the engine validates it before writing."
      ),
  },
  schema: {
    command: z
      .enum(Object.keys(commands))
      .optional()
      .describe('Tool to describe; omit for the overview.'),
    operation: z
      .string()
      .optional()
      .describe('Focus on one plan operation; requires command: run.'),
    recipe: z.string().optional().describe('Requires command: check.'),
  },
} satisfies Record<string, z.ZodRawShape>;
/** The `helper` gateway: one of the named helpers, with its own CLI arguments. */
const helperShape = {
  name: z.enum(chromeHelperNames).describe('Helper to run.'),
  args: z
    .array(z.string())
    .default([])
    .describe('CLI arguments, no shell; ["--help"] shows usage.'),
};
type Inputs = {
  [K in keyof typeof chromeShapes]: z.infer<
    z.ZodObject<(typeof chromeShapes)[K]>
  >;
};
type InputUnion =
  Inputs[keyof Inputs] | z.infer<z.ZodObject<typeof helperShape>>;
type Keys<T> = T extends unknown ? keyof T : never;
type Value<T, K extends PropertyKey> = T extends unknown
  ? K extends keyof T
    ? T[K]
    : never
  : never;
export type ChromeInvocation = {
  [K in Keys<InputUnion>]?: Value<InputUnion, K>;
};
const shapeByName: ReadonlyMap<string, z.ZodRawShape> = new Map(
  Object.entries({ ...chromeShapes, helper: helperShape })
);
const chromeShapeFor = (name: string): z.ZodRawShape => {
  const shape = shapeByName.get(name);
  if (!shape) throw Error(`Unknown Chrome command ${name}`);
  return shape;
};

type RefineInput = Record<string, unknown>;
type RefineCtx = z.RefinementCtx;
const issue = (ctx: RefineCtx, path: (string | number)[], message: string) =>
  ctx.addIssue({ code: 'custom', path, message });

const refineSchemaInput = (input: RefineInput, ctx: RefineCtx) => {
  const named = (key: string, command: string, valid: readonly string[]) => {
    const value = input[key];
    if (value === undefined) return;
    if (input.command !== command)
      issue(ctx, [key], `${key} requires command: ${command}`);
    else if (typeof value !== 'string' || !valid.includes(value))
      issue(
        ctx,
        [key],
        `Unknown ${key} ${typeof value === 'string' ? value : JSON.stringify(value)}; valid: ${valid.join(', ')}`
      );
  };
  named('recipe', 'check', Object.keys(checks));
  named('operation', 'run', Object.keys(chromePlanOperations));
};

const refineSessionInput = (input: RefineInput, ctx: RefineCtx) => {
  const action = String(input.action);
  const needsId = action === 'show' || action === 'close';
  if (needsId !== (input.id !== undefined))
    issue(
      ctx,
      ['id'],
      needsId ? `${action} requires id` : `${action} does not take id`
    );
  if (input.port !== undefined && action !== 'start')
    issue(ctx, ['port'], 'port applies only to start');
};

const isSet = (value: unknown) => value !== undefined && value !== false;
const refineCdpEnable = (input: RefineInput, ctx: RefineCtx) => {
  const parsed = cdpEnable.safeParse(input.enable);
  if (!parsed.success)
    for (const found of parsed.error.issues)
      issue(ctx, ['enable', ...found.path.map(String)], found.message);
};
const refineEmulation = (input: RefineInput, ctx: RefineCtx) => {
  const emulation = z
    .record(z.string(), z.unknown())
    .safeParse(input.emulation);
  if (!emulation.success) return;
  const parsed = chromeEmulationSchema.safeParse(emulation.data);
  if (!parsed.success)
    for (const found of parsed.error.issues)
      issue(ctx, ['emulation', ...found.path.map(String)], found.message);
  const others = Object.keys(emulation.data).filter(key => key !== 'reset');
  if (emulation.data.reset === true && others.length > 0)
    issue(ctx, ['emulation', 'reset'], 'reset cannot combine with other keys');
  if (isSet(emulation.data.geolocation) && input.acknowledge !== true)
    issue(
      ctx,
      ['acknowledge'],
      "emulation.geolocation requires acknowledge: true: it spoofs the browser's location, only with the user's consent"
    );
};
const refineOpenInput = (input: RefineInput, ctx: RefineCtx) => {
  if (input.attach === true) {
    if (input.port === undefined) issue(ctx, ['port'], 'attach requires port');
    if (input.acknowledge !== true)
      issue(
        ctx,
        ['acknowledge'],
        "attach requires acknowledge: true, only after the user explicitly agrees to expose the browser's logged-in pages and cookies"
      );
    for (const key of ['url', 'headless', 'noSandbox', 'cookies'])
      if (isSet(input[key]))
        issue(ctx, [key], `attach cannot combine with ${key}`);
  }
  if (input.defaultBrowser === true) {
    if (input.acknowledge !== true)
      issue(
        ctx,
        ['acknowledge'],
        "defaultBrowser requires acknowledge: true, only after the user explicitly agrees to expose their default browser's logged-in pages and cookies"
      );
    if (
      input.group !== undefined &&
      input.group !== 'Octocode🐙' &&
      input.group !== 'true' &&
      input.group !== true
    ) {
      issue(
        ctx,
        ['group'],
        "defaultBrowser always uses the 'Octocode🐙' group so agent tabs stay isolated from your personal tabs"
      );
    }
    for (const key of ['headless', 'attach', 'noSandbox', 'cookies'])
      if (isSet(input[key]))
        issue(ctx, [key], `defaultBrowser cannot combine with ${key}`);
  }
  if (input.cookies !== undefined) {
    if (input.acknowledge !== true)
      issue(
        ctx,
        ['acknowledge'],
        'cookies on open requires acknowledge: true, only after the user explicitly approves copying cookies for the named domains'
      );
    const parsedCookies = openCookiesSchema.safeParse(input.cookies);
    if (!parsedCookies.success) {
      for (const found of parsedCookies.error.issues)
        issue(ctx, ['cookies', ...found.path.map(String)], found.message);
    } else {
      const fromVal = parsedCookies.data.from;
      const isStorageState =
        typeof fromVal === 'object' &&
        fromVal !== null &&
        'storageState' in fromVal;
      if (!isStorageState && !(parsedCookies.data.domains?.length ?? 0)) {
        issue(
          ctx,
          ['cookies', 'domains'],
          'cookies.domains needs at least one domain unless from.storageState is set'
        );
      }
    }
  }
  refineEmulation(input, ctx);
  const launch = z.record(z.string(), z.unknown()).safeParse(input.launch);
  if (!launch.success) return;
  const parsed = chromeLaunchSchema.safeParse(launch.data);
  if (!parsed.success)
    for (const found of parsed.error.issues)
      issue(ctx, ['launch', ...found.path.map(String)], found.message);
  if (input.attach === true)
    for (const key of launchFieldKeys)
      if (isSet(launch.data[key]))
        issue(ctx, ['launch', key], `attach cannot combine with ${key}`);
};

/** Which optional `group` fields each action takes; anything else is refused. */
const groupFields: Record<string, readonly string[]> = {
  open: ['name', 'urls', 'private', 'background', 'newWindow'],
  add: ['name', 'urls', 'background'],
  list: [],
  close: ['name', 'tab'],
};
const refineGroupInput = (input: RefineInput, ctx: RefineCtx) => {
  const action = String(input.action);
  const allowed = groupFields[action] ?? [];
  for (const key of [
    'name',
    'urls',
    'private',
    'background',
    'newWindow',
    'tab',
  ])
    if (input[key] !== undefined && !allowed.includes(key))
      issue(ctx, [key], `${key} does not apply to ${action}`);
  for (const key of action === 'open' ? [] : ['name'])
    if (input[key] === undefined && allowed.includes(key))
      issue(ctx, [key], `${action} requires ${key}`);
  if (action === 'add' && input.urls === undefined)
    issue(ctx, ['urls'], 'add requires urls');
  if (input.port === undefined) issue(ctx, ['port'], 'port is required');
};

const refineProxyInput = (input: RefineInput, ctx: RefineCtx) => {
  if (input.action === 'start') return;
  for (const key of ['listenPort', 'log'])
    if (input[key] !== undefined)
      issue(ctx, [key], `${key} applies only to start`);
};

const refineFlowInput = (input: RefineInput, ctx: RefineCtx) => {
  const action = String(input.action);
  const named = action !== 'list';
  if (named !== (input.name !== undefined))
    issue(
      ctx,
      ['name'],
      named ? `${action} requires name` : 'list does not take name'
    );
  if ((action === 'save') !== (input.plan !== undefined))
    issue(
      ctx,
      ['plan'],
      action === 'save' ? 'save requires plan' : 'plan applies only to save'
    );
};

const refineCheckOptions = (input: RefineInput, ctx: RefineCtx) => {
  const options =
    typeof input.options === 'object' && input.options !== null
      ? Object.fromEntries(Object.entries(input.options))
      : {};
  const parsed = chromeCheckOptions.safeParse(options);
  if (!parsed.success)
    for (const found of parsed.error.issues)
      issue(ctx, ['options', ...found.path.map(String)], found.message);
  for (const key of requiredRecipeOptions[String(input.recipe)] ?? [])
    if (options[key] === undefined)
      issue(ctx, ['options', key], `${String(input.recipe)} requires ${key}`);
  for (const key of foreignRecipeOptions(String(input.recipe), options))
    issue(
      ctx,
      ['options', key],
      `${String(input.recipe)} does not read ${key}`
    );
};

const refineConnection = (
  selected: z.infer<typeof connection>,
  ctx: RefineCtx
) => {
  const selectors = [
    selected.target,
    selected.targetUrl,
    selected.newTab,
  ].filter(Boolean);
  if (selectors.length > 1)
    issue(
      ctx,
      ['connection'],
      'Use one target selector: target, targetUrl or newTab'
    );
  if (selected.keepTab && selected.closeTab)
    issue(
      ctx,
      ['connection', 'closeTab'],
      'keepTab and closeTab cannot both be true'
    );
  if (
    selected.group !== undefined &&
    (selected.target || selected.targetUrl || selected.newTab)
  )
    issue(
      ctx,
      ['connection', 'group'],
      'group cannot combine with target, targetUrl or newTab'
    );
  if (selected.groupIndex !== undefined && selected.group === undefined)
    issue(ctx, ['connection', 'groupIndex'], 'groupIndex requires group');
};

const queryRowFields = ['cursor', 'limit', 'where', 'select'] as const;
const queryWindowFields = ['offset', 'length'] as const;
/** `query` has two modes that must not mix: rows (cursor, limit, where, select) and window (offset, length). */
const refineQueryModes = (input: RefineInput, ctx: RefineCtx) => {
  const rows = queryRowFields.filter(key => input[key] !== undefined);
  const window = queryWindowFields.filter(key => input[key] !== undefined);
  const mode =
    'rows mode (cursor, limit, where, select; format json|jsonl) or window mode (offset, length; format text|json|binary)';
  if (rows.length && window.length)
    issue(
      ctx,
      [window.at(0) ?? 'offset'],
      `query reads ${mode}; ${window.join(', ')} cannot combine with ${rows.join(', ')}`
    );
  if (rows.length && (input.format === 'text' || input.format === 'binary'))
    issue(
      ctx,
      ['format'],
      `format ${input.format} is window mode; ${rows.join(', ')} belong to rows mode`
    );
  if (window.length && input.format === 'jsonl')
    issue(
      ctx,
      ['format'],
      `format jsonl is rows mode; ${window.join(', ')} belong to window mode`
    );
};

const refineFile = (name: string, input: RefineInput, ctx: RefineCtx) => {
  if (name === 'query') refineQueryModes(input, ctx);
  if (['query', 'artifact', 'script'].includes(name) && !input.file)
    issue(ctx, ['file'], 'file is required');
  if (name === 'script' && input.file && input.acknowledge !== true)
    issue(
      ctx,
      ['acknowledge'],
      'acknowledge: true is required with file: the module runs custom code'
    );
};

/** Validates the plan against the strict plan schema; the advertised one stays small. */
const refinePlan = (input: RefineInput, ctx: RefineCtx) => {
  const parsed = chromePlan.safeParse(input.plan);
  if (!parsed.success)
    for (const found of parsed.error.issues)
      issue(ctx, ['plan', ...found.path.map(String)], found.message);
  else {
    const seen = new Set<string>();
    parsed.data.steps.forEach((step, index) => {
      const name = 'save' in step ? step.save : undefined;
      if (name === undefined) return;
      if (seen.has(name))
        issue(ctx, ['plan', 'steps', index, 'save'], `save "${name}" repeats`);
      seen.add(name);
    });
  }
};

const refineCookies = (input: RefineInput, ctx: RefineCtx) => {
  const from = z.record(z.string(), z.unknown()).safeParse(input.from);
  const to = z.record(z.string(), z.unknown()).safeParse(input.to);
  if (!from.success) issue(ctx, ['from'], 'from is required');
  else {
    const source = cookieSource.safeParse(from.data);
    if (!source.success)
      for (const found of source.error.issues)
        issue(ctx, ['from', ...found.path.map(String)], found.message);
  }
  if (input.acknowledgeSecrets !== true)
    issue(ctx, ['acknowledgeSecrets'], 'acknowledgeSecrets: true is required');
  if (!to.success && input.exportStorageState === undefined)
    issue(ctx, ['to'], 'Give to.port, exportStorageState or both');
  const live = from.success && !('storageState' in from.data);
  const domains = Array.isArray(input.confirmDomains)
    ? input.confirmDomains
    : [];
  if (live && domains.length === 0)
    issue(
      ctx,
      ['confirmDomains'],
      'confirmDomains needs at least one domain for from.default, from.port and from.profile'
    );
  if (
    from.success &&
    to.success &&
    from.data.profile !== undefined &&
    (from.data.sourcePort ?? 9333) === to.data.port
  )
    issue(ctx, ['from', 'sourcePort'], 'sourcePort must differ from to.port');
};

/**
 * Fields a call accepts but the tool does not advertise: they stay out of the
 * schema clients load on connect.
 */
const unadvertisedShapes: Record<string, z.ZodRawShape> = {
  'dev-check': { fullPage: z.boolean().optional() },
};
/** The shape clients see: every field a tool advertises, and no more. */
export const chromeAdvertisedSchemaFor = (name: string) =>
  z.strictObject(chromeShapeFor(name));
export const chromeSchemaFor = (name: string) =>
  z
    .strictObject({ ...chromeShapeFor(name), ...unadvertisedShapes[name] })
    .superRefine((input, ctx) => {
      if (name === 'schema') refineSchemaInput(input, ctx);
      if (name === 'session') refineSessionInput(input, ctx);
      if (name === 'check') refineCheckOptions(input, ctx);
      if (name === 'cookies') refineCookies(input, ctx);
      if (name === 'open') refineOpenInput(input, ctx);
      if (name === 'cdp') refineCdpEnable(input, ctx);
      if (name === 'group') refineGroupInput(input, ctx);
      if (name === 'proxy') refineProxyInput(input, ctx);
      if (name === 'flow') refineFlowInput(input, ctx);
      if (input.connection !== undefined) {
        const selected = connection.safeParse(input.connection);
        if (selected.success) refineConnection(selected.data, ctx);
        else
          for (const found of selected.error.issues)
            issue(
              ctx,
              ['connection', ...found.path.map(String)],
              found.message
            );
      }
      if (name === 'run') refinePlan(input, ctx);
      refineFile(name, input, ctx);
    });

type FieldJson = {
  type?: string | string[];
  description?: string;
  pattern?: string;
  enum?: unknown[];
  const?: unknown;
  anyOf?: FieldJson[];
  items?: FieldJson;
  properties?: Record<string, FieldJson>;
  required?: string[];
  $ref?: string;
};
type FieldDoc = { type: string; description?: string; pattern?: string };
/** Compact type text of one JSON-schema node, with `$ref`s resolved. */
const kindOf = (node: FieldJson, defs: Record<string, FieldJson>): string => {
  const at = node.$ref ? defs[node.$ref.replace('#/$defs/', '')] : undefined;
  if (at) return kindOf(at, defs);
  if (node.anyOf)
    return [...new Set(node.anyOf.map(one => kindOf(one, defs)))].join('|');
  if (node.enum) return node.enum.map(one => JSON.stringify(one)).join('|');
  if (node.const !== undefined) return JSON.stringify(node.const);
  if (node.type === 'array')
    return `${node.items ? kindOf(node.items, defs) : 'any'}[]`;
  if (node.properties)
    return `{${Object.entries(node.properties)
      .map(
        ([key, one]) =>
          `${key}${node.required?.includes(key) ? '' : '?'}: ${kindOf(one, defs)}`
      )
      .join(', ')}}`;
  return [node.type ?? 'any'].flat().join('|').replace('integer', 'number');
};
/** Field list for the `schema` command: types and descriptions read from the validating schema itself. */
const fieldGuide = (schema: z.ZodType): Record<string, FieldDoc> => {
  const json = z.toJSONSchema(schema, {
    io: 'input',
    unrepresentable: 'any',
  }) as {
    properties?: Record<string, FieldJson>;
    $defs?: Record<string, FieldJson>;
  };
  const defs = json.$defs ?? {};
  return Object.fromEntries(
    Object.entries(json.properties ?? {}).map(([key, node]) => [
      key,
      {
        type: kindOf(node, defs),
        ...(node.description ? { description: node.description } : {}),
        ...(node.pattern ? { pattern: node.pattern } : {}),
      },
    ])
  );
};
/** A value that satisfies a field's first alternative, for examples. */
const sampleValue = (type: string): unknown => {
  const first = type.split('|')[0] ?? '';
  return first === 'number'
    ? 1000
    : first === 'boolean' || first === 'true'
      ? true
      : first.startsWith('"')
        ? (JSON.parse(first) as unknown)
        : first.endsWith('[]')
          ? []
          : '<value>';
};
/** Fields of `open.launch`, each validated at call time. */
export const chromeLaunchGuide = {
  fields: fieldGuide(chromeLaunchSchema),
  example: {
    launch: { windowSize: '1280x800', enableFeatures: ['WebMCP'] },
  },
};
/** Fields of `open.emulation`, each validated at call time. */
export const chromeEmulationGuide = {
  fields: fieldGuide(chromeEmulationSchema),
  example: { emulation: { colorScheme: 'dark', width: 390, height: 844 } },
};
/** Fields of one `check` recipe, its required options and a minimal example. */
const recipeGuide = (recipe: string) => {
  const fields = fieldGuide(
    z.strictObject(
      Object.fromEntries(
        Object.entries(checks)
          .filter(([name]) => name === recipe)
          .flatMap(([, shape]) => Object.entries(shape))
      )
    )
  );
  const required = requiredRecipeOptions[recipe] ?? [];
  const sample =
    required.length > 0 ? required : Object.keys(fields).slice(0, 1);
  return {
    fields,
    required,
    example: {
      recipe,
      options: Object.fromEntries(
        sample.map(key => [key, sampleValue(fields[key]?.type ?? '')])
      ),
    },
  };
};

export const chromeRecipeGuides = Object.fromEntries(
  Object.keys(checks).map(recipe => [recipe, recipeGuide(recipe)])
);

/** Fields of every plan operation with types, enums and required flags, read from the strict step schemas. */
export const chromePlanOperationGuides = Object.fromEntries(
  chromePlanStep.options.map(step => {
    const fields = fieldGuide(step);
    const { required = [] } = z.toJSONSchema(step, {
      io: 'input',
      unrepresentable: 'any',
    }) as { required?: string[] };
    const { op: _op, ...rest } = fields;
    return [
      step.shape.op.value,
      {
        required: required.filter(key => key !== 'op'),
        fields: rest,
      },
    ];
  })
);

export const chromeOutputLimits = {
  steps: 8,
  extractionRows: 3,
  continuationRows: 50,
  extractionBytes: 1000,
  cdpBytes: 1200,
  stepBytes: 4000,
} as const;
