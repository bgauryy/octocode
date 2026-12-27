import { sourceOrigin } from './source-evidence.ts';
import { Ajv2020 } from 'ajv/dist/2020.js';
import { describe, expect, it } from 'vitest';
import { z } from 'zod';
import { graphQuery } from '../graph-query.ts';
import { GraphUnresolvedSiteSchema } from '../rows/evidence.ts';
import { directToolOutputSchema } from '@octocodeai/octocode-core/schema';
import { envelope } from './support.ts';
import { published } from './support.ts';
import { buildEnforcementContractIr } from '@octocodeai/octocode-core/schema';

const graph = {
  id: '20261026-snapshot',
  root: '/workspace/src',
  createdAt: '2026-10-26T12:00:00Z',
};
const query = {
  operation: 'candidates',
  path: 'src',
  graph: graph.id,
  target: './server',
  kind: 'symbol',
  limit: 1,
};
const output = directToolOutputSchema('graphQuery');
const validateInput = new Ajv2020({ strict: false }).compile(
  published('graphQuery', 'exact')
);
const validateSite = new Ajv2020({ strict: false }).compile(
  z.toJSONSchema(GraphUnresolvedSiteSchema, { io: 'output' })
);
const site = {
  id: 'call-1',
  from: 'src/a.cs#run',
  path: 'src/a.cs',
  line: 4,
  sourceDigest: 'decoded-source-digest',
  sourceRange: { startByte: 30, endByte: 44 },
  sourceOrigin: sourceOrigin(30, 44),
  derivation: {
    rule: 'calls:unresolved:constructor-target-unavailable',
    version: 'graph-analysis:8/facts:5',
  },
  evidence: 'syntax',
  edge: 'calls',
  targetName: 'new',
};
const reasons = [
  'constructor-target-unavailable',
  'constructor-binding-not-assessed',
  'unsupported-constructor-form',
];

function acceptsSite(row: Record<string, unknown>) {
  const accepted = GraphUnresolvedSiteSchema.safeParse(row).success;
  expect(validateSite(row)).toBe(accepted);
  expect(
    output.safeParse(envelope({ graph, operation: 'unresolved', rows: [row] }))
      .success
  ).toBe(accepted);
  return accepted;
}

describe('exact graph candidate admission', () => {
  it('reuses graph scope, reference and page fields on both surfaces', () => {
    const minimal = { operation: 'candidates', target: 'server' };
    expect(graphQuery.schema.parse(minimal)).toEqual({
      ...minimal,
      path: '.',
      includeProvenance: false,
      limit: 50,
    });
    for (const row of [minimal, query, { ...query, limit: 1000 }]) {
      expect(graphQuery.schema.safeParse(row).success).toBe(true);
      expect(validateInput({ queries: [row] })).toBe(true);
    }
  });

  it('rejects fields from the failed operation instead of silently replaying them', () => {
    for (const extra of [
      { to: 'other' },
      { edges: ['calls'] },
      { confidence: 'high' },
      { depth: 1 },
      { direction: 'out' },
      { changed: ['src/a.ts'] },
      { since: 'main' },
      { baseline: graph.id },
      { list: 'candidates' },
      { cycle: 'server' },
    ]) {
      const row = { ...query, ...extra };
      expect(graphQuery.schema.safeParse(row).success).toBe(false);
      expect(validateInput({ queries: [row] })).toBe(false);
    }
  });

  it('keeps private progress behind issued cursor-only continuations', () => {
    expect(graphQuery.schema.safeParse({ ...query, offset: 20 }).success).toBe(
      true
    );
    for (const offset of [0, 20])
      expect(validateInput({ queries: [{ ...query, offset }] })).toBe(false);
    expect(validateInput({ cursor: 'issued-candidate-page' })).toBe(true);
    expect(
      validateInput({ cursor: 'issued-candidate-page', queries: [query] })
    ).toBe(false);
  });
});

