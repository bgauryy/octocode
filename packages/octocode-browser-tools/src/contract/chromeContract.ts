import { z } from 'zod';
import {
  chromeCommands,
  chromeGuideTopics,
  chromeHelperNames,
  chromeInputExamples,
  chromePlanOperations,
  chromeSessionStore,
} from './chromeCommands.ts';
import {
  cdpEnable,
  cdpScope,
  chromePlan,
  chromePlanStep,
} from './chromePlan.ts';
import {
  chromeCheckOptions,
  chromeRecipeOptionNames,
  chromeRecipeOptions,
  deniedChromeFlag,
  foreignRecipeOptions,
  requiredRecipeOptions,
} from './chromeOptions.ts';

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
  .describe('CDP port (default 9222).');
/**
 * The connection as advertised: the selectors and the port. closeTab, keepTab
 * and stealth stay accepted (the strict `connection` validates every call)
 * but are not advertised so the 15-tool surface stays under its token budget.
 */
const advertisedConnection = z
  .looseObject({
    port: portField,
    target: z.string().min(1).optional().describe('Tab targetId.'),
    targetUrl: z.string().min(1).optional().describe('Unique URL substring.'),
    group: z.string().min(1).optional().describe('Tab group name.'),
    groupIndex: z
      .number()
      .int()
      .nonnegative()
      .optional()
      .describe('0-based tab in group.'),
    newTab: z.string().min(1).optional().describe('Open URL in new tab.'),
  })
  .describe(
    'Open-tab selector (open first; no url/headless).'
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
  .describe('CDP params (supports $step / $event JSON-pointer refs).');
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
const groupNameMessage =
  '1-64 chars (letters, digits, emoji, . _ -, or single internal spaces)';
/** Plain min/max on the wire to save 350+ regex chars; `groupNamePattern` validates at call time. */
const advertisedGroupName = z.string().min(1).max(64);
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
  exportStorageState: z
    .string()
    .min(1)
    .optional()
    .describe('Write a storage-state file (mode 0600) under workspace output.'),
  dryRun: z.boolean().optional().describe('Count and names only; no inject.'),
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
        'Ordered steps; stops on first non-optional failure (optional: true skips, "break" exits loop). Per-op fields: schema {command:"run", operation}.'
      ),
  })
  .describe(
    'Plan {steps: [{op, ...}], observe?: {network?, downloads?, afterMs?}, enable?, waitMs?}.'
  );
