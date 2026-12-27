import { z } from 'zod';
import {
  assignFieldIds,
  atLeast,
  fromNext,
  type ToolDefinition,
  workedExample,
  discoveryNotes,
} from '@octocodeai/octocode-core/authoring';
import {
  graphConfidence,
  graphDetector,
  graphEdge,
  graphUnresolvedReason,
  identity,
  kind,
  list,
  page,
  sources,
  snapshot,
  target,
} from './fields.ts';

/** Max hops for traversals and impact: one note, each form's default named. */
const HOPS = 'Max hops. Omit: 1; walk 2; impact 3.';

// The analysis forms of graphQuery: change impact, structural drift and ranked issues.
const impactFields = {
  operation: z.literal('impact'),
  ...identity,
  ...page,
  kind,
  list,
  target: target.optional(),
  changed: z
    .array(z.string().min(1))
    .min(1)
    .max(100)
    .optional()
    .describe('Nodes; added to target and since.'),
  since: z
    .string()
    .min(1)
    .optional()
    .describe('Git revision vs working tree, untracked too.'),
  depth: atLeast(1).default(3).describe(HOPS),
  confidence: graphConfidence
    .optional()
    .describe(
      'Omit: every binding carries the change; high: bound edges only.'
    ),
};
export const impact = z.union([
  z.strictObject({ ...impactFields, target }).meta({
    variantName: 'impact(target)',
    title: 'GraphQueryImpactTarget',
    examples: [{ operation: 'impact', target: 'src/a.ts' }],
  }),
  z
    .strictObject({
      ...impactFields,
      target: z.never().optional(),
      changed: impactFields.changed.unwrap(),
    })
    .meta({
      variantName: 'impact(changed)',
      title: 'GraphQueryImpactChanged',
      examples: [{ operation: 'impact', changed: ['src/a.ts'] }],
    }),
  z
    .strictObject({
      ...impactFields,
      target: z.never().optional(),
      changed: z.never().optional(),
      since: impactFields.since.unwrap(),
    })
    .meta({
      variantName: 'impact(since)',
      title: 'GraphQueryImpactSince',
      examples: [{ operation: 'impact', since: 'main' }],
    }),
]);
export const drift = z
  .strictObject({
    operation: z.literal('drift'),
    ...identity,
    ...page,
    list,
    baseline: snapshot,
  })
  .describe('Structural change since baseline.')
  .meta({ examples: [{ operation: 'drift', baseline: '20261025-baseline' }] });

export const issues = z
  .strictObject({
    operation: z.literal('issues'),
    ...identity,
    ...page,
    list,
    detectors: z
      .array(graphDetector)
      .min(1)
      .max(graphDetector.options.length)
      .optional()
      .describe('Omit: all but critical-file, single-point-of-failure.'),
    entries: z
      .array(z.string().min(1))
      .min(1)
      .max(100)
      .optional()
      .describe('Overrides inferred entrypoint files.'),
    baseline: snapshot
      .optional()
      .describe(
        'Snapshot ID of the same scope. issues: finding status new or existing; baseline.resolvedFindings lists fixed ones.'
      )
      .register(discoveryNotes, {
        description: 'Snapshot ID of the same scope.',
      }),
    minScore: z.number().min(0).max(1).optional(),
    minTier: z
      .union([z.literal(100), z.literal(90), z.literal(60)])
      .default(90)
      .describe(
        'Lowest dead-code evidence tier listed: 100 nothing references the subject (every text file was read); 90 no graph or code reference (prose mentions: evidence.textMentions); 60 mentioned in code (evidence.mentionedIn), no mention scan ran, or the snapshot lies below its package root (unless entries is set). An outside-root unresolved-import is tier 60. hiddenBelowTier counts findings below minTier; related is the same call with the lowest hidden tier. An unused-export group partly referenced in code splits by tier.'
      )
      .register(discoveryNotes, {
        description: 'Lowest dead-code evidence tier listed (100 strongest).',
      }),
  })
  // What issues returns and how far to trust it: the description, read with every view.
  .meta({ examples: [{ operation: 'issues' }] });

