import { z } from 'zod';

/**
 * Recipe options for `snapshot`, `screenshot` and `check`, keyed by the
 * environment names the engine reads. Booleans also accept "1"/"0" and
 * numbers accept decimal text, the forms earlier callers sent.
 */
const flag = z
  .union([z.boolean(), z.enum(['0', '1'])])
  .meta({ id: 'optionFlag' });
const number = z
  .union([z.number(), z.string().regex(/^-?\d+(\.\d+)?$/)])
  .meta({ id: 'optionNumber' });
const scalar = z.union([z.string(), z.number(), z.boolean()]);
/** Positive whole number, as a number or its decimal text. */
const count = z.union([
  z.number().int().positive(),
  z.string().regex(/^[1-9]\d*$/, 'Positive whole number'),
]);
/** Whole number from 0, as a number or its decimal text. */
const countOrZero = z.union([
  z.number().int().nonnegative(),
  z.string().regex(/^\d+$/, 'Whole number from 0'),
]);
const pageUrl = z.string().min(1).describe('Page to load first.');
const listEntry = z
  .string()
  .min(1)
  .regex(/^[^,\r\n]+$/, 'One entry per item; no commas or newlines');

const snapshot = {
  SNAPSHOT_DEPTH: number.optional().describe('Max tree depth; default all.'),
  SNAPSHOT_WAIT_SELECTOR: z.string().optional(),
  SNAPSHOT_WAIT_TEXT: z.string().optional(),
  SNAPSHOT_WAIT_MS: number.optional().describe('Wait ceiling; default 8000.'),
  SNAPSHOT_MAX: number.optional().describe('Refs per page, 1-300; 60.'),
  SNAPSHOT_PAGE: number.optional().describe('Ref page to print; default 1.'),
  SNAPSHOT_TEXT: number
    .optional()
    .describe('Print the first N page-text chars, max 4000.'),
  SNAPSHOT_ROOT: z
    .string()
    .optional()
    .describe('Only this CSS selector, eN ref or rN region.'),
  SNAPSHOT_VIEWPORT: flag.optional().describe('Only elements in view.'),
  SNAPSHOT_OUTLINE: flag
    .optional()
    .describe('Print landmarks and headings instead of refs.'),
  SNAPSHOT_CONTEXT: flag
    .optional()
    .describe('false drops row context and inferred names.'),
  SNAPSHOT_URLS: flag.optional().describe('Append link targets.'),
  SNAPSHOT_CLICKABLE: flag
    .optional()
    .describe('false skips cursor:pointer and onclick detection.'),
  SNAPSHOT_FIND: z
    .string()
    .min(1)
    .optional()
    .describe('Text, or /regex/flags: print only matches.'),
  SNAPSHOT_STDOUT: z
    .literal('summary')
    .optional()
    .describe('Print a summary; refs stay on disk.'),
};
const screenshot = {
  SHOT_FULL: flag.optional().describe('Whole page, in tiles.'),
  SHOT_SELECTOR: z.string().optional().describe('Clip to this element.'),
  SHOT_FORMAT: z.enum(['jpeg', 'png']).optional(),
  SHOT_QUALITY: number.optional().describe('JPEG quality 30-95; 70.'),
  SHOT_SCALE: number.optional().describe('0.25-1; default 1.'),
  SHOT_ANNOTATE: z
    .union([flag, z.string().regex(/^e\d+-e?\d+$/)])
    .optional()
    .describe('Draw snapshot refs; a range like e20-e80 limits them.'),
};
const measure = {
  MEASURE_URL: z.string().optional().describe('Page to load first.'),
  MEASURE_EXISTING: flag.optional().describe('Measure the current page.'),
};
const dom = Object.fromEntries(
  [
    'DOM_SELECTOR',
    'DOM_REF',
    'DOM_ROLE',
    'DOM_NAME',
    'DOM_ACTION',
    'DOM_VALUE',
    'DOM_STABILITY_MS',
    'DOM_INPUT',
    'DOM_KEY',
    'DOM_SETTLE_MS',
    'DOM_DIALOG',
    'DOM_STEPS',
    'DOM_WAIT_TEXT',
    'DOM_WAIT_MS',
    'DOM_TO_REF',
    'DOM_TO_SELECTOR',
    'DOM_DIFF',
    'DOM_TRACE_EVENTS',
  ].map(key => [key, scalar.optional()])
);