it(
  'admits candidate pages and error previews with typed recovery',
  {
    // Builds the whole joined contract, which takes seconds.
    timeout: 60_000,
  },
  () => {
    const nodes = [
      { id: 'src/a.ts', kind: 'file', language: 'typescript' },
      {
        id: 'src/a.ts#server',
        kind: 'function',
        symbolName: 'server',
        path: 'src/a.ts',
        line: 1,
        occurrenceId: 'declaration-1',
        sourceDigest: site.sourceDigest,
        sourceRange: site.sourceRange,
        parseAssessment: { status: 'parsed', scope: 'declaration' },
      },
      { id: 'npm:server', kind: 'package', ecosystem: 'npm' },
    ];
    const next = {
      nextPage: {
        kind: 'continue',
        tool: 'graphQuery',
        input: { cursor: 'issued-candidate-page' },
      },
    };
    for (const data of [
      { graph, operation: 'candidates', rows: [] },
      { graph, operation: 'candidates', rows: nodes },
      {
        graph,
        operation: 'candidates',
        pagination: {
          unit: 'items',
          offset: 20,
          length: 3,
          total: 23,
        },
        rows: nodes,
      },
      {
        graph,
        error: '23 nodes match server; choose a candidate ID',
        errorCode: 'invalidInput',
        pagination: {
          unit: 'items',
          offset: 0,
          length: 20,
          total: 23,
        },
        candidates: nodes,
        next,
      },
      {
        graph,
        related: [
          { kind: 'related', tool: 'graphQuery', input: { queries: [query] } },
        ],
      },
    ])
      expect(output.parse(envelope(data))).toEqual(envelope(data));
    expect(
      output.safeParse(
        envelope({ graph, next: { page: 'octocode graph query find server' } })
      ).success
    ).toBe(false);
    const routes = buildEnforcementContractIr().tools.find(
      ({ name }) => name === 'graphQuery'
    )?.collectionPaths;
    expect(routes).toContain('/data/candidates');
    expect(routes).toContain('/data/rows');
    expect(routes).not.toContain('/data/graph');
  }
);

describe('constructor lookup barriers', () => {
  it.each(reasons)(
    'retains %s as a call-only unresolved observation',
    reason => {
      const row = {
        ...site,
        reason,
        derivation: { ...site.derivation, rule: `calls:unresolved:${reason}` },
      };
      expect(acceptsSite(row)).toBe(true);
      expect(
        acceptsSite({ ...row, sourceRange: null, sourceOrigin: null })
      ).toBe(true);
      for (const extra of [
        { candidates: [] },
        { candidates: ['src/a.cs#new'] },
        { to: 'src/a.cs#new' },
        { confidence: 'high' },
        { edge: 'passes' },
        { invented: true },
        { sourceDigest: undefined },
        { sourceRange: { startByte: -1, endByte: 44 } },
        { line: null },
        { evidence: 'execution' },
      ])
        expect(acceptsSite({ ...row, ...extra })).toBe(false);
    }
  );

  it('keeps constructor reasons out of otherwise complete argument evidence', () => {
    const reference = {
      ...site,
      edge: 'passes',
      targetName: 'handler',
      recipient: {
        occurrenceId: 'argument-site-1',
        sourceRange: { startByte: 20, endByte: 45 },
        sourceOrigin: sourceOrigin(20, 45),
      },
      parseAssessment: { status: 'parsed', scope: 'occurrence' },
      argument: { groupIndex: 0, index: 0, form: 'identifier' },
      selectionByteRange: site.sourceRange,
      selectionOrigin: site.sourceOrigin,
      reason: 'scope-not-assessed',
    };
    expect(acceptsSite(reference)).toBe(true);
    for (const reason of reasons)
      expect(acceptsSite({ ...reference, reason })).toBe(false);
  });

  it('preserves ordinary call reasons and recovered-syntax precedence', () => {
    expect(
      acceptsSite({
        ...site,
        targetName: 'server',
        reason: 'ambiguous',
        candidates: ['src/a.ts#server'],
      })
    ).toBe(true);
    expect(acceptsSite({ ...site, reason: 'recovered-declaration' })).toBe(
      true
    );
    expect(acceptsSite({ ...site, reason: 'local-binding' })).toBe(true);
    expect(acceptsSite({ ...site, reason: 'constructor-resolved' })).toBe(
      false
    );
  });
});