const reference = assignFieldIds({ target, kind }, 'GraphReference');
reference.kind.register(discoveryNotes, {
  description: 'Filter node matches and traversal/hub rows.',
});
const edgeFilter = assignFieldIds(
  {
    edges: z
      .array(graphEdge)
      .min(1)
      .max(graphEdge.options.length)
      .optional()
      .describe(
        'passes: a function given as an argument, not called; assignments and returns record none.'
      ),
    confidence: graphConfidence
      .default('high')
      .describe(
        "Weakest binding followed (calls, uses, inherits, passes); rows state theirs, via how. high: bound by an import, the file's scope, a known type or SCIP; medium adds ambiguous candidates and same-package/import-scope name picks; low adds a sole same-named declaration (unique-name). Unknown-receiver member calls stay unresolved."
      ),
  },
  'GraphEdge'
);
edgeFilter.edges.register(discoveryNotes, {
  description:
    'passes: function given as argument; assignments and returns record none.',
});
edgeFilter.confidence.register(discoveryNotes, {
  description:
    'Weakest binding followed. high: bound; medium: ambiguous; low: same name only.',
});
const DIRECTION = 'Omit: in for dependents/callers/hubs, else out.';
/** path's destination and witnesses' callee side: one note for both. */
const TO = 'Callee or destination; target is the caller or source.';
const direction = z.enum(['out', 'in', 'both']).optional().describe(DIRECTION);

/** How much of the snapshot's measurements a stats row carries. */
const statsView = z
  .enum(['summary', 'details'])
  .default('summary')
  .describe(
    'summary: counts, linkage, languages, diagnostics total. details: adds calls by resolution and unresolved reason, argumentCoverage, linkageByLanguage, extraction, octocodeVersion, diagnostics by code, callConfidence, testEdges.'
  )
  .meta({ id: 'GraphQueryStatsView' })
  .register(discoveryNotes, {
    description: 'summary: counts; details: breakdowns.',
  });
const stats = z
  .strictObject({
    operation: z.literal('stats'),
    ...identity,
    view: statsView,
  })
  .describe('calls.unresolved excludes passes.')
  .meta({ examples: [{ operation: 'stats', path: '.' }] });
const find = z
  .strictObject({
    operation: z.literal('find'),
    ...identity,
    ...page,
    kind,
    target: z
      .string()
      .min(1)
      .optional()
      .describe(
        'Case-insensitive name, path or words. Omit: all, most connected first.'
      ),
  })
  .describe('Nodes matching target.')
  .meta({ examples: [{ operation: 'find', target: 'server' }] });
const candidates = z
  .strictObject({
    operation: z.literal('candidates'),
    ...identity,
    ...reference,
    ...page,
  })
  .describe('Every node target may name.')
  .meta({ examples: [{ operation: 'candidates', target: 'server' }] });
const node = z
  .strictObject({ operation: z.literal('node'), ...identity, ...reference })
  .describe('One node, edge counts by kind.')
  .meta({ examples: [{ operation: 'node', target: 'src/server.ts' }] });
const symbols = z
  .strictObject({
    operation: z.literal('symbols'),
    ...identity,
    target: sources,
    kind,
    ...page,
  })
  .describe('Declarations in target.')
  .meta({ examples: [{ operation: 'symbols', target: 'src/server.ts' }] });
const traversal = z
  .strictObject({
    operation: z.enum(['deps', 'dependents', 'callers', 'callees', 'walk']),
    ...identity,
    ...reference,
    ...edgeFilter,
    ...page,
    direction,
    depth: atLeast(1).optional().describe(HOPS),
    list,
  })
  .describe(
    'Default edges: deps/dependents imports (symbol: calls; directory: its files, no inner edges; file dependents add re-export users unless edges is set); callers/callees calls (file: its symbols, inner calls too); walk all kinds.'
  )
  .meta({
    examples: ['deps', 'dependents', 'callers', 'callees', 'walk'].map(
      operation => ({ operation, target: 'src/server.ts' })
    ),
  });