export const chromeRecipeOptions = {
  'page-snapshot': snapshot,
  'page-screenshot': screenshot,
  'dom-operations-check': dom,
  'live-har-monitor': {
    MONITOR_MS: number.optional().describe('Window in ms; default 30000.'),
    MONITOR_URL: z.string().optional().describe('Page to load first.'),
    SLOW_MS: number.optional().describe('Slow request in ms; 1000.'),
    MAX_STDOUT_ITEMS: number.optional().describe('Printed rows; 10.'),
    MONITOR_TIMEOUT_MS: count
      .optional()
      .describe(
        'Bound in ms on Chrome answers beyond the window (setup, bodies, worker audits, source maps, cleanup); default 30000.'
      ),
  },
  'network-body-har-fetch-check': {
    BODY_URL: z.string().optional().describe('Page to load first.'),
    BODY_MATCH: z.string().optional().describe('Response URL substring.'),
    BODY_WAIT_MS: number.optional().describe('Max 30000; default 3000.'),
    BODY_TIMEOUT_MS: count
      .optional()
      .describe(
        'Bound in ms on Chrome answers beyond the window (setup, bodies, worker audits, cleanup); default 30000.'
      ),
  },
  'network-measure-check': {
    ...measure,
    NET_WAIT_MS: number.optional(),
    NET_SLOW_MS: number.optional().describe('Slow request in ms; 1000.'),
    NET_TIMEOUT_MS: count
      .optional()
      .describe(
        'Bound in ms on Chrome answers beyond the window (setup, worker audits, cleanup); default 30000.'
      ),
  },
  'performance-measure-check': {
    ...measure,
    PERF_WAIT_MS: number.optional(),
    PERF_SLOW_RESOURCE_MS: number.optional(),
  },
  'storage-measure-check': { ...measure, STORAGE_WAIT_MS: number.optional() },
  'webmcp-tools': {
    WEBMCP_ACTION: z
      .enum(['list', 'invoke'])
      .optional()
      .describe('list (default) or invoke a named page WebMCP tool.'),
    WEBMCP_TOOL: z
      .string()
      .optional()
      .describe('Tool name for WEBMCP_ACTION=invoke.'),
    WEBMCP_INPUT: z
      .string()
      .optional()
      .describe('JSON object string matching the tool inputSchema.'),
    WEBMCP_FRAME: z.string().optional().describe('Frame id when ambiguous.'),
    WEBMCP_WAIT_MS: number
      .optional()
      .describe('Discovery window after load in ms; default 2500.'),
  },
  'script-sources': {
    SCRIPTS_URL: pageUrl.optional(),
    SCRIPTS_RELOAD: flag.optional().describe('Reload the current page.'),
    SCRIPTS_MATCH: z
      .string()
      .min(1)
      .optional()
      .describe('Save only scripts whose url contains this text.'),
    SCRIPTS_INLINE: flag
      .optional()
      .describe('Also save inline scripts that have no url.'),
  },
  'source-map': {
    SOURCEMAP_SCRIPT: z
      .string()
      .min(1)
      .optional()
      .describe('Required: script url or scriptId.'),
    SOURCEMAP_POSITIONS: z
      .string()
      .regex(
        /^\d+:\d+(,\d+:\d+)*$/,
        'Comma list of line:column, such as 1:2048,1:4096'
      )
      .optional()
      .describe('Generated line:column positions to map to originals.'),
    SOURCEMAP_LIST_SOURCES: flag.optional().describe('List original sources.'),
    SOURCEMAP_SAVE_SOURCES: flag
      .optional()
      .describe('Save sourcesContent files.'),
  },
  'storage-dump': {
    STORAGE_DUMP_URL: pageUrl.optional(),
    STORAGE_DUMP_INCLUDE_VALUES: flag
      .optional()
      .describe('Write values to the saved file only; never stdout.'),
    STORAGE_DUMP_IDB_RECORDS: count
      .optional()
      .describe('IndexedDB records per store; none by default.'),
  },
  'network-events': {
    NETEVENTS_URL: pageUrl.optional(),
    NETEVENTS_MS: count.optional().describe('Required: window in ms.'),
    NETEVENTS_MATCH: z
      .string()
      .min(1)
      .optional()
      .describe('Keep requests whose url contains this text.'),
    NETEVENTS_KINDS: z
      .array(z.enum(['websocket', 'sse', 'http']))
      .min(1)
      .optional()
      .describe('Kinds to record; default all.'),
    NETEVENTS_TIMEOUT_MS: count
      .optional()
      .describe(
        'Bound in ms on Chrome answers beyond the window (setup, worker audits, cleanup); default 30000.'
      ),
  },
  'cdp-domain': {
    CDPDOM_DOMAIN: z
      .string()
      .min(1)
      .optional()
      .describe('Required: domain name, such as Performance.'),
    CDPDOM_MODE: z
      .enum(['dump', 'events', 'both'])
      .optional()
      .describe('dump reads getters, events records them; default both.'),
    CDPDOM_MS: z
      .union([
        z.number().int().min(100),
        z.string().regex(/^[1-9]\d{2,}$/, 'Whole number from 100'),
      ])
      .optional()
      .describe('Event window in ms, from 100; default 2000.'),
    CDPDOM_METHODS: z
      .array(z.string().regex(/^[A-Za-z_][A-Za-z0-9_]*$/))
      .min(1)
      .optional()
      .describe('Extra parameterless commands to run in the dump.'),
    CDPDOM_URL: pageUrl.optional(),
  },
  'page-html': {
    PAGEHTML_URL: pageUrl.optional(),
    PAGEHTML_SELECTOR: z
      .string()
      .min(1)
      .optional()
      .describe('Save only the outer HTML of matches; default the page.'),
    PAGEHTML_FRAMES: flag.optional().describe('Also save each child frame.'),
    PAGEHTML_SHADOW: flag
      .optional()
      .describe('Serialize open and closed shadow roots.'),
  },
  'page-archive': {
    ARCHIVE_URL: pageUrl.optional(),
  },
  'page-resources': {
    RES_URL: pageUrl.optional(),
    RES_TYPES: z
      .array(
        z.enum([
          'document',
          'stylesheet',
          'script',
          'image',
          'font',
          'media',
          'xhr',
          'fetch',
          'other',
        ])
      )
      .min(1)
      .optional()
      .describe('Resource types to save; default all.'),
    RES_BINARY: flag.optional().describe('Also save binary bodies.'),
    RES_MATCH: z
      .string()
      .min(1)
      .optional()
      .describe('Save only resources whose url contains this text.'),
  },
  'console-log': {
    CONSOLE_URL: pageUrl.optional(),
    CONSOLE_MS: count.optional().describe('Required: window in ms.'),
    CONSOLE_LEVELS: z
      .array(z.enum(['log', 'info', 'warning', 'error', 'debug']))
      .min(1)
      .optional()
      .describe('Levels to record; default all.'),
  },
  downloads: {
    DL_URL: z.string().min(1).optional().describe('Required: page to load.'),
    DL_CLICK_SELECTOR: z
      .string()
      .min(1)
      .optional()
      .describe('Element to click to start the download.'),
    DL_MS: count.optional().describe('Required: window in ms.'),
    DL_ACKNOWLEDGE: z
      .literal(true)
      .optional()
      .describe("Required true: downloading files needs the user's consent."),
  },
  'network-conditions': {
    NETCOND_URL: z
      .string()
      .min(1)
      .optional()
      .describe('Required: page to load.'),
    NETCOND_OFFLINE: flag.optional(),
    NETCOND_LATENCY_MS: countOrZero.optional().describe('Added latency in ms.'),
    NETCOND_DOWN_KBPS: count.optional().describe('Download throughput.'),
    NETCOND_UP_KBPS: count.optional().describe('Upload throughput.'),
    NETCOND_BLOCK_URLS: z
      .array(z.string().min(1))
      .min(1)
      .optional()
      .describe('URL patterns to block.'),
    NETCOND_EXTRA_HEADERS: z
      .record(z.string().min(1), z.string())
      .optional()
      .describe('Headers added to every request; values are never printed.'),
    NETCOND_MOCKS: z
      .array(
        z.strictObject({
          match: z.string().min(1).describe('URL pattern.'),
          status: z.number().int().min(100).max(599),
          headers: z.record(z.string().min(1), z.string()).optional(),
          body: z.string().optional(),
        })
      )
      .min(1)
      .optional()
      .describe('Responses served instead of the network.'),
  },
  coverage: {
    COVERAGE_URL: pageUrl.optional(),
    COVERAGE_MS: count.optional().describe('Interaction window in ms.'),
    COVERAGE_CSS: flag.optional().describe('CSS rule usage; default both.'),
    COVERAGE_JS: flag.optional().describe('JS precise coverage; default both.'),
  },
  'trace-capture': {
    TRACE_URL: pageUrl.optional(),
    TRACE_MS: count.optional().describe('Required: trace window in ms.'),
    TRACE_CATEGORIES: z
      .array(listEntry)
      .min(1)
      .optional()
      .describe('Trace categories; default the DevTools set.'),
  },
  'heap-snapshot': {
    HEAP_COLLECT_GARBAGE: flag.optional().describe('Collect garbage first.'),
  },
  'page-pdf': {
    PDF_LANDSCAPE: flag.optional(),
    PDF_PRINT_BACKGROUND: flag.optional(),
    PDF_SCALE: z
      .union([
        z.number().min(0.1).max(2),
        z.string().regex(/^(0?\.[1-9]\d*|[01](\.\d+)?|2(\.0+)?)$/),
      ])
      .optional()
      .describe('0.1-2; default 1.'),
  },
  'dev-check': {
    DEV_URL: pageUrl.optional().describe('Required: http(s) page to load.'),
    DEV_WAIT_UNTIL: z
      .enum(['load', 'networkIdle'])
      .optional()
      .describe('load (default) or networkIdle.'),
    DEV_IDLE_MS: countOrZero
      .optional()
      .describe('Quiet window in ms for networkIdle; default 500.'),
    DEV_TIMEOUT_MS: count
      .optional()
      .describe('Wait ceiling in ms; default 30000.'),
    SHOT_FULL: flag.optional().describe('Capture full-page screenshot tiles.'),
  },
  'actionability-diagnostics': {},
  'graph-actionability-check': {},
  'stealth-check': { STEALTH_CHECK_URL: z.string().optional() },
  'affiliates-stealth-check': { AFFILIATES_CHECK_URL: z.string().optional() },
} satisfies Record<string, z.ZodRawShape>;

