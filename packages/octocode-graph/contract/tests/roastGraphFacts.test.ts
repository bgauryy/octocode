import { describe, expect, it } from 'vitest';
import { z } from 'zod';
import { directToolOutputSchema } from '@octocodeai/octocode-core/schema';
import { publishedInputSchema } from '@octocodeai/octocode-core/schema';
import { rowNote, tool as definition } from './support.ts';

const served = (name: string) => {
  const tool = definition(name);
  return {
    tool,
    schema: JSON.stringify(publishedInputSchema(tool)),
  };
};

/** The merged `operation` note and every other served text of graphQuery. */
function operationNote(): string {
  const { schema } = served('graphQuery');
  const parsed = JSON.parse(schema);
  const found: string[] = [];
  const walk = (node: unknown): void => {
    if (!node || typeof node !== 'object') return;
    const record = node as Record<string, unknown>;
    const operation = record.operation as { description?: unknown } | undefined;
    if (typeof operation?.description === 'string' && operation.description)
      found.push(operation.description);
    for (const value of Object.values(record)) walk(value);
  };
  walk(parsed);
  return found.join('\n');
}

describe('graphQuery text defines what it names', () => {
  const operations = [
    'deps',
    'dependents',
    'callers',
    'callees',
    'walk',
    'path',
    'cycles',
    'hubs',
    'witnesses',
    'unresolved',
    'issues',
    'impact',
  ];

  it('gives every operation a definition in the operation note', () => {
    const note = `${operationNote()}\n${served('graphQuery').tool.description}`;
    expect(operationNote().length).toBeGreaterThan(0);
    for (const op of operations)
      expect(note, op).toMatch(new RegExp(`(^|[ /(.;])${op}[:/ ,)]`));
  });

  it('defines traversals where the word appears', () => {
    const { schema } = served('graphQuery');
    if (/traversals/.test(schema))
      expect(schema).toMatch(/deps[^"]*callers[^"]*walk[^"]*\(traversals/);
  });

  // The score formula is read with an issues answer, so the output reference
  // states it beside summary.method; the description only names the ranking.
  it('states the issues score formula in the output reference, not the description', () => {
    const { tool } = served('graphQuery');
    expect(tool.description).toMatch(/issues: ranked hypotheses/);
    expect(tool.description).not.toMatch(/PageRank/);
    const output = JSON.stringify(
      z.toJSONSchema(directToolOutputSchema('graphQuery'), {
        io: 'output',
        unrepresentable: 'any',
      })
    );
    expect(output).toMatch(
      /score = severity × confidence × \(0\.5 \+ 0\.5 × rank\)/
    );
    expect(output).toMatch(/rank is the highest PageRank percentile/);
    expect(output).not.toMatch(/0\.5 \+ 0\.5 × impact/);
  });

  it('states the verify rule once', () => {
    const { tool } = served('graphQuery');
    expect(tool.description.match(/lspSearch references/g)?.length).toBe(1);
    expect(tool.description).toMatch(
      /Edges are syntax evidence: confirm with octocode-mcp lspSearch references/
    );
  });

  it("defines minTier's tier", () => {
    // minTier is unlisted: its note stays in the tool's schema.
    const note = rowNote('graphQuery', 'minTier');
    expect(note).toMatch(/Lowest dead-code evidence tier listed/);
    expect(note).not.toMatch(/neighbours/);
  });
});

describe('graphBuild text', () => {
  it('gives keep a unit and scope a definition', () => {
    const { tool } = served('graphBuild');
    // keep is unlisted: its unit stays in the tool's schema.
    expect(rowNote('graphBuild', 'keep')).toMatch(/Snapshots kept per scope/);
    expect(tool.description).not.toMatch(/both sides/);
    expect(tool.description).toContain('octocode-mcp lspSearch');
    expect(tool.description).toMatch(
      /To graph a clone, set OCTOCODE_GRAPH_HOME \(MCP\/CLI env or home \.env\)/
    );
  });
});