export const chromeShapes = {
  open: {
    port: portField,
    url: z.string().min(1).optional().describe('Initial URL.'),
    browser: z
      .enum(['chrome', 'firefox', 'safari'])
      .optional()
      .describe('Engine: chrome (default), firefox or safari.'),
    headless: z
      .boolean()
      .optional()
      .describe('Headless window (default true; false for visible).'),
    group: z
      .union([advertisedGroupName, z.boolean()])
      .optional()
      .describe(
        "Tab group ('Octocode🐙' on defaultBrowser/cookies; false disables)."
      ),
    cookies: z
      .looseObject({})
      .optional()
      .describe(
        'Import approved cookies/localStorage ({domains, from?, ...}); needs acknowledge.'
      ),
    allowOrigins: z
      .array(origin)
      .min(1)
      .optional()
      .describe('Allowed navigation origins.'),
    attach: z
      .boolean()
      .optional()
      .describe('Attach to existing Chrome on port; needs port + acknowledge.'),
    defaultBrowser: z
      .boolean()
      .optional()
      .describe(
        "Connect to user's visible default Chrome ('Octocode🐙'); needs acknowledge: true."
      ),
    remote: z
      .string()
      .min(1)
      .optional()
      .describe(
        'Remote browser ws(s):// or http(s):// URL; needs acknowledge.'
      ),
    acknowledge: z
      .literal(true)
      .optional()
      .describe(
        'User consent for attach, defaultBrowser, remote, cookies or geolocation.'
      ),
    noSandbox: z
      .boolean()
      .optional()
      .describe('Disable Chrome sandbox (non-root Linux).'),
    launch: z
      .record(z.string(), z.unknown())
      .optional()
      .describe(
        'Advanced launch flags; call schema {command:"open"} for fields.'
      ),
    emulation: z
      .looseObject({})
      .optional()
      .describe(
        'Persistent viewport, colorScheme, userAgent, timezone, locale, geolocation, cpuThrottle, touch; {reset:true} clears.'
      ),
  },
  tabs: {
    action: z
      .enum(['list', 'groups', 'open', 'add', 'close'])
      .optional()
      .describe(
        'Default list (open tabs); groups lists tab groups; open/add/close manage groups or tabs.'
      ),
    port: portField,
    name: advertisedGroupName
      .optional()
      .describe("Group name (e.g. 'Octocode🐙'); required by open/add."),
    urls: z
      .array(openUrl)
      .min(1)
      .optional()
      .describe('open or add: http(s) or about:blank URLs, one tab each.'),
    private: z
      .boolean()
      .optional()
      .describe('open: isolated context disposed on close (default true).'),
    background: z
      .boolean()
      .optional()
      .describe('open or add: keep tabs in background.'),
    newWindow: z.boolean().optional().describe('open: use a new window.'),
    tab: z.string().min(1).optional().describe('close: targetId to close.'),
  },
  wait: {
    ...core,
    ms: positive
      .optional()
      .describe('Timer pause in ms (standalone or after condition).'),
    ref: z.string().min(1).optional().describe('eN ref from latest snapshot.'),
    selector: z
      .string()
      .min(1)
      .optional()
      .describe('Visible CSS selector to wait for.'),
    role: z
      .string()
      .min(1)
      .optional()
      .describe('Accessible role; pair with name.'),
    name: z
      .string()
      .min(1)
      .optional()
      .describe('Accessible name (text, aria-label or aria-labelledby).'),
    nth: z
      .number()
      .int()
      .nonnegative()
      .optional()
      .describe('0-based match index.'),
    exact: z.boolean().optional().describe('Exact name match.'),
    value: z
      .union([z.string(), z.number(), z.boolean()])
      .optional()
      .describe('Expected element/page text.'),
    text: z.string().min(1).optional().describe('Visible page text.'),
    url: z.string().min(1).optional().describe('URL, path or substring.'),
    expression: z
      .string()
      .min(1)
      .optional()
      .describe('JS predicate (awaits Promises) until truthy.'),
    loadState: z
      .enum(['load', 'networkIdle'])
      .optional()
      .describe('Document load or networkIdle.'),
    idleMs: z
      .number()
      .int()
      .nonnegative()
      .optional()
      .describe('Quiet ms for networkIdle (default 500).'),
    frame: z
      .strictObject({
        id: z.string().min(1).optional().describe('Frame target ID.'),
        url: z.string().min(1).optional().describe('Frame URL substring.'),
        selector: z.string().min(1).optional().describe('iframe CSS selector.'),
      })
      .optional()
      .describe('Frame scope: {url}, {selector} or {id}.'),
    timeoutMs: positive.optional().describe('Deadline in ms (default 8000).'),
  },
  cleanup: {
    port: portField,
    dryRun: z
      .boolean()
      .optional()
      .describe('List only; stop or delete nothing.'),
    pruneDays: positive
      .optional()
      .describe('Also prune saved captures older than N days.'),
  },
  query: {
    file: z
      .string({ error: 'file is required' })
      .min(1, 'file is required')
      .describe('Saved file path from files or evidence.'),
    format: z
      .enum(['json', 'jsonl', 'text', 'binary'])
      .optional()
      .describe('Rows: json|jsonl. Window: text|json|binary.'),
    pointer: z
      .string()
      .optional()
      .describe('JSON pointer to row array or window target.'),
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
            .describe('Comparison (exists omits value; false means absent).'),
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
      .describe('Window mode: byte offset.'),
    length: positive
      .max(20000)
      .optional()
      .describe('Window mode: byte length (max 20000).'),
    sha256: z
      .string()
      .regex(/^[a-f0-9]{64}$/)
      .optional()
      .describe('Pin the expected file hash.'),
  },
  script: {
    ...core,
    file: z
      .string({ error: 'file is required' })
      .min(1, 'file is required')
      .describe(
        'Module (.mjs or .js) exporting async run(cdp); return JSON data.'
      ),
    acknowledge: z
      .literal(true, {
        error:
          'acknowledge: true is required with file: the module runs custom code',
      })
      .describe('Required user consent to run custom CDP module.'),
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
      'auto routes page vs browser target; page or browser forces one.'
    ),
  },
  protocol: {
    ...portOnly,
    member: z
      .string()
      .min(1)
      .optional()
      .describe("Domain, Domain.member, or '*' for domain index."),
    search: z
      .string()
      .min(1)
      .optional()
      .describe('Keyword across domains, methods, events and types.'),
  },
  check: {
    ...core,
    recipe: z.enum(Object.keys(checks)).describe('Recipe name.'),
    options: z
      .record(z.string(), z.unknown())
      .optional()
      .describe(
        'Recipe options (e.g. {DEV_URL}, {COVERAGE_URL}); schema {command:"check", recipe} lists fields.'
      ),
  },
  session: {
    action: z
      .enum(['start', 'list', 'show', 'close'])
      .describe('start, list, show or close session.'),
    id: z
      .string()
      .regex(new RegExp(chromeSessionStore.sessionIdPattern))
      .optional()
      .describe('Session id (required for show/close).'),
    port: positive
      .max(65535)
      .optional()
      .describe('Chrome port for start (default 9222).'),
  },
  proxy: {
    action: z
      .enum(['start', 'status', 'stop'])
      .describe('start, status or stop loopback CDP proxy.'),
    port: positive.max(65535).describe('Browser CDP port to forward to.'),
    listenPort: positive
      .max(65535)
      .optional()
      .describe('Proxy listen port (start only).'),
    log: z.boolean().optional().describe('Save CDP method log (start only).'),
  },
  flow: {
    ...core,
    action: z
      .enum(['list', 'show', 'run', 'save'])
      .describe('list flows, show params/plan, run flow, or save plan.'),
    name: z
      .string()
      .regex(/^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/, 'Letters, digits, . _ -')
      .optional()
      .describe('Flow name (required for show/run/save).'),
    params: z
      .record(z.string(), z.union([z.string(), z.number(), z.boolean()]))
      .optional()
      .describe('Flow parameter values.'),
    plan: z
      .record(z.string(), z.unknown())
      .optional()
      .describe('Plan or {description?, params?, plan} playbook (save).'),
  },
  schema: {
    command: z
      .enum(Object.keys(commands))
      .optional()
      .describe('Tool to describe; omit for overview.'),
    operation: z
      .string()
      .optional()
      .describe('Plan operation (requires command: "run").'),
    recipe: z.string().optional().describe('Requires command: "check".'),
    topic: z
      .enum(guideTopics)
      .optional()
      .describe(
        'Guide topic or alias (e.g. sourcemap, stealth; operating indexes all 20; omit command).'
      ),
    offset: z
      .number()
      .int()
      .nonnegative()
      .optional()
      .describe('Guide byte offset.'),
    length: positive
      .max(20000)
      .optional()
      .describe('Guide byte length (max 20000).'),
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
const advertisedWaitShape = {
  ...core,
  ms: positive.optional().describe('Timer pause in ms.'),
  ref: z.string().min(1).optional().describe('eN snapshot ref.'),
  selector: z.string().min(1).optional().describe('Visible CSS selector.'),
  role: z.string().min(1).optional().describe('Accessible role.'),
  name: z.string().min(1).optional().describe('Accessible name.'),
  text: z.string().min(1).optional().describe('Visible page text.'),
  url: z.string().min(1).optional().describe('URL or path substring.'),
  loadState: z
    .enum(['load', 'networkIdle'])
    .optional()
    .describe('Document load or networkIdle.'),
  timeoutMs: positive.optional().describe('Deadline in ms (default 8000).'),
};
const shapeByName: ReadonlyMap<string, z.ZodRawShape> = new Map(
  Object.entries({ ...chromeShapes, helper: helperShape })
);
const advertisedShapeByName: ReadonlyMap<string, z.ZodRawShape> = new Map(
  Object.entries({
    ...chromeShapes,
    wait: advertisedWaitShape,
    helper: helperShape,
  })
);
const chromeShapeFor = (name: string): z.ZodRawShape => {
  const shape = shapeByName.get(name);
  if (!shape) throw Error(`Unknown Chrome command ${name}`);
  return shape;
};
const chromeAdvertisedShapeFor = (name: string): z.ZodRawShape => {
  const shape = advertisedShapeByName.get(name);
  if (!shape) throw Error(`Unknown Chrome command ${name}`);
  return shape;
};

type RefineInput = Record<string, unknown>;
type RefineCtx = z.RefinementCtx;
const issue = (ctx: RefineCtx, path: (string | number)[], message: string) =>
  ctx.addIssue({ code: 'custom', path, message });

const refineSchemaInput = (input: RefineInput, ctx: RefineCtx) => {
  const hasGuide =
    input.topic !== undefined ||
    input.offset !== undefined ||
    input.length !== undefined;
  const hasContract =
    input.command !== undefined ||
    input.operation !== undefined ||
    input.recipe !== undefined;
  if (hasGuide && hasContract) {
    issue(
      ctx,
      ['topic'],
      'Guide fields (topic, offset, length) cannot combine with contract fields (command, operation, recipe)'
    );
    return;
  }
  if (hasGuide && input.topic === undefined) {
    issue(ctx, ['topic'], 'topic is required with offset or length');
    return;
  }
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

const refineWaitInput = (input: RefineInput, ctx: RefineCtx) => {
  const hasTargetOrCondition = [
    'ms',
    'ref',
    'selector',
    'role',
    'name',
    'value',
    'text',
    'url',
    'expression',
    'loadState',
  ].some(key => input[key] !== undefined);
  if (!hasTargetOrCondition) {
    issue(
      ctx,
      ['ms'],
      'wait needs at least one condition (selector, role+name, ref, text, value, url, expression, loadState) or timer (ms)'
    );
  }
  if (
    input.frame !== undefined &&
    typeof input.frame === 'object' &&
    input.frame !== null
  ) {
    const frameObj = input.frame as Record<string, unknown>;
    const frameKeys = Object.keys(frameObj);
    if (!frameKeys.length) {
      issue(ctx, ['frame'], 'frame needs id, url or selector');
    } else if (frameObj.selector !== undefined && frameKeys.length !== 1) {
      issue(
        ctx,
        ['frame', 'selector'],
        'frame.selector cannot combine with id or url'
      );
    }
  }
  if (typeof input.value === 'number' && !Number.isFinite(input.value)) {
    issue(ctx, ['value'], 'value must be finite');
  }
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
  if (input.browser === 'firefox') {
    for (const key of [
      'launch',
      'defaultBrowser',
      'attach',
      'remote',
      'group',
      'noSandbox',
      'allowOrigins',
      'proxy',
    ])
      if (isSet(input[key]))
        issue(
          ctx,
          [key],
          `${key} is Chrome-only: with browser "firefox" open accepts port, url, headless, cookies, emulation and acknowledge`
        );
  }
  if (input.browser === 'safari') {
    if (input.headless === true)
      issue(
        ctx,
        ['headless'],
        'safari runs in a visible window only (Apple safaridriver provides no headless mode); omit headless or pass headless: false'
      );
    for (const key of [
      'launch',
      'cookies',
      'defaultBrowser',
      'attach',
      'remote',
      'group',
      'noSandbox',
      'allowOrigins',
      'emulation',
      'proxy',
      'acknowledge',
    ])
      if (isSet(input[key]))
        issue(
          ctx,
          [key],
          `${key} is not supported with browser "safari": open accepts port, url and headless: false`
        );
  }
  if (
    typeof input.group === 'string' &&
    input.group !== 'false' &&
    input.group !== 'true' &&
    !groupNamePattern.test(input.group)
  ) {
    issue(ctx, ['group'], groupNameMessage);
  }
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
  if (isSet(input.remote)) {
    if (input.acknowledge !== true)
      issue(
        ctx,
        ['acknowledge'],
        "remote requires acknowledge: true, only after the user explicitly agrees to send this session's pages, cookies and typed input to the remote browser's provider"
      );
    if (
      typeof input.remote === 'string' &&
      !/^(?:wss?|https?):\/\/[^\s/]+/i.test(input.remote.trim())
    )
      issue(
        ctx,
        ['remote'],
        'remote needs a ws://, wss://, http:// or https:// URL'
      );
    for (const key of [
      'headless',
      'attach',
      'defaultBrowser',
      'noSandbox',
      'cookies',
      'group',
      'proxy',
      'launch',
    ])
      if (isSet(input[key]))
        issue(ctx, [key], `remote cannot combine with ${key}`);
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

const tabsFields: Record<string, readonly string[]> = {
  list: [],
  groups: [],
  open: ['name', 'urls', 'private', 'background', 'newWindow'],
  add: ['name', 'urls', 'background'],
  close: ['name', 'tab'],
};
const refineTabsInput = (input: RefineInput, ctx: RefineCtx) => {
  const action = typeof input.action === 'string' ? input.action : 'list';
  const allowed = tabsFields[action] ?? [];
  if (typeof input.name === 'string' && !groupNamePattern.test(input.name))
    issue(ctx, ['name'], groupNameMessage);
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
  if (action === 'add') {
    if (input.name === undefined) issue(ctx, ['name'], 'add requires name');
    if (input.urls === undefined) issue(ctx, ['urls'], 'add requires urls');
  }
  if (action === 'close' && input.name === undefined && input.tab === undefined)
    issue(ctx, ['name'], 'close requires name or tab');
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

/** The shape clients see: every field a tool advertises, and no more. */
export const chromeAdvertisedSchemaFor = (name: string) =>
  z.strictObject(chromeAdvertisedShapeFor(name));
export const chromeSchemaFor = (name: string) =>
  z.strictObject(chromeShapeFor(name)).superRefine((input, ctx) => {
    if (name === 'schema') refineSchemaInput(input, ctx);
    if (name === 'wait') refineWaitInput(input, ctx);
    if (name === 'session') refineSessionInput(input, ctx);
    if (name === 'check') refineCheckOptions(input, ctx);
    if (name === 'open') refineOpenInput(input, ctx);
    if (name === 'cdp') refineCdpEnable(input, ctx);
    if (name === 'tabs') refineTabsInput(input, ctx);
    if (name === 'proxy') refineProxyInput(input, ctx);
    if (name === 'flow') refineFlowInput(input, ctx);
    if (input.connection !== undefined) {
      const selected = connection.safeParse(input.connection);
      if (selected.success) refineConnection(selected.data, ctx);
      else
        for (const found of selected.error.issues)
          issue(ctx, ['connection', ...found.path.map(String)], found.message);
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
/** Full fields of `wait`, including advanced conditions omitted from the compact wire schema. */
export const chromeWaitGuide = {
  fields: fieldGuide(z.strictObject(chromeShapes.wait)),
  example: chromeInputExamples.wait,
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
