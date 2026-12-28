import { z } from 'zod';
import {
  chromeDomActions,
  chromeExtractionFields,
  chromeHistoryDirections,
} from './chromeCommands.ts';
import { chromeRecipeOptions } from './chromeOptions.ts';

/** Typed browser plans for `run`; the engine re-validates order, references and targets. */
const text = z.string().min(1);
const positive = z.number().int().positive();
const whole = z.number().int().nonnegative();
const member = z
  .string()
  .regex(/^[A-Za-z_][A-Za-z0-9_]*\.[A-Za-z_][A-Za-z0-9_]*$/);
const scalar = z.union([z.string(), z.number(), z.boolean()]);
const reference = z
  .strictObject({
    $step: positive
      .optional()
      .describe('1-based number of an earlier cdp step.'),
    $event: z.string().optional().describe('id of an earlier listen step.'),
    pointer: z.string().optional().describe('JSON pointer into that result.'),
  })
  .describe('Earlier result; use $step or $event.')
  .meta({ id: 'planRef' });
const timeoutMs = positive.optional().meta({ id: 'stepTimeoutMs' });
const optional = z
  .union([z.boolean(), z.literal('break')])
  .describe(
    "true: failure is skipped and plan continues; 'break': failure ends the plan cleanly (e.g. last pagination page)."
  )
  .optional()
  .meta({ id: 'stepOptional' });
const save = z
  .string()
  .regex(/^[A-Za-z0-9][A-Za-z0-9._-]{0,80}$/, 'File name only; unique per plan')
  .describe('Write this step result to a searchable file.')
  .optional()
  .meta({ id: 'stepSave' });
const after = z
  .strictObject({
    text: text.optional(),
    selector: text.optional(),
    url: text.optional(),
  })
  .describe('Await text, selector or url after the step.')
  .optional()
  .meta({ id: 'stepAfter' });
const frame = z
  .strictObject({
    id: text.optional(),
    url: text.optional(),
    selector: text.optional().describe('Alone.'),
  })
  .describe(
    "An object, never a bare string: {url:'substr'}, {id}, or {selector:'css'}."
  )
  .optional()
  .meta({ id: 'stepFrame' });
const session = z
  .union([text, reference])
  .optional()
  .meta({ id: 'stepSession' });
/** CDP domain names to enable first; the engine checks them against the installed Chrome. */
export const cdpEnable = z
  .array(
    z.string().regex(/^[A-Z][A-Za-z0-9]*$/, 'CDP domain name, such as Network')
  )
  .min(1)
  .refine(list => new Set(list).size === list.length, 'Domains must be unique')
  .optional()
  .describe('CDP domains to enable first, in dependency order.');
/** Where a raw method runs; auto retries browser-level methods on the browser target. */
export const cdpScope = z
  .enum(['auto', 'page', 'browser'])
  .optional()
  .describe(
    'auto retries browser-level methods on the browser target; page or browser forces one.'
  );
const target = {
  ref: text.optional().describe('eN ref from the latest snapshot.'),
  selector: text.optional().describe('CSS selector.'),
  role: text.optional().describe('Accessible role; pair with name.'),
  name: text
    .optional()
    .describe(
      'Accessible name; exact by default, with unique case-insensitive substring fallback unless exact is set.'
    ),
  nth: whole
    .optional()
    .describe(
      '0-based index when multiple elements match selector or role+name.'
    ),
  exact: z
    .boolean()
    .optional()
    .describe(
      'Require exact accessible name match (false matches case-insensitive substring).'
    ),
};

const goto = z.strictObject({
  op: z.literal('goto'),
  url: text.describe('URL to navigate to.'),
  after,
  session,
  timeoutMs,
  optional,
});
const history = z.strictObject({
  op: z.literal('history'),
  direction: z.enum(chromeHistoryDirections),
  after,
  session,
  timeoutMs,
  optional,
});
const reload = z.strictObject({
  op: z.literal('reload'),
  ignoreCache: z.boolean().optional().describe('Bypass the HTTP cache.'),
  after,
  session,
  timeoutMs,
  optional,
});
const extractFieldName = z
  .string()
  .regex(
    /^[A-Za-z_:][A-Za-z0-9_.:-]{0,63}$/,
    `Use ${chromeExtractionFields.join(', ')} or a valid HTML attribute name`
  );
