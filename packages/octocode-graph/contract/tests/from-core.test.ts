/** The graph tools inside the joined contract: text, admission, routes, metadata. */
import { describe, expect, it } from 'vitest';
import {
  buildEnforcementContractIr,
  buildNativeParityFixtures,
  directToolOutputSchema,
  DIRECT_TOOL_DEFINITIONS,
  isBetaTool,
  MAX_BULK_QUERIES,
  publishedInput,
  selectedRowSchemas,
} from '@octocodeai/octocode-core/schema';
import { mcpInstructions } from '@octocodeai/octocode-core/mcp';
import { z } from 'zod';
import { graphBuild } from '../graph-build.ts';
import { graphQuery } from '../graph-query.ts';
import { sourceDigest, sourceOrigin } from './source-evidence.ts';
import {
  type EmittedJson,
  envelope,
  published,
  rowNote,
  tool,
} from './support.ts';

const NAMES = ['graphBuild', 'graphQuery'];
/**
 * What the two listed tools may weigh together, in UTF-8 bytes: the measured
 * 5,512 rounded up to the next 100. It rises only for text an agent acts on.
 */
const LISTED_MAX_BYTES = 5_600;

const ir = buildEnforcementContractIr();
const entry = (name: string): EmittedJson => {
  const found = ir.tools.find(candidate => candidate.name === name);
  if (!found) throw new Error(`${name} is not in the contract`);
  return found;
};
const accepts = (query: Record<string, unknown>) =>
  graphQuery.schema.safeParse(query).success;
const listed = (name: string) => ({
  name,
  description: tool(name).description,
  inputSchema: published(name),
  annotations: tool(name).annotations,
});

describe('listing', () => {
  it('keeps the two tools within their measured size', ({ task }) => {
    const bytes = Buffer.byteLength(JSON.stringify(NAMES.map(listed)));
    Object.assign(task.meta, { listedBytes: bytes });
    expect(bytes).toBeLessThanOrEqual(LISTED_MAX_BYTES);
  });

  it('serves no sentence twice in a tool, nor one the instructions state', () => {
    const sentences = (text: string) =>
      text
        .split(/(?<=[.!?])\s+|\n+/)
        .map(s => s.trim())
        .filter(Boolean);
    const shared = new Set(
      sentences(mcpInstructions(DIRECT_TOOL_DEFINITIONS.map(t => t.name)))
    );
    for (const name of NAMES) {
      const texts: string[] = [];
      JSON.stringify(listed(name), (key, value) => {
        if (key === 'description' && typeof value === 'string')
          texts.push(value);
        return value;
      });
      const all = texts.flatMap(sentences).filter(s => s.length > 20);
      expect(
        all.filter((s, i) => all.indexOf(s) !== i),
        name
      ).toEqual([]);
      expect(
        all.filter(s => shared.has(s)),
        name
      ).toEqual([]);
    }
  });

  it('offers beta tools with truthful workspace hints', () => {
    for (const name of NAMES) expect(isBetaTool(name)).toBe(true);
    // A hint equal to its MCP default is omitted: graphBuild writes.
    expect(tool('graphBuild').annotations).toEqual({
      destructiveHint: false,
      idempotentHint: true,
      openWorldHint: false,
    });
    expect(tool('graphQuery').annotations).toEqual({
      readOnlyHint: true,
      openWorldHint: false,
    });
  });

  it('batches one build and the shared number of queries', () => {
    expect(published('graphBuild').properties.queries.maxItems).toBe(1);
    const build = { path: '.' };
    expect(
      tool('graphBuild').inputSchema.safeParse({ queries: [build, build] })
        .success
    ).toBe(false);
    const queries = Array.from({ length: MAX_BULK_QUERIES }, () => ({
      operation: 'stats',
    }));
    expect(tool('graphQuery').inputSchema.safeParse({ queries }).success).toBe(
      true
    );
  });
});

