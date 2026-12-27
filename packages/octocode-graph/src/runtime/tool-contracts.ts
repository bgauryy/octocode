// The stable fields of each saved answer. Operations can attach more evidence.
// A failure before an answer exists has a separate, machine-readable shape.
const str = { type: 'string' };
const num = { type: 'number' };
const count = { type: 'integer', minimum: 0 };
const bool = { type: 'boolean' };
const obj = { type: 'object' };
const strings = { type: 'array', items: str };
const records = { type: 'array', items: obj };
const call = {
  ...obj,
  properties: { tool: str, arguments: obj },
  required: ['tool', 'arguments'],
};
const paged = { pagination: obj, next: call };
const saved = { result: str, ms: num, next: call };

function output(properties: Record<string, unknown>, ...variants: string[][]) {
  return {
    type: 'object',
    properties: { ok: bool, error: str, ...properties },
    anyOf: [
      ...variants.map(required => ({ required })),
      { required: ['ok', 'error'], properties: { ok: { const: false } } },
    ],
  };
}

export const buildOutput = output(
  {
    ...saved,
    out: str,
    files: count,
    imports: count,
    calls: count,
    scopes: strings,
    bindingScope: str,
    prod: bool,
    maxDepth: count,
    chunks: count,
    built: count,
    lsp: str,
    brief: str,
    crossChunkImports: count,
    crossChunkCalls: count,
    cache: obj,
    workspaceExternals: records,
  },
  ['result', 'out', 'ms', 'files', 'imports', 'calls', 'lsp', 'next']
);

export const refreshOutput = output(
  {
    ...saved,
    chunks: strings,
    changed: strings,
    added: strings,
    removed: strings,
    plan: bool,
    viewer: bool,
  },
  ['result', 'ms']
);

export const queryOutput = output(
  {
    op: str,
    text: str,
    summary: str,
    scope: {
      ...obj,
      properties: {
        root: { type: ['string', 'null'] },
        scopes: strings,
        maxDepth: count,
        prod: bool,
        bindingScope: str,
        isPartial: { type: ['boolean', 'null'] },
        partialReasons: strings,
      },
    },
    rows: records,
    edges: { type: 'array', items: strings },
    nodes: strings,
    failed: bool,
    stats: obj,
    candidates: records,
    pagination: obj,
    next: { ...obj, properties: { query: str } },
  },
  ['ok', 'op', 'scope', 'summary', 'rows', 'edges', 'nodes']
);

export const diffOutput = output(
  {
    ...paged,
    snapshots: obj,
    summary: obj,
    coverage: obj,
    review: records,
    files: obj,
    edges: obj,
    scope: obj,
    structure: obj,
    source: obj,
    details: call,
    profiles: str,
    workload: str,
    comparable: bool,
    paths: records,
  },
  ['summary', 'review'],
  ['snapshots', 'structure', 'source'],
  ['profiles', 'workload', 'comparable', 'paths']
);

export const checkOutput = output(
  {
    ...paged,
    failed: bool,
    graph: str,
    rules: str,
    counts: obj,
    violations: records,
    version: str,
    runs: records,
  },
  ['failed', 'violations', 'counts'],
  ['failed', 'version', 'runs']
);

export const linkOutput = output(
  {
    ...paged,
    links: records,
    id: str,
    removed: bool,
    relation: str,
    source: str,
    target: str,
    anchors: records,
  },
  ['links'],
  ['id']
);

// A result selects the latest refresh pair or substitutes for after.
export const diffInputs = {
  oneOf: [{ required: ['result'] }, { required: ['before', 'after'] }],
  dependentRequired: {
    after: ['before'],
    profiles: ['workload'],
    workload: ['profiles'],
  },
  not: {
    required: ['view'],
    properties: { view: { const: 'quick' } },
    anyOf: ['tokens', 'cursor', 'profiles'].map(key => ({ required: [key] })),
  },
};

// Advertise the same action-specific fields that stdio checks before writing a link.
export const linkActions: Record<string, string[]> = {
  add: ['link'],
  remove: ['id'],
  review: ['id', 'reviewer'],
  list: [],
};
const linkFields = [...new Set(Object.values(linkActions).flat())];
export const linkInputs = Object.entries(linkActions).map(
  ([action, required]) => ({
    properties: { action: { const: action } },
    required,
    not: {
      anyOf: [
        ...linkFields.filter(key => !required.includes(key)),
        ...(action === 'list' ? [] : ['tokens', 'cursor']),
      ].map(key => ({ required: [key] })),
    },
  })
);

export function checkLinkAction(
  args: Record<string, unknown>,
  problems: string[]
) {
  const action = String(args.action);
  const required = linkActions[action];
  for (const key of required)
    if (args[key] === undefined)
      problems.push(`${key} is required for ${action}`);
  for (const key of linkFields)
    if (args[key] !== undefined && !required.includes(key))
      problems.push(`${key} cannot be used with action ${action}`);
  if (
    action !== 'list' &&
    (args.tokens !== undefined || args.cursor !== undefined)
  )
    problems.push('tokens and cursor are available only for link list');
}