export const dialogPolicy = z.union([
  z.enum(['accept', 'dismiss']),
  z.strictObject({
    accept: z.boolean().describe('Accept (true) or dismiss (false) dialog.'),
    promptText: z
      .string()
      .optional()
      .describe('Text entered into a window.prompt() dialog.'),
  }),
]);
const act = z
  .strictObject({
    op: z.literal('act'),
    action: z.enum(chromeDomActions).describe('DOM action to perform.'),
    ...target,
    value: scalar
      .optional()
      .describe('Text, option, scroll px or file path the action uses.'),
    key: text
      .optional()
      .describe(
        'Key or combo for press (e.g. Escape, Shift+F10, ContextMenu).'
      ),
    holdMs: positive
      .optional()
      .describe('Hold duration in ms for click, rightclick or hover.'),
    toRef: text.optional().describe('Drag destination ref.'),
    toSelector: text.optional().describe('Drag destination selector.'),
    cache: text.optional().describe('Label to remember the element.'),
    dialog: dialogPolicy
      .optional()
      .describe(
        'Per-step JS dialog policy ("accept", "dismiss" or {accept, promptText?}).'
      ),
    preview: z
      .boolean()
      .optional()
      .describe(
        'Locate target and return target + masked form preview without dispatching.'
      ),
    after,
    frame,
    session,
    timeoutMs,
    optional,
  })
  .describe('Needs ref, selector, role or name (optional for press with key).');
const wait = z
  .strictObject({
    op: z.literal('wait'),
    ms: positive.optional().describe('Timer pause in milliseconds.'),
    ...target,
    value: scalar.optional().describe('Visible text inside target or page.'),
    text: text.optional().describe('Visible text anywhere on the page.'),
    url: text.optional().describe('Exact URL, path or pathname substring.'),
    expression: text
      .optional()
      .describe('JS predicate evaluated (awaiting Promises) until truthy.'),
    loadState: z
      .enum(['load', 'networkIdle'])
      .optional()
      .describe('Wait for document load or networkIdle.'),
    idleMs: whole
      .optional()
      .describe('Quiet network window in ms for networkIdle (default 500).'),
    after,
    frame,
    session,
    timeoutMs,
    optional,
  })
  .describe(
    'Wait for a timer (ms), target (selector, role+name, ref), or page condition (text, url, expression, loadState, after, value).'
  );
const extract = z.strictObject({
  op: z.literal('extract'),
  selector: text.describe('CSS selector of elements to read.'),
  fields: z
    .array(extractFieldName)
    .min(1)
    .optional()
    .describe(
      'Fields or HTML attributes per element, e.g. ["text","href","title","data-sku"] (default ["text","href"]).'
    ),
  allowEmpty: z.boolean().optional().describe('Match nothing without failing.'),
  save,
  after,
  frame,
  session,
  timeoutMs,
  optional,
});
const evaluate = z
  .strictObject({
    op: z.literal('evaluate'),
    expression: text.describe('JavaScript expression.'),
    awaitPromise: z
      .boolean()
      .optional()
      .describe(
        'Await a returned promise (default true; pass false to return immediately).'
      ),
    save,
    after,
    frame,
    session,
    timeoutMs,
    optional,
  })
  .describe(
    'Run page JavaScript and return its value, to read state; ask the user before scripts that change the page.'
  );
const cdp = z.strictObject({
  op: z.literal('cdp'),
  method: member.describe('Installed Domain.method.'),
  params: z
    .record(z.string(), z.unknown())
    .optional()
    .describe(
      'Open CDP params. A value may be a reference {"$step":N,"pointer":"/root/nodeId"} to an earlier cdp result (not wrapped in /result), or {"$event":id,"pointer":...}.'
    ),
  acknowledge: z
    .boolean()
    .optional()
    .describe('true after the user approves a sensitive method.'),
  enable: cdpEnable,
  scope: cdpScope,
  save,
  after,
  frame,
  session,
  timeoutMs,
  optional,
});
const protocol = z.strictObject({
  op: z.literal('protocol'),
  domain: text.describe('CDP domain name.'),
  member: text.optional().describe('Method, event or type name.'),
  timeoutMs,
  optional,
});
const listen = z.strictObject({
  op: z.literal('listen'),
  id: z
    .string()
    .regex(/^[a-zA-Z][a-zA-Z0-9_-]*$/)
    .describe('Listener id for waitEvent.'),
  event: member.describe('Domain.event.'),
  where: z
    .record(
      z.string(),
      z.union([z.string(), z.number(), z.boolean(), z.null()])
    )
    .optional()
    .describe('JSON pointer to exact value filters.'),
  frame,
  session,
  timeoutMs,
  optional,
});
const waitEvent = z.strictObject({
  op: z.literal('waitEvent'),
  listener: z.string().describe('id of an earlier listen step.'),
  count: positive.optional().describe('Events to wait for.'),
  timeoutMs,
  optional,
});
const readStream = z.strictObject({
  op: z.literal('readStream'),
  handle: z.union([z.string(), reference]),
  size: positive.max(1048576).optional().describe('Bytes per read.'),
  close: z.boolean().optional(),
  session,
  timeoutMs,
  optional,
});

