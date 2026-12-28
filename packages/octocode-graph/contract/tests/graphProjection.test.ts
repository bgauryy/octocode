import { describe, expect, it } from 'vitest';
import { z } from 'zod';
import { graphQuery } from '../graph-query.ts';
import { graphUnresolvedReason } from '../fields.ts';
import { GraphUnresolvedSiteSchema } from '../rows/evidence.ts';
import { GraphResultRowSchema } from '../rows/collections.ts';
import { directToolOutputSchema } from '@octocodeai/octocode-core/schema';
import { published } from './support.ts';
import { envelope } from './support.ts';
import { sourceOrigin } from './source-evidence.ts';
import { Ajv2020 } from 'ajv/dist/2020.js';

const schema = directToolOutputSchema('graphQuery');
const accepts = new Ajv2020({ strict: false }).compile(
  published('graphQuery', 'exact')
);
const graph = { id: 'snapshot', root: '/workspace', createdAt: '2026-10-29' };
const site = {
  id: 'site-1',
  from: 'src/a.ts#run',
  path: 'src/a.ts',
  line: 1,
  targetName: 'handler',
  sourceDigest: 'source-digest',
  sourceRange: { startByte: 10, endByte: 20 },
  sourceOrigin: 'identity',
  derivation: { rule: 'calls:unresolved:external-package', version: '1' },
  evidence: 'syntax',
  edge: 'calls',
  reason: 'external-package',
};

describe('explicit graph provenance projection', () => {
  it('defaults to lean rows and admits the explicit full choice', () => {
    const query = { operation: 'find', target: 'handler' };
    expect(graphQuery.schema.parse(query)).toMatchObject({
      includeProvenance: false,
    });
    for (const includeProvenance of [true, false]) {
      const row = { ...query, includeProvenance };
      expect(graphQuery.schema.safeParse(row).success).toBe(true);
      expect(accepts({ queries: [row] })).toBe(true);
    }
    expect(
      accepts({ queries: [{ ...query, includeProvenance: 'false' }] })
    ).toBe(false);
  });

  it('retains identity mappings beside complex mappings in the same response', () => {
    const data = envelope({
      graph,
      operation: 'unresolved',
      rows: [
        site,
        { ...site, id: 'site-2', sourceOrigin: sourceOrigin(10, 20) },
      ],
    });
    expect(schema.parse(data)).toEqual(data);
  });

  it('requires spans and source identity even for the compact marker', () => {
    for (const extra of [
      { sourceDigest: undefined },
      { sourceRange: undefined },
      { sourceRange: null },
      { sourceOrigin: 'omitted' },
      { sourceOrigin: true },
    ]) {
      expect(
        schema.safeParse(
          envelope({
            graph,
            operation: 'unresolved',
            rows: [{ ...site, ...extra }],
          })
        ).success
      ).toBe(false);
    }
  });

  it('keeps each argument and binding range when their mappings are identities', () => {
    const row = {
      ...site,
      edge: 'passes',
      reason: 'binding-unrepresented',
      recipient: {
        occurrenceId: 'recipient-1',
        sourceRange: { startByte: 5, endByte: 21 },
        sourceOrigin: 'identity',
      },
      parseAssessment: { status: 'parsed', scope: 'occurrence' },
      argument: { groupIndex: 0, index: 0, form: 'identifier' },
      selectionByteRange: site.sourceRange,
      selectionOrigin: 'identity',
      bindingSourceRange: { startByte: 1, endByte: 4 },
      bindingOrigin: 'identity',
    };
    const data = envelope({ graph, operation: 'unresolved', rows: [row] });
    expect(schema.parse(data)).toEqual(data);
    expect(
      schema.safeParse(
        envelope({
          graph,
          operation: 'unresolved',
          rows: [{ ...row, bindingSourceRange: undefined }],
        })
      ).success
    ).toBe(false);
  });
});

describe('graph evidence filters', () => {
  it('filters unresolved rows by the reasons the rows report', () => {
    const reasons = new Set<string>();
    const collect = (node: unknown): void => {
      if (node instanceof z.ZodUnion) {
        for (const option of node.options) collect(option);
        return;
      }
      if (!(node instanceof z.ZodObject)) return;
      const reason: unknown = node.shape.reason;
      if (reason instanceof z.ZodEnum)
        for (const value of reason.options) reasons.add(String(value));
      else if (reason instanceof z.ZodLiteral)
        for (const value of reason.values) reasons.add(String(value));
    };
    collect(GraphUnresolvedSiteSchema);
    expect(reasons).toEqual(new Set(graphUnresolvedReason.options));
    const row = {
      operation: 'unresolved',
      reasons: ['ambiguous', 'other'],
      target: ['src/a.ts', 'src/b.ts'],
    };
    expect(graphQuery.schema.safeParse(row).success).toBe(true);
    expect(accepts({ queries: [row] })).toBe(true);
    for (const invalid of [
      { ...row, reasons: [] },
      { ...row, reasons: ['unknown-reason'] },
      { ...row, target: [] },
      { operation: 'find', target: 'a', reasons: ['other'] },
      { operation: 'find', target: ['a', 'b'] },
    ]) {
      expect(graphQuery.schema.safeParse(invalid).success).toBe(false);
      expect(accepts({ queries: [invalid] })).toBe(false);
    }
    const witnesses = { operation: 'witnesses', target: ['src/a.ts', 'b'] };
    expect(accepts({ queries: [witnesses] })).toBe(true);
  });
});