/** Options a recipe cannot run without. */
export const requiredRecipeOptions: Record<string, string[]> = {
  'dev-check': ['DEV_URL'],
  'source-map': ['SOURCEMAP_SCRIPT'],
  'network-events': ['NETEVENTS_MS'],
  'cdp-domain': ['CDPDOM_DOMAIN'],
  'console-log': ['CONSOLE_MS'],
  downloads: ['DL_URL', 'DL_MS', 'DL_ACKNOWLEDGE'],
  'network-conditions': ['NETCOND_URL'],
  'trace-capture': ['TRACE_MS'],
};

/** Option names per recipe, as plain data for the engine. */
export const chromeRecipeOptionNames: Record<string, string[]> =
  Object.fromEntries(
    Object.entries(chromeRecipeOptions).map(([recipe, shape]) => [
      recipe,
      Object.keys(shape),
    ])
  );
/** Every recipe option, typed; `check` limits the keys to its recipe's own. */
export const chromeCheckOptions = z
  .strictObject(
    Object.fromEntries(
      Object.values(chromeRecipeOptions).flatMap(shape => Object.entries(shape))
    )
  )
  .describe(
    'Options of the selected recipe; schema command: check lists them.'
  );
/** Keys of `options` that the recipe does not read. */
export const foreignRecipeOptions = (
  recipe: string,
  options: Record<string, unknown>
) =>
  Object.keys(options).filter(
    key => !(chromeRecipeOptionNames[recipe] ?? []).includes(key)
  );

