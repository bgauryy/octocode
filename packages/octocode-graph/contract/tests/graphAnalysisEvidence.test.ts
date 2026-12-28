import { sourceOrigin } from './source-evidence.ts';
import { expect, it } from 'vitest';
import { directToolOutputSchema } from '@octocodeai/octocode-core/schema';
import { graphQuery } from '../graph-query.ts';
import { envelope } from './support.ts';

const graph = { id: 'snapshot', root: '/workspace', createdAt: '2026-10-26' };
const site = {
  id: 'site:1',
  from: 'src/a.ts#run',
  path: 'src/a.ts',
  line: 4,
  sourceDigest: 'sha256:source',
  sourceRange: { startByte: 20, endByte: 29 },
  sourceOrigin: sourceOrigin(20, 29),
  derivation: { rule: 'calls:local', version: 'graph-analysis:6/facts:3' },
  evidence: 'syntax',
};

it('validates each witness and unresolved site even inside graph results', () => {
  const schema = directToolOutputSchema('graphQuery');
  const witness = {
    ...site,
    to: 'src/a.ts#work',
    edge: 'calls',
    via: 'call',
    confidence: 'high',
    test: false,
  };
  const unresolved = {
    ...site,
    targetName: 'dispatch',
    edge: 'calls',
    reason: 'ambiguous',
    candidates: ['src/a.ts#work'],
  };
  expect(
    schema.safeParse(
      envelope({
        graph,
        operation: 'witnesses',
        rows: [
          { ...witness, line: null, sourceRange: null, sourceOrigin: null },
        ],
      })
    ).success
  ).toBe(true);
  expect(
    schema.safeParse(
      envelope({
        graph,
        operation: 'unresolved',
        rows: [{ ...unresolved, line: null }],
      })
    ).success
  ).toBe(false);
  for (const [op, result] of [
    ['witnesses', witness],
    ['unresolved', unresolved],
  ] as const) {
    const data = { graph, operation: op, rows: [result] };
    expect(schema.parse(envelope(data))).toEqual(envelope(data));
    expect(
      schema.safeParse(
        envelope({
          ...data,
          rows: [{ ...result, evidence: 'execution' }],
        })
      ).success
    ).toBe(false);
    expect(
      schema.safeParse(
        envelope({
          ...data,
          rows: [{ ...result, sourceDigest: undefined }],
        })
      ).success
    ).toBe(false);
    expect(
      schema.safeParse(
        envelope({ ...data, rows: [{ ...result, invented: true }] })
      ).success
    ).toBe(false);
  }
  expect(
    schema.safeParse(
      envelope({ graph, operation: 'unresolved', rows: [witness] })
    ).success
  ).toBe(false);
});

it('preserves existing graph node fields beside declaration evidence', () => {
  const schema = directToolOutputSchema('graphQuery');
  const node = {
    id: 'src/a.ts#run',
    kind: 'function',
    symbolName: 'run',
    path: 'src/a.ts',
    line: 1,
    exported: true,
    parent: 'src/a.ts',
    in: { calls: 2 },
    out: { uses: 1 },
    occurrenceId: 'source:run',
    parseAssessment: { status: 'parsed', scope: 'declaration' },
  };
  expect(schema.parse(envelope({ graph, operation: 'node', node }))).toEqual(
    envelope({ graph, operation: 'node', node })
  );
  expect(
    schema.parse(
      envelope({ graph, operation: 'callees', target: node, rows: [] })
    )
  ).toEqual(envelope({ graph, operation: 'callees', target: node, rows: [] }));
});