/**
 * Options of a recipe-backed step: the recipe's own declarations (types, enums,
 * ranges), so the plan step and the standalone recipe validate alike. Unknown
 * names are refused with the engine's wording.
 */
const recipeStepOptions = (
  recipe: 'page-snapshot' | 'page-screenshot' | 'page-pdf'
) => {
  const shape = chromeRecipeOptions[recipe];
  const names = Object.keys(shape);
  return z
    .looseObject(shape)
    .superRefine((value, ctx) => {
      for (const key of Object.keys(value))
        if (!names.includes(key))
          ctx.addIssue({
            code: 'custom',
            path: [key],
            message: `Unsupported ${recipe} option ${key}; allowed: ${names.join(', ')}`,
          });
    })
    .optional()
    .describe(
      'Recipe options by env-style name; schema with operation lists them.'
    );
};
const snapshot = z
  .strictObject({
    op: z.literal('snapshot'),
    options: recipeStepOptions('page-snapshot'),
    session,
    timeoutMs,
    optional,
  })
  .describe('Page snapshot artifact with eN refs.');
const screenshot = z
  .strictObject({
    op: z.literal('screenshot'),
    options: recipeStepOptions('page-screenshot'),
    session,
    timeoutMs,
    optional,
  })
  .describe('Viewport screenshot artifact.');
const pdf = z
  .strictObject({
    op: z.literal('pdf'),
    options: recipeStepOptions('page-pdf'),
    session,
    timeoutMs,
    optional,
  })
  .describe('Page PDF artifact (page.pdf).');
const webmcp = z
  .strictObject({
    op: z.literal('webmcp'),
    name: text
      .optional()
      .describe('WebMCP tool name to invoke; omit to list registered tools.'),
    input: z
      .record(z.string(), z.unknown())
      .optional()
      .describe(
        'Tool input object matching inputSchema (supports $step/$event refs).'
      ),
    frameId: text
      .optional()
      .describe('Frame id when multiple frames register the same tool name.'),
    waitMs: whole
      .optional()
      .describe('Milliseconds after load to wait for async tool registration.'),
    acknowledge: z
      .boolean()
      .optional()
      .describe(
        'true after user consent for mutating, consequential or manual-submit tools; readOnly tools need none.'
      ),
    save,
    after,
    session,
    timeoutMs,
    optional,
  })
  .describe(
    'List or invoke page-declared WebMCP tools (CDP WebMCP, document.modelContext, or declarative form[toolname]).'
  );

export const chromePlanStep = z.discriminatedUnion('op', [
  goto,
  history,
  reload,
  act,
  wait,
  extract,
  evaluate,
  cdp,
  protocol,
  listen,
  waitEvent,
  readStream,
  snapshot,
  screenshot,
  pdf,
  webmcp,
]);

export const chromePlan = z.strictObject({
  steps: z
    .array(chromePlanStep)
    .min(1)
    .describe(
      'Run in order; stop at the first failing step that is not optional.'
    ),
  waitMs: positive.optional().describe('Default step deadline in ms; 8000.'),
  commandMs: positive
    .optional()
    .describe('Request deadline in ms; default waitMs.'),
  settleMs: whole
    .optional()
    .describe('Delay after each step; prefer after conditions.'),
  traceEvents: z.boolean().optional().describe('Record input event trust.'),
  enable: cdpEnable,
  dialog: dialogPolicy
    .optional()
    .describe('Act-step dialogs; default dismiss.'),
  observe: z
    .strictObject({
      network: z.boolean().optional().describe('Subscribe before steps.'),
      downloads: z
        .boolean()
        .optional()
        .describe('Stage and capture files downloaded during steps.'),
      afterMs: whole.optional().describe('Observe after the last step.'),
    })
    .optional(),
  routeFromHar: z
    .strictObject({
      file: text.describe(
        'HAR 1.2 file inside the workspace or .octocode output directory.'
      ),
      urlPattern: text
        .optional()
        .describe('CDP Fetch URL pattern to intercept; default *.'),
      notFound: z
        .enum(['abort', 'continue'])
        .optional()
        .describe(
          'How to handle requests missing from the HAR: abort (default) or continue.'
        ),
      acknowledge: z
        .literal(true)
        .describe('Must be true: confirms fulfilling requests from HAR.'),
    })
    .optional()
    .describe(
      'Replay recorded HAR responses during steps (offline or hybrid).'
    ),
});