/**
 * Browser flags a typed `open.chromeFlags` entry must never carry: each one
 * weakens isolation, or a typed field or the engine already owns it. `prefix`
 * entries refuse every flag that starts with `flag`.
 */
export const chromeFlagDenylist: readonly {
  flag: string;
  prefix?: true;
  reason: string;
}[] = [
  {
    flag: '--disable-web-security',
    reason: 'turns off the same-origin policy',
  },
  {
    flag: '--disable-site-isolation-trials',
    reason: 'turns off site isolation',
  },
  {
    flag: '--no-sandbox',
    reason: 'the noSandbox field owns the sandbox opt-out',
  },
  {
    flag: '--disable-setuid-sandbox',
    reason: 'the noSandbox field owns the sandbox opt-out',
  },
  {
    flag: '--remote-debugging-',
    prefix: true,
    reason: 'the engine owns the debugging address, port and pipe',
  },
  {
    flag: '--remote-allow-origins',
    reason: 'allowOrigins owns which origins may drive the browser',
  },
  { flag: '--user-data-dir', reason: 'the engine owns the isolated profile' },
  { flag: '--load-extension', reason: 'extensions run with page access' },
  {
    flag: '--disable-extensions-except',
    reason: 'extensions run with page access',
  },
  {
    flag: '--ignore-certificate-errors',
    prefix: true,
    reason: 'accepts untrusted certificates',
  },
  {
    flag: '--allow-running-insecure-content',
    reason: 'allows mixed content on secure pages',
  },
  {
    flag: '--enable-features',
    reason: 'the enableFeatures field owns feature switches',
  },
  {
    flag: '--disable-features',
    reason:
      'the disableFeatures field owns feature switches, and it can switch off safety features such as SafeBrowsing',
  },
  {
    flag: '--enable-blink-features',
    reason: 'the blinkFeatures field owns Blink feature switches',
  },
  { flag: '--headless', prefix: true, reason: 'the headless field owns it' },
  {
    flag: '--proxy-',
    prefix: true,
    reason: 'the proxy field owns proxy flags',
  },
  { flag: '--user-agent', reason: 'the userAgent field owns it' },
  { flag: '--window-size', reason: 'the windowSize field owns it' },
];
/** The denylist entry that refuses `entry`, if any. */
export const deniedChromeFlag = (entry: string) => {
  const name = entry.split('=')[0] ?? entry;
  return chromeFlagDenylist.find(denied =>
    denied.prefix ? name.startsWith(denied.flag) : name === denied.flag
  );
};
