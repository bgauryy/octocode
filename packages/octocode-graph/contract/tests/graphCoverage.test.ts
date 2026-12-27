import { expect, it } from 'vitest';
import { directToolOutputSchema } from '@octocodeai/octocode-core/schema';
import { envelope } from './support.ts';

const graph = { id: 'snapshot', root: '/workspace', createdAt: '2026-10-26' };
const emptyLinkage = {
  linked: 0,
  eligible: 0,
  excluded: 0,
  sites: 0,
  ratio: null,
  population: 'syntax-call-sites',
};

it('keeps extraction capability independent of an empty syntax population', () => {
  const schema = directToolOutputSchema('graphQuery');
  for (const [language, callExtraction] of [
    ['assembly', 'unsupported'],
    ['python', 'supported'],
    ['', 'notAssessed'],
  ]) {
    const data = {
      graph,
      operation: 'callees',
      rows: [],
      coverage: {
        language,
        callExtraction,
        linkage: emptyLinkage,
        basis: 'syntax',
      },
    };
    expect(schema.parse(envelope(data))).toEqual(envelope(data));
  }
});

it('requires an explicit extraction assessment whenever call coverage is returned', () => {
  const schema = directToolOutputSchema('graphQuery');
  const coverage = {
    language: 'assembly',
    callExtraction: 'unsupported',
    linkage: emptyLinkage,
    basis: 'syntax',
  };
  for (const invalid of [
    { ...coverage, callExtraction: undefined },
    { ...coverage, callExtraction: 'complete' },
    { ...coverage, basis: 'semantic' },
    { ...coverage, otherLanguageRecall: 1 },
  ])
    expect(
      schema.safeParse(
        envelope({ graph, operation: 'callees', rows: [], coverage: invalid })
      ).success
    ).toBe(false);
});

it('names no language for a scope of several, whose warning names each one', () => {
  const schema = directToolOutputSchema('graphQuery');
  const data = {
    graph: { id: 'snapshot' },
    operation: 'witnesses',
    rows: [],
    coverage: {
      basis: 'syntax',
      callExtraction: 'notAssessed',
      warning:
        'Recorded call extraction: supported=[python, typescript]; unsupported=[asm]; notAssessed=[].',
    },
  };
  expect(schema.parse(envelope(data))).toEqual(envelope(data));
});

const argumentCoverage = {
  scope: 'snapshot',
  population: 'syntax-argument-slots',
  byLanguage: {
    typescript: {
      extraction: 'supported',
      referenceForms: ['identifier', 'member'],
      counts: {
        sites: 2,
        groups: 3,
        slots: 4,
        directReferences: 2,
        nonReferenceValues: 1,
        unsupportedSlots: 1,
        unsupportedGroups: 1,
      },
    },
    assembly: { extraction: 'unsupported' },
    unknown: { extraction: 'notAssessed' },
    python: { extraction: 'supported', referenceForms: ['identifier'] },
  },
};

it('keeps argument extraction separate from call coverage and scoped to its snapshot', () => {
  const callCoverage = {
    language: 'assembly',
    callExtraction: 'unsupported',
    linkage: emptyLinkage,
    basis: 'syntax',
  };
  for (const [tool, data] of [
    ['graphBuild', { graph: graph.id, argumentCoverage }],
    [
      'graphQuery',
      { graph, operation: 'stats', coverage: callCoverage, argumentCoverage },
    ],
    [
      'graphQuery',
      { graph, operation: 'witnesses', rows: [], argumentCoverage },
    ],
    [
      'graphQuery',
      { graph, operation: 'unresolved', rows: [], argumentCoverage },
    ],
  ] as const) {
    const output = envelope(data);
    expect(directToolOutputSchema(tool).parse(output)).toEqual(output);
  }
});

it('rejects fabricated argument counts and capabilities for unsupported languages', () => {
  const schema = directToolOutputSchema('graphQuery');
  const supported = argumentCoverage.byLanguage.typescript;
  const counts = supported.counts;
  for (const invalid of [
    { ...argumentCoverage, scope: 'matching-rows' },
    { ...argumentCoverage, population: 'syntax-call-sites' },
    {
      ...argumentCoverage,
      byLanguage: { assembly: { extraction: 'unsupported', counts } },
    },
    {
      ...argumentCoverage,
      byLanguage: {
        unknown: { extraction: 'notAssessed', referenceForms: ['identifier'] },
      },
    },
    {
      ...argumentCoverage,
      byLanguage: { typescript: { ...supported, referenceForms: [] } },
    },
    {
      ...argumentCoverage,
      byLanguage: {
        typescript: { ...supported, referenceForms: ['inferredCallback'] },
      },
    },
    {
      ...argumentCoverage,
      byLanguage: {
        typescript: { ...supported, counts: { ...counts, slots: -1 } },
      },
    },
    {
      ...argumentCoverage,
      byLanguage: { typescript: { ...supported, counts: { slots: 4 } } },
    },
    { ...argumentCoverage, invocationRecall: 1 },
  ])
    expect(
      schema.safeParse(
        envelope({ graph, operation: 'stats', argumentCoverage: invalid })
      ).success
    ).toBe(false);
});