describe('graph row defaults', () => {
  it('lets a default row leave out its occurrence id, a false test, and what its page states once', () => {
    const {
      id: _id,
      from: _from,
      evidence: _evidence,
      derivation: _derivation,
      sourceDigest: _digest,
      sourceRange: _range,
      sourceOrigin: _origin,
      ...unresolved
    } = site;
    const witness = {
      path: site.path,
      line: site.line,
      to: 'src/a.ts#handler',
      edge: 'calls',
      via: 'local',
      confidence: 'high',
    };
    // coverage.basis states what the rows rest on: no page field repeats it.
    const shared = { from: site.from };
    for (const [operation, row] of [
      ['unresolved', unresolved],
      ['witnesses', witness],
    ] as const) {
      const page = envelope({ graph, operation, ...shared, rows: [row] });
      expect(schema.parse(page)).toEqual(page);
      // A row may still state its own, and a full row keeps its id.
      const stated = {
        ...row,
        ...shared,
        id: 'site-1',
        ...(operation === 'witnesses' ? { test: true } : {}),
      };
      const full = envelope({ graph, operation, rows: [stated] });
      expect(schema.parse(full)).toEqual(full);
    }
  });

  it('lets a site whose from is its file leave out path', () => {
    const fileWitness = {
      from: 'src/a.ts',
      to: 'src/b.ts',
      edge: 'imports',
      via: 'static-import',
      line: 1,
      confidence: 'high',
    };
    const { path: _path, ...placed } = site;
    const fileSite = { ...placed, from: 'src/a.ts' };
    for (const [operation, row] of [
      ['witnesses', fileWitness],
      ['unresolved', fileSite],
    ] as const) {
      const page = envelope({
        graph: { id: 'snapshot' },
        operation,
        rows: [row],
      });
      expect(schema.parse(page)).toEqual(page);
    }
  });

  it("states a package import's kind beside its declaration status", () => {
    const packageWitness = {
      from: 'src/a.ts',
      to: 'pkg:@scope/ai',
      edge: 'imports',
      via: 'external',
      importKind: 'type-import',
      line: 1,
      confidence: 'high',
    };
    const page = envelope({
      graph: { id: 'snapshot' },
      operation: 'witnesses',
      rows: [packageWitness],
    });
    expect(schema.parse(page)).toEqual(page);
    const passes = { ...packageWitness, edge: 'passes' };
    const rejected = envelope({
      graph: { id: 'snapshot' },
      operation: 'witnesses',
      rows: [passes],
    });
    expect(schema.safeParse(rejected).success).toBe(false);
  });

  it("states each import's load on witnesses and on import diagnostics", () => {
    const page = (operation: string, rows: unknown[]) =>
      envelope({ graph: { id: 'snapshot' }, operation, rows });
    const witness = {
      from: 'src/a.ts',
      to: 'src/b.ts',
      edge: 'imports',
      via: 'type-import',
      load: 'type',
      line: 1,
      confidence: 'high',
    };
    const packageWitness = {
      ...witness,
      to: 'pkg:big-lib',
      via: 'external',
      importKind: 'dynamic-import',
      load: 'deferred',
    };
    const diagnostic = {
      path: 'src/a.ts',
      code: 'outside-root',
      message: '"../outside/b"',
      line: 2,
      importKind: 'static-import',
      load: 'eager',
    };
    for (const [operation, row] of [
      ['witnesses', witness],
      ['witnesses', packageWitness],
      ['diagnostics', diagnostic],
    ] as const) {
      expect(schema.parse(page(operation, [row]))).toEqual(
        page(operation, [row])
      );
      const unknownLoad = page(operation, [{ ...row, load: 'later' }]);
      expect(schema.safeParse(unknownLoad).success).toBe(false);
    }
  });

  it("states a declaration's parameter and return type text", () => {
    const symbol = {
      id: 'src/run.ts#runQuery',
      kind: 'function',
      path: 'src/run.ts',
      line: 3,
      symbolName: 'runQuery',
      params: '(graph: Graph, query: string)',
      returns: 'QueryResult',
    };
    const data = envelope({ graph, operation: 'symbols', rows: [symbol] });
    expect(schema.parse(data)).toEqual(data);
    const numeric = envelope({
      graph,
      operation: 'symbols',
      rows: [{ ...symbol, params: 2 }],
    });
    expect(schema.safeParse(numeric).success).toBe(false);
  });

  it('omits derivation from lean rows and keeps it on full rows', () => {
    const { derivation: _derivation, ...lean } = site;
    for (const row of [site, lean]) {
      const data = envelope({ graph, operation: 'unresolved', rows: [row] });
      expect(schema.parse(data)).toEqual(data);
    }
  });
});

describe('one name per concept on graph rows', () => {
  it("keeps an issue finding's numeric confidence beside the traversal rows' named one", () => {
    const finding = {
      id: 'ffb0b0ced26f',
      detector: 'cycle',
      subject: 'src/a.ts',
      score: 0.2,
      confidence: 0.85,
    };
    const page = envelope({ graph, operation: 'issues', rows: [finding] });
    expect(schema.parse(page)).toEqual(page);
  });

  it("counts an edge's sites as siteCount: sites is lspSearch's list of positions", () => {
    const fields = Object.keys(GraphResultRowSchema.shape);
    expect(fields).toContain('siteCount');
    expect(fields).not.toContain('sites');
  });
});