/** deps/dependents/callers grouped per file or per pair of directories. */
const groupedTraversal = traversal
  .extend({
    operation: z.enum(['deps', 'dependents', 'callers']),
    view: z
      .enum(['files', 'modules'])
      .describe('files: per file; modules: per directory pair.'),
  })
  .meta({
    examples: [
      { operation: 'callers', target: 'src/server.ts', view: 'files' },
      { operation: 'deps', target: 'src/config', view: 'modules' },
    ],
  });
/** Keeps rows whose target name equals it, before paging. */
const symbolNameFilter = z
  .string()
  .min(1)
  .optional()
  .describe('Exact target name.');
const route = z
  .strictObject({
    operation: z.literal('path'),
    ...identity,
    ...reference,
    ...edgeFilter,
    to: target.describe(TO),
    direction,
  })
  .describe(
    'Shortest path: calls between symbols, else imports; hops lists it.'
  )
  .meta({
    examples: [{ operation: 'path', target: 'src/a.ts', to: 'src/b.ts' }],
  });
const cycles = z
  .strictObject({
    operation: z.literal('cycles'),
    ...identity,
    ...edgeFilter,
    ...page,
    cycle: fromNext(target.optional()),
    list,
  })
  .describe(
    'Production-edge cycles; omit edges: imports, type imports too. runtime true: eager imports alone close it; false: no loop at load; "unknown": only unknown-load edges do. witness: one ring, each import with its line.'
  )
  .meta({ examples: [{ operation: 'cycles' }] });
const hubs = z
  .strictObject({
    operation: z.literal('hubs'),
    ...identity,
    ...edgeFilter,
    ...page,
    kind,
    direction: z.enum(['in', 'out']).default('in').describe(DIRECTION),
    rankBy: z
      .enum(['degree', 'pageRank'])
      .default('degree')
      .describe('degree: distinct neighbors; pageRank: importance.'),
  })
  .describe(
    'Production edges; omit edges: imports (kind symbol: calls). No kind: packages too; ids: pkg: package, # symbol, else file.'
  )
  .meta({
    examples: [
      { operation: 'hubs', kind: 'file' },
      { operation: 'hubs', kind: 'file', rankBy: 'pageRank' },
    ],
  });
/** The repository map: files by centrality, each with its declarations. */
const map = z
  .strictObject({
    operation: z.literal('map'),
    ...identity,
    ...page,
    target: z
      .union([z.string().min(1), z.array(z.string().min(1)).min(1).max(100)])
      .optional()
      .describe(
        'Files, symbols or directories to rank around: they and what they use rank first. Omit: the whole scope.'
      ),
  })
  .describe(
    'Every file, most central first: PageRank of production imports, calls, uses and inherits between files, weighted by sites; an import cycle ranks as one node, split among its files. Each row: rank, fanIn, fanOut, and the declarations other files reference or it exports (signatures, refs: referencing files). responseChars sizes a page; next continues.'
  )
  .meta({
    examples: [
      { operation: 'map' },
      { operation: 'map', target: 'src/server.ts' },
    ],
  });
const cochange = z
  .strictObject({
    operation: z.literal('cochange'),
    ...identity,
    ...page,
    target,
  })
  .describe(
    "Files under path sharing commits with target (file, or symbol's file), most first; renames not followed."
  )
  .meta({ examples: [{ operation: 'cochange', target: 'src/a.ts' }] });