describe('text', () => {
  it('routes dependents, cycles and impact through both tools', () => {
    const route =
      /dependents, cycles, impact, issues → graphBuild → graphQuery/;
    expect(mcpInstructions(NAMES)).toMatch(route);
    expect(mcpInstructions(['graphQuery'])).not.toMatch(route);
    const lines = mcpInstructions(['securityCheck', ...NAMES]).split('\n');
    const at = lines.findIndex(line => route.test(line));
    expect(lines[at - 1]).toMatch(/^- securityCheck before/);
  });

  it('leads with dependency, caller and impact choices and no fixed order', () => {
    const { description } = graphQuery;
    const opening = description.split('</when>')[0];
    for (const operation of ['deps', 'dependents', 'callers', 'impact'])
      expect(opening).toContain(operation);
    expect(description).not.toMatch(/stats, then find|stats first/);
  });

  it('says where a graph is written and how to graph a clone', () => {
    expect(graphBuild.description).toMatch(/Writes \.octocode\/graph/);
    expect(graphBuild.description).toMatch(
      /To graph a clone, set OCTOCODE_GRAPH_HOME \(MCP\/CLI env or home \.env\)/
    );
  });

  it('says what passes edges leave out, how to pin a graph and which side is target', () => {
    const text = JSON.stringify(published('graphQuery'));
    expect(text).toMatch(/assignments and returns record none/);
    expect(text).toContain("graphBuild's `graph`");
    expect(JSON.stringify(z.toJSONSchema(graphQuery.schema))).toMatch(
      /Callee or destination; target is the caller/
    );
  });

  it('states the stats view default without a schema default', () => {
    const view =
      published('graphQuery').properties.queries.items.properties.view;
    expect(view).not.toHaveProperty('default');
    expect(rowNote('graphQuery', 'view')).toMatch(
      /stats: summary:[^]*Omit: summary\./
    );
  });

  it('says what an output rankBy label means', () => {
    const labels: string[] = [];
    JSON.stringify(
      z.toJSONSchema(directToolOutputSchema('graphQuery'), {
        unrepresentable: 'any',
      }),
      (key, value) => {
        // The request echo keeps its input enum; the printed label is free text.
        if (key === 'rankBy' && value?.description && !value.enum)
          labels.push(value.description);
        return value;
      }
    );
    expect(labels.length).toBeGreaterThan(0);
    for (const label of labels)
      expect(label).toMatch(/fanIn[^.]*fanOut[^.]*pageRank/);
  });
});

describe('admission', () => {
  it('takes the fields and views each operation serves', () => {
    for (const view of ['files', 'modules'])
      for (const [operation, taken] of Object.entries({
        deps: true,
        dependents: true,
        callers: true,
        callees: false,
        walk: false,
      }))
        expect(accepts({ operation, target: 'src', view }), operation).toBe(
          taken
        );
    expect(
      accepts({ operation: 'witnesses', target: 'a.ts', symbolName: 'f' })
    ).toBe(true);
    expect(accepts({ operation: 'unresolved', symbolName: 'f' })).toBe(true);
    expect(accepts({ operation: 'stats', graph: 'pinned' })).toBe(true);
    expect(
      graphBuild.schema.safeParse({ path: '.', exclude: ['target'] }).success
    ).toBe(true);
    expect(
      graphQuery.schema.parse({ operation: 'stats', path: '.' })
    ).toMatchObject({ includeProvenance: false });
  });

  it('publishes the target batch size the viewer sends, exactly', () => {
    const selections: EmittedJson = selectedRowSchemas(tool('graphQuery'));
    for (const operation of ['symbols', 'witnesses', 'unresolved']) {
      const cap = selections[
        `operation=${operation}`
      ].properties.target.anyOf.find(
        (arm: { type?: string }) => arm.type === 'array'
      ).maxItems;
      expect(cap, operation).toBeGreaterThan(0);
      const target = Array.from({ length: cap }, (_, i) => `f${i}.ts`);
      expect(accepts({ operation, target })).toBe(true);
      expect(accepts({ operation, target: [...target, 'extra.ts'] })).toBe(
        false
      );
    }
  });

  it('answers every parity case as declared and keeps page progress private', () => {
    const cases = buildNativeParityFixtures().filter(({ tool: name }) =>
      NAMES.includes(name)
    );
    expect(new Set(cases.map(({ accepted }) => accepted))).toEqual(
      new Set([true, false])
    );
    const input = publishedInput(tool('graphQuery'));
    for (const fixture of cases)
      if (fixture.tool === 'graphQuery' && fixture.accepted)
        expect(input.safeParse(fixture.input).success, fixture.id).toBe(true);
    for (const row of [
      { operation: 'unresolved', edges: ['calls', 'passes'], offset: 1 },
      { operation: 'candidates', target: 'server', offset: 0 },
    ])
      expect(input.safeParse({ queries: [row] }).success).toBe(false);
  });
});