it('requires explicit span availability and versioned graph derivations', () => {
  const schema = directToolOutputSchema('graphQuery');
  const row = {
    ...site,
    targetName: 'dispatch',
    edge: 'calls',
    reason: 'ambiguous',
  };
  const data = { graph, operation: 'unresolved', rows: [row] };
  const unavailable = {
    ...data,
    rows: [{ ...row, sourceRange: null, sourceOrigin: null }],
  };
  expect(schema.parse(envelope(unavailable))).toEqual(envelope(unavailable));
  // Lean rows (includeProvenance:false) omit derivation; a present one is complete.
  const { derivation: _derivation, ...lean } = row;
  const leanData = envelope({ ...data, rows: [lean] });
  expect(schema.parse(leanData)).toEqual(leanData);
  for (const invalid of [
    { ...row, sourceRange: undefined },
    { ...row, sourceOrigin: undefined },
    { ...row, sourceOrigin: null },
    { ...row, sourceRange: null },
    { ...row, sourceRange: { startByte: -1, endByte: 29 } },
    { ...row, derivation: { rule: 'calls:local' } },
    { ...row, derivation: { rule: '', version: 'v1' } },
    { ...row, derivation: { rule: 'calls:local', version: '' } },
  ])
    expect(
      schema.safeParse(envelope({ ...data, rows: [invalid] })).success
    ).toBe(false);
});

it('rejects incomplete argument evidence and keeps paths distinct from invocation', () => {
  const schema = directToolOutputSchema('graphQuery');
  const data = {
    graph,
    operation: 'unresolved',
    rows: [
      {
        ...site,
        targetName: 'callback',
        edge: 'passes',
        reason: 'not-declared-in-repo',
      },
    ],
  };
  expect(schema.safeParse(envelope(data)).success).toBe(false);
  expect(
    schema.safeParse(
      envelope({
        ...data,
        rows: [{ ...data.rows[0], relation: 'passes' }],
      })
    ).success
  ).toBe(false);
  const path = {
    graph,
    operation: 'path',
    found: true,
    path: [],
    interpretation: {
      kind: 'candidate',
      conditionCompatibility: 'notAssessed',
      execution: 'notObserved',
    },
  };
  expect(schema.parse(envelope(path))).toEqual(envelope(path));
  expect(
    schema.safeParse(
      envelope({
        ...path,
        interpretation: { ...path.interpretation, execution: 'proven' },
      })
    ).success
  ).toBe(false);
});

it('admits bounded evidence queries and rejects ignored options', () => {
  expect(
    graphQuery.schema.safeParse({
      operation: 'witnesses',
      target: 'src/a.ts',
      to: 'work',
      edges: ['calls'],
      limit: 1,
    }).success
  ).toBe(true);
  expect(
    graphQuery.schema.safeParse({
      operation: 'unresolved',
      target: 'src/a.ts',
      edges: ['passes'],
      limit: 1,
    }).success
  ).toBe(true);
  for (const query of [
    { operation: 'unresolved', to: 'work' },
    { operation: 'unresolved', confidence: 'low' },
    { operation: 'unresolved', edges: [] },
    { operation: 'unresolved', edges: ['invokes'] },
    { operation: 'witnesses', depth: 2 },
  ])
    expect(graphQuery.schema.safeParse(query).success).toBe(false);
});

it('retains a null linkage ratio instead of claiming recall on no eligible sites', () => {
  const schema = directToolOutputSchema('graphBuild');
  const data = {
    graph: 'snapshot',
    linkage: {
      linked: 0,
      eligible: 0,
      excluded: 3,
      sites: 3,
      ratio: null,
      population: 'syntax-call-sites',
    },
  };
  expect(schema.parse(envelope(data))).toEqual(envelope(data));
  expect(
    schema.safeParse(
      envelope({
        ...data,
        linkage: { ...data.linkage, population: 'all-runtime-calls' },
      })
    ).success
  ).toBe(false);
  expect(
    directToolOutputSchema('graphQuery').safeParse(
      envelope({
        graph: { id: 'snapshot', root: '/r', createdAt: '2026-10-26' },
        extraction: { parsedFiles: 1, reusedFiles: -1 },
      })
    ).success
  ).toBe(false);
});