const diagnostics = z
  .strictObject({
    operation: z.literal('diagnostics'),
    ...identity,
    ...page,
    target: z
      .string()
      .min(1)
      .optional()
      .describe(
        'Exact diagnostic code or file prefix. outside-root: an import above the snapshot root, a scope gap (widen the scan), not a broken import (unresolved-internal).'
      )
      .register(discoveryNotes, {
        description: 'Exact diagnostic code or file prefix.',
      }),
  })
  .describe('Extraction and resolution diagnostics.')
  .meta({ examples: [{ operation: 'diagnostics', target: 'src/' }] });
const stale = z
  .strictObject({ operation: z.literal('stale'), ...identity, ...page })
  .describe('Files changed since the build.')
  .meta({ examples: [{ operation: 'stale' }] });
const witnesses = z
  .strictObject({
    operation: z.literal('witnesses'),
    ...identity,
    ...page,
    ...edgeFilter,
    target: sources,
    to: target.optional().describe(TO),
    symbolName: symbolNameFilter,
  })
  .describe('Every source site of matching syntax edges; omit edges: all.')
  .meta({ examples: [{ operation: 'witnesses', target: 'src/server.ts' }] });
const unresolved = z
  .strictObject({
    operation: z.literal('unresolved'),
    ...identity,
    ...page,
    target: sources,
    edges: edgeFilter.edges,
    symbolName: symbolNameFilter,
    reasons: z
      .array(graphUnresolvedReason)
      .min(1)
      .max(graphUnresolvedReason.options.length)
      .optional(),
  })
  .describe('Unlinked syntax sites; omit edges: calls and passes.')
  .meta({ examples: [{ operation: 'unresolved', target: 'src/server.ts' }] });
const DISCOVERY_FORM_NOTES: Partial<Record<string, string>> = {
  Stats: '',
  Find: '',
  Candidates: '',
  Node: '',
  Symbols: '',
  Traversal:
    'Default edges: deps/dependents: imports (symbol: calls); callers/callees: calls; walk: all.',
  GroupedTraversal:
    'Default edges: deps/dependents: imports (symbol: calls); callers/callees: calls; walk: all.',
  Path: 'Shortest path (calls between symbols, else imports).',
  Cycles: 'Production-edge cycles (imports and type imports by default).',
  Hubs: 'Most connected nodes (imports, or calls for symbol), production edges only; kind:"package": packages used.',
  Map: 'Most central files and the declarations others use, by PageRank.',
  Cochange: '',
  Diagnostics: '',
  Witnesses: 'Source sites of matching syntax edges.',
  Unresolved: 'Unlinked call/pass syntax sites.',
  Stale: '',
  Drift: '',
};

const QuerySchema = z.union(
  Object.entries({
    Stats: stats,
    Find: find,
    Candidates: candidates,
    Node: node,
    Symbols: symbols,
    Traversal: traversal,
    GroupedTraversal: groupedTraversal,
    Path: route,
    Cycles: cycles,
    Hubs: hubs,
    Map: map,
    Cochange: cochange,
    Diagnostics: diagnostics,
    Witnesses: witnesses,
    Unresolved: unresolved,
    Stale: stale,
    Issues: issues,
    Impact: impact,
    Drift: drift,
  }).map(([name, form]) => {
    const titled = form.meta({ title: `GraphQuery${name}` });
    const brief = DISCOVERY_FORM_NOTES[name];
    if (brief !== undefined) {
      discoveryNotes.add(titled, { description: brief });
    }
    return titled;
  })
);

export const graphQuery: ToolDefinition = {
  name: 'graphQuery',
  title: 'Query Code Graph',
  description: `<when>Query a graphBuild snapshot: map → pick file → deps (imports) or dependents (importers). Trace callers, callees, impact.</when>${workedExample({ operation: 'deps', target: 'src/a.ts' })}
path needs target + to; drift needs baseline. Stale or narrow snapshot: rerun related graphBuild before excluding edges.
Edges are syntax evidence: confirm with lspSearch references. impact misses dynamic dispatch and string loads. issues: ranked hypotheses.`,
  schema: QuerySchema,
};
