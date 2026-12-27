import { expect, it } from 'vitest';
import { exportSchema } from './support.ts';
import { GRAPH_TOOL_DATA_SCHEMAS } from '../rows/index.ts';
import {
  GraphBaselineSchema,
  GraphResultRowSchema,
  GraphSummarySchema,
} from '../rows/collections.ts';

// Retained real CLI data: a changed graph and the same graph.
const retained = [
  {
    graph: {
      id: '20261106T152229Z-build-cli-286965-2',
      root: '/private/tmp/octocode-tool-health-CgXNTJ/workspace-graphBuild/build-cli',
      createdAt: '2026-11-06T15:22:29Z',
    },
    baseline: {
      id: '20261106T152228Z-build-cli-286965',
      root: '/private/tmp/octocode-tool-health-CgXNTJ/workspace-graphBuild/build-cli',
      createdAt: '2026-11-06T15:22:28Z',
    },
    summary: {
      filesAdded: 1,
      filesRemoved: 0,
      filesChanged: 0,
      cyclesAdded: 0,
      cyclesResolved: 0,
      staticToDynamic: 0,
      dynamicToStatic: 0,
      relationsAdded: 1,
      relationsRemoved: 0,
      nodes: 2,
      edges: 1,
    },
    rows: [
      {
        category: 'file',
        change: 'added',
        path: 'graph-health.ts',
      },
      {
        category: 'relation',
        change: 'added',
        from: 'graph-health.ts',
        to: 'graph-health.ts#graphHealthAdded',
        edge: 'contains',
      },
    ],
    freshness: {
      fresh: true,
      analysisCurrent: true,
    },
  },
  {
    graph: {
      id: '20261106T152229Z-octocode-tool-health-CgXNTJ-workspace-graphQuery-52d550',
      root: '/private/tmp/octocode-tool-health-CgXNTJ/workspace-graphQuery',
      createdAt: '2026-11-06T15:22:29Z',
    },
    baseline: {
      id: '20261106T152229Z-octocode-tool-health-CgXNTJ-workspace-graphQuery-52d550',
      root: '/private/tmp/octocode-tool-health-CgXNTJ/workspace-graphQuery',
      createdAt: '2026-11-06T15:22:29Z',
    },
    summary: {
      filesAdded: 0,
      filesRemoved: 0,
      filesChanged: 0,
      cyclesAdded: 0,
      cyclesResolved: 0,
      staticToDynamic: 0,
      dynamicToStatic: 0,
      relationsAdded: 0,
      relationsRemoved: 0,
      nodes: 0,
      edges: 0,
    },
    rows: [],
    freshness: {
      fresh: true,
      analysisCurrent: true,
    },
  },
] as const;
const counts = [
  'filesAdded',
  'filesRemoved',
  'filesChanged',
  'cyclesAdded',
  'cyclesResolved',
  'staticToDynamic',
  'dynamicToStatic',
  'relationsAdded',
  'relationsRemoved',
];

function declared(schema: unknown, root = schema): string[] {
  if (!schema || typeof schema !== 'object' || Array.isArray(schema)) return [];
  const node = schema as Record<string, unknown>;
  if (typeof node.$ref === 'string' && node.$ref.startsWith('#/')) {
    const target = node.$ref
      .slice(2)
      .split('/')
      .reduce<unknown>(
        (value, key) =>
          value && typeof value === 'object'
            ? (value as Record<string, unknown>)[key]
            : undefined,
        root
      );
    return declared(target, root);
  }
  const properties = node.properties;
  const own =
    properties && typeof properties === 'object' ? Object.keys(properties) : [];
  return [
    ...own,
    ...['anyOf', 'oneOf', 'allOf'].flatMap(key =>
      Array.isArray(node[key])
        ? node[key].flatMap(child => declared(child, root))
        : []
    ),
  ];
}

it('declares drift baseline identity and retains empty and nonempty responses', () => {
  expect(declared(exportSchema(GraphBaselineSchema, { io: 'output' }))).toEqual(
    expect.arrayContaining(['id', 'root', 'createdAt'])
  );
  for (const data of retained)
    expect(GRAPH_TOOL_DATA_SCHEMAS.graphQuery.parse(data)).toEqual(data);
});

it('declares nonnegative change counts and signed node and edge deltas', () => {
  expect(declared(exportSchema(GraphSummarySchema, { io: 'output' }))).toEqual(
    expect.arrayContaining([...counts, 'nodes', 'edges'])
  );
  const summary = { ...retained[0].summary, nodes: -5, edges: -9 };
  expect(GraphSummarySchema.parse(summary)).toEqual(summary);
  for (const field of counts)
    expect(
      GraphSummarySchema.safeParse({ ...summary, [field]: -1 }).success,
      field
    ).toBe(false);
  expect(GraphSummarySchema.safeParse({ ...summary, nodes: 0.5 }).success).toBe(
    false
  );
});

it('declares every nonempty drift row shape and preserves its evidence', () => {
  expect(
    declared(exportSchema(GraphResultRowSchema, { io: 'output' }))
  ).toEqual(
    expect.arrayContaining([
      'category',
      'change',
      'path',
      'files',
      'from',
      'to',
      'edge',
    ])
  );
  const rows = [
    ...retained[0].rows,
    { category: 'cycle', change: 'resolved', files: ['src/a.ts', 'src/b.ts'] },
    {
      category: 'transition',
      change: 'staticToDynamic',
      from: 'src/a.ts',
      to: 'src/b.ts',
    },
    {
      category: 'transition',
      change: 'dynamicToStatic',
      from: 'src/b.ts',
      to: 'src/a.ts',
    },
  ];
  for (const row of rows) expect(GraphResultRowSchema.parse(row)).toEqual(row);
  expect(
    GraphResultRowSchema.safeParse({
      category: 'relation',
      change: 'added',
      from: 1,
      to: 'b',
      edge: 'imports',
    }).success
  ).toBe(false);
});

it('keeps partial snapshot disclosure and rejects undeclared baseline fields', () => {
  const baseline = {
    ...retained[0].baseline,
    partialReasons: ['filesSkipped'],
  };
  // The reason states the cut: no boolean repeats it.
  const fields = declared(exportSchema(GraphBaselineSchema, { io: 'output' }));
  expect(fields).toEqual(expect.arrayContaining(['partialReasons']));
  expect(fields).not.toContain('isPartial');
  expect(GraphBaselineSchema.parse(baseline)).toEqual(baseline);
  expect(
    GraphBaselineSchema.safeParse({ ...baseline, isPartial: true }).success
  ).toBe(false);
  expect(
    GraphBaselineSchema.safeParse({ ...baseline, inventedEvidence: true })
      .success
  ).toBe(false);
});

it('accepts the lean baseline a workspace drift states', () => {
  // Inside the workspace a snapshot is named by its id alone, as graph is.
  const data = {
    ...retained[0],
    graph: { id: retained[0].graph.id },
    baseline: { id: retained[0].baseline.id },
  };
  expect(GRAPH_TOOL_DATA_SCHEMAS.graphQuery.parse(data)).toEqual(data);
  const partial = {
    id: retained[0].baseline.id,
    partialReasons: ['filesSkipped'],
  };
  expect(GraphBaselineSchema.parse(partial)).toEqual(partial);
});
