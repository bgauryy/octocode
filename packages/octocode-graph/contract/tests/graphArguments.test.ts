import { sourceOrigin } from './source-evidence.ts';
import { expect, it } from 'vitest';
import { directToolOutputSchema } from '@octocodeai/octocode-core/schema';
import { envelope } from './support.ts';

const graph = { id: 'snapshot', root: '/workspace', createdAt: '2026-10-26' };
const schema = directToolOutputSchema('graphQuery');
const site = {
  id: 'argument:1',
  from: 'src/a.ts#run',
  path: 'src/a.ts',
  line: 4,
  sourceDigest: 'sha256:decoded-source',
  sourceRange: { startByte: 26, endByte: 40 },
  sourceOrigin: sourceOrigin(26, 40),
  derivation: {
    rule: 'passes:local',
    version: 'graph-analysis:7/facts:4/syntax-argument-reference:1',
  },
  evidence: 'syntax',
  edge: 'passes',
  recipient: {
    occurrenceId: 'argument-site:computed-recipient',
    sourceRange: { startByte: 12, endByte: 41 },
    sourceOrigin: sourceOrigin(12, 41),
  },
  parseAssessment: { status: 'parsed', scope: 'occurrence' },
};
const reference = {
  ...site,
  argument: { groupIndex: 1, index: 0, label: 'callback', form: 'identifier' },
  targetName: 'handler',
  selectionByteRange: { startByte: 33, endByte: 40 },
  selectionOrigin: sourceOrigin(33, 40),
};
const witness = {
  ...reference,
  to: 'src/a.ts#handler',
  via: 'local',
  confidence: 'high',
  test: false,
};
const response = (op: string, result: unknown) =>
  envelope({ graph, operation: op, rows: [result] });

it('retains argument premises independently of a named recipient or call join', () => {
  for (const form of [
    'identifier',
    'qualified',
    'member',
    'addressOf',
    'borrow',
    'methodReference',
  ]) {
    const row = { ...witness, argument: { ...reference.argument, form } };
    const data = response('witnesses', row);
    expect(schema.parse(data)).toEqual(data);
  }
  const repeated = {
    ...witness,
    id: 'argument:2',
    argument: { groupIndex: 1, index: 1, form: 'identifier' },
    sourceRange: { startByte: 42, endByte: 49 },
    sourceOrigin: sourceOrigin(42, 49),
    selectionByteRange: { startByte: 42, endByte: 49 },
    selectionOrigin: sourceOrigin(42, 49),
    recipient: {
      ...witness.recipient,
      sourceRange: { startByte: 12, endByte: 50 },
      sourceOrigin: sourceOrigin(12, 50),
    },
  };
  const data = envelope({
    graph,
    operation: 'witnesses',
    rows: [witness, repeated],
  });
  expect(schema.parse(data)).toEqual(data);
});

it('requires complete typed argument evidence on passes witnesses', () => {
  for (const invalid of [
    { ...witness, recipient: undefined },
    { ...witness, recipient: { sourceRange: site.recipient.sourceRange } },
    { ...witness, recipient: { ...site.recipient, callId: 'named-call' } },
    { ...witness, sourceRange: null, sourceOrigin: null },
    { ...witness, line: null },
    { ...witness, selectionByteRange: undefined },
    { ...witness, sourceOrigin: undefined },
    { ...witness, sourceOrigin: null },
    { ...witness, selectionOrigin: undefined },
    { ...witness, recipient: { ...site.recipient, sourceOrigin: undefined } },
    { ...witness, parseAssessment: undefined },
    { ...witness, targetName: undefined },
    { ...witness, argument: { index: 0, form: 'identifier' } },
    { ...witness, argument: { groupIndex: 0, index: -1, form: 'identifier' } },
    { ...witness, argument: { groupIndex: 0, index: 0, form: 'callable' } },
    { ...witness, selectionByteRange: { startByte: -1, endByte: 40 } },
    { ...witness, invoked: true },
  ])
    expect(schema.safeParse(response('witnesses', invalid)).success).toBe(
      false
    );
});