describe('output metadata', () => {
  it('routes the evidence collections, parents first, and no metadata', () => {
    expect(new Set(entry('graphBuild').collectionPaths)).toEqual(
      new Set(['/data/pruned', '/data/skippedPaths/entries'])
    );
    const paths: string[] = entry('graphQuery').collectionPaths;
    const under = (at: string, names: string[]) =>
      names.map(name => `${at}/${name}`);
    expect(new Set(paths)).toEqual(
      new Set([
        ...under('/data', [
          'rows',
          'hops',
          'around',
          'languages',
          'candidates',
        ]),
        ...under('/data/summary', [
          'changed',
          'configChanges',
          'components',
          'notes',
          'unlinkedPathImports',
        ]),
        '/data/baseline/resolvedFindings',
        ...under('/data/rows/*', [
          'nodes',
          'witness',
          'files',
          'candidates',
          'declarations',
        ]),
        ...under('/data/rows/*/evidence', [
          'members',
          'witness',
          'suggestedCuts',
          'dirs',
          'exports',
          'sites',
          'mentionedIn',
          'textMentions',
          'mentionedIn/*',
          'textMentions/*',
        ]),
      ])
    );
    for (const [index, path] of paths.entries())
      for (const parent of paths.filter(p => path.startsWith(`${p}/`)))
        expect(paths.indexOf(parent)).toBeLessThan(index);
  });

  it('hoists only from, and states a snapshot once per batch', () => {
    for (const name of NAMES)
      expect(entry(name).hoistPlan, name).toMatchObject({
        omitWhen: [],
        batch: { identity: [], disclosure: [], hints: false, related: false },
      });
    expect(entry('graphQuery').hoistPlan.holder).toEqual([
      { collection: '/data/rows', fields: ['from'] },
    ]);
    const { required, optional, batchStatedOnce } =
      entry('graphQuery').pageContextFields;
    expect(required).toContain('/data/graph/id');
    expect(optional).toContain('/data/graph/root');
    expect(batchStatedOnce).toEqual([
      expect.objectContaining({ by: '/data/graph/id' }),
    ]);
    expect(entry('graphBuild').pageContextFields.required).toContain(
      '/data/graph'
    );
  });
});

describe('output rows', () => {
  const graph = { id: 'snapshot', root: '/repo', createdAt: '2026-10-26' };
  const output = directToolOutputSchema('graphQuery');

  it.each([
    {
      id: 'finding',
      roles: ['generated'],
      evidence: {
        members: ['a', 'b'],
        mentionedIn: { name: [{ path: 'a.ts', line: 2 }] },
        textMentions: { name: [{ path: 'b.ts', line: 3 }] },
        entryRules: ['exported'],
      },
    },
    {
      detector: 'unused-export',
      evidence: { exports: ['run', 'stop'], count: 2 },
    },
  ])('keeps nested evidence of a finding', finding => {
    const reply = envelope({
      graph,
      operation: 'diagnostics',
      rows: [finding],
      summary: { notes: ['Unknown compilation context'], total: 1 },
      baseline: { resolvedFindings: [{ id: 'resolved' }] },
    });
    expect(output.parse(reply)).toEqual(reply);
  });

  it('names few unparsed files one by one and groups many with a count', () => {
    const build = directToolOutputSchema('graphBuild');
    const reply = envelope({
      graph: 'graph',
      skippedPaths: {
        entries: [
          { path: 'notes.tpl', cause: 'unparsed' },
          { path: 'lib', cause: 'unparsed', reason: 'weird', count: 40 },
        ],
        sampled: false,
      },
    });
    expect(build.parse(reply)).toEqual(reply);
  });

  it('checks source origins in every identity projection', () => {
    const origin = sourceOrigin(0, 5);
    const node = {
      id: 'src/a.ts#run',
      kind: 'symbol',
      sourceDigest,
      sourceRange: origin.segments[0]?.sourceRange,
      sourceOrigin: origin,
    };
    for (const field of ['node', 'target', 'hops', 'candidates', 'rows']) {
      const reply = (row: object) =>
        envelope({
          graph,
          operation: 'find',
          [field]: field === 'node' || field === 'target' ? row : [row],
        });
      expect(output.safeParse(reply(node)).success, field).toBe(true);
      expect(
        output.safeParse(
          reply({ ...node, sourceOrigin: { ...origin, segments: [] } })
        ).success,
        field
      ).toBe(false);
    }
  });
});

it('accepts the shared optional parser tokens in graphBuild globs', () => {
  for (const parser of ['bash', 'php', 'kotlin', 'powershell']) {
    const query = { path: '.', parserGlobs: { [parser]: ['*.custom'] } };
    expect(graphBuild.schema.parse(query)).toMatchObject(query);
  }
  expect(
    graphBuild.schema.safeParse({
      path: '.',
      parserGlobs: { shellscript: ['*.custom'] },
    }).success
  ).toBe(false);
});