it('keeps unresolved binding premises and lexical blockers explicit', () => {
  for (const reason of [
    'external-package',
    'not-declared-in-repo',
    'type-qualified-unmatched',
    'member-unknown-receiver-in-repo',
    'ambiguous',
    'arity-mismatch',
    'other',
    'scope-not-assessed',
  ]) {
    const data = response('unresolved', { ...reference, reason });
    expect(schema.parse(data)).toEqual(data);
  }
  const recovered = {
    ...reference,
    reason: 'recovered-occurrence',
    parseAssessment: {
      status: 'recovered',
      scope: 'occurrence',
      reason: 'syntaxRecovery',
    },
  };
  const blocker = {
    ...reference,
    reason: 'binding-unrepresented',
    bindingSourceRange: { startByte: 2, endByte: 9 },
    bindingOrigin: sourceOrigin(2, 9, 'unit:enclosing'),
  };
  for (const row of [
    recovered,
    {
      ...recovered,
      bindingSourceRange: blocker.bindingSourceRange,
      bindingOrigin: blocker.bindingOrigin,
    },
    blocker,
  ]) {
    const data = response('unresolved', row);
    expect(schema.parse(data)).toEqual(data);
  }
  for (const invalid of [
    { ...blocker, bindingSourceRange: undefined },
    { ...blocker, bindingOrigin: undefined },
    { ...recovered, bindingSourceRange: blocker.bindingSourceRange },
    { ...recovered, bindingOrigin: blocker.bindingOrigin },
    { ...blocker, bindingSourceRange: null },
    { ...blocker, candidates: ['src/a.ts#unrelatedGlobal'] },
    { ...reference, reason: 'scope-not-assessed', candidates: [] },
    {
      ...reference,
      reason: 'scope-not-assessed',
      bindingSourceRange: blocker.bindingSourceRange,
    },
    { ...recovered, candidates: ['src/a.ts#unrelatedGlobal'] },
    { ...reference, reason: 'recovered-declaration' },
    { ...reference, reason: 'local-binding' },
    { ...reference, reason: 'ambiguous', to: 'src/a.ts#handler' },
  ])
    expect(schema.safeParse(response('unresolved', invalid)).success).toBe(
      false
    );
});

it('preserves unsupported slots and groups without invented references or indexes', () => {
  const slot = {
    ...site,
    construct: 'spread_element',
    argument: { groupIndex: 0, index: 2, label: 'args', form: 'unsupported' },
    reason: 'unsupported-argument-form',
  };
  const group = {
    ...site,
    construct: 'block_argument',
    argument: { groupIndex: 1, form: 'unsupportedGroup' },
    reason: 'unsupported-argument-group',
  };
  for (const row of [slot, group]) {
    const data = response('unresolved', row);
    expect(schema.parse(data)).toEqual(data);
    for (const invalid of [
      { ...row, targetName: 'invented' },
      { ...row, selectionByteRange: site.sourceRange },
      { ...row, candidates: [] },
      { ...row, construct: undefined },
      { ...row, construct: '' },
      { ...row, sourceRange: null, sourceOrigin: null },
    ])
      expect(schema.safeParse(response('unresolved', invalid)).success).toBe(
        false
      );
    expect(schema.safeParse(response('witnesses', row)).success).toBe(false);
  }
  for (const argument of [
    { ...group.argument, index: 0 },
    { ...group.argument, label: 'invented' },
    { groupIndex: 0, form: 'unsupported' },
  ])
    expect(
      schema.safeParse(response('unresolved', { ...group, argument })).success
    ).toBe(false);
});

it('does not admit argument premises through legacy calls and projection branches', () => {
  const legacy = {
    id: 'projection:1',
    from: 'src/a.ts',
    to: 'src/b.ts',
    path: 'src/a.ts',
    line: null,
    sourceDigest: site.sourceDigest,
    sourceRange: null,
    sourceOrigin: null,
    derivation: { rule: 'imports:static-import', version: 'v1' },
    evidence: 'syntax',
    edge: 'imports',
    via: 'static-import',
    confidence: 'high',
    test: false,
  };
  const data = response('witnesses', legacy);
  expect(schema.parse(data)).toEqual(data);
  for (const invalid of [
    { ...legacy, edge: 'passes' },
    { ...legacy, recipient: site.recipient },
    { ...witness, edge: 'calls' },
  ])
    expect(schema.safeParse(response('witnesses', invalid)).success).toBe(
      false
    );
});
