import { readFileSync } from 'node:fs';
import Ajv2020 from 'ajv/dist/2020.js';
import { describe, expect, it } from 'vitest';
import { MCP_INSTRUCTION_PARTS, MCP_INSTRUCTIONS, MCP_TOOL_INSTRUCTIONS, mcpInstructions, RESEARCH_ROUTING, researchToolRouting } from '../src/contracts/mcp.ts';
import {
  DIRECT_TOOL_DEFINITIONS,
  getPublicToolCatalog,
  operationRows,
  publishedInputSchema,
  publishedRowSchema,
  TOOL_NAMES,
  toolVariants,
} from '../src/contracts/schema.ts';
import { at, list, presentation, strings, tool, tools, type Json } from './cli-presentation-fixture.ts';
import { toolPackage } from '../src/contracts/tool-package.ts';

const ajv = new Ajv2020({ strict: false, validateFormats: false });

function commands(help: string): Array<{ name: string; input: unknown }> {
  return [...help.matchAll(/^ {2}(octocode-(?:mcp|graph)) (\w+) ('(?:[^']|'\\'')*')/gm)].map(([, cli, name = '', quoted = '']) => {
    expect(cli).toBe(toolPackage(name));
    return { name, input: JSON.parse(quoted.slice(1, -1).replaceAll("'\\''", "'")) };
  });
}

describe('canonical CLI and MCP discovery', () => {
  it('preserves the complete core catalog, instructions and fingerprint', () => {
    expect(presentation.instructions).toEqual(MCP_INSTRUCTION_PARTS);
    expect(presentation.researchRouting).toEqual(RESEARCH_ROUTING);
    const { lead, routes: hints } = RESEARCH_ROUTING;
    expect(`${lead} ${hints.map(route => route.text).join(', ')}.`).toBe(researchToolRouting(DIRECT_TOOL_DEFINITIONS));
    expect(hints.map(route => route.name).sort()).toEqual(DIRECT_TOOL_DEFINITIONS.map(entry => entry.name).sort());
    const parts = at(presentation, 'instructions');
    const tips = (Array.isArray(parts.tips) ? parts.tips : []) as Array<{ text: string }>;
    const routes = (Array.isArray(parts.routes) ? parts.routes : []) as Array<{ needs: string[]; text: string }>;
    const everyTool = DIRECT_TOOL_DEFINITIONS.map(entry => entry.name);
    expect(`${String(parts.head)}${tips.map(tip => tip.text).join('')}${String(parts.routeHeading)}${routes.map(route => route.text).join('')}${String(parts.body)}`).toBe(MCP_INSTRUCTIONS);
    expect(mcpInstructions(everyTool).startsWith(MCP_INSTRUCTIONS)).toBe(true);
    expect(presentation.fingerprint).toBe(getPublicToolCatalog().fingerprint);
    expect(tools.map(entry => entry.name)).toEqual(DIRECT_TOOL_DEFINITIONS.map(entry => entry.name));
    for (const definition of DIRECT_TOOL_DEFINITIONS) {
      expect(tool(definition.name).title).toBe(definition.title);
      // A tool's block travels once, in the instruction parts.
      expect(tool(definition.name)).not.toHaveProperty('instructions');
    }
    for (const block of MCP_INSTRUCTION_PARTS.blocks) {
      expect(block.text).toBe(MCP_TOOL_INSTRUCTIONS[block.tool]);
    }
  });

  it('publishes the full request on demand and the compact request in tools/list', () => {
    for (const definition of DIRECT_TOOL_DEFINITIONS) {
      const entry = tool(definition.name);
      // lean-mcp-schemas.test.ts holds this to core's schema.
      const listed = at(entry, 'mcp', 'inputSchema');
      const full = at(entry, 'views', 'query', 'inputSchema');
      expect(full).toEqual(publishedInputSchema(definition, undefined, 'full'));
      const validateFull = ajv.compile(full);
      const validate = ajv.compile(listed);
      const validateRow = ajv.compile(at(entry, 'views', 'query', 'querySchema'));
      for (const variant of toolVariants(definition)) {
        if (!variant.example) throw new Error(`Missing example for ${definition.name}`);
        const input = { queries: [variant.example] };
        expect(validate(input), JSON.stringify(validate.errors)).toBe(true);
        expect(validateFull(input), JSON.stringify(validateFull.errors)).toBe(true);
        // The listing is open: admission refuses an unknown field, and the CLI's row view states it.
        for (const rejected of [variant.example, { ...input, responseLength: 1000 }, { queries: [{ ...variant.example, extras: ['hints'] }] }])
          expect(definition.inputSchema.safeParse(rejected).success, JSON.stringify(rejected)).toBe(false);
        expect(validateRow({ ...variant.example, extras: ['hints'] }), definition.name).toBe(false);
      }
      expect(validate({ cursor: 'returned-token' })).toBe(true);
    }
  });

  // A package whose bin is one path (string shorthand or normalized single-key object) installs that one command.
  it('names each tool by the command its package installs', () => {
    const command = (dir: string): string => {
      const { name, bin } = JSON.parse(readFileSync(new URL(`../../${dir}/package.json`, import.meta.url), 'utf8'));
      if (typeof bin === 'string') {
        return String(name).replace(/^@[^/]+\//, '');
      }
      expect(typeof bin === 'object' && bin !== null && !Array.isArray(bin), dir).toBe(true);
      const keys = Object.keys(bin as Record<string, string>);
      expect(keys.length, dir).toBe(1);
      return keys[0]!;
    };
    expect(toolPackage(TOOL_NAMES.LOCAL_SEARCH)).toBe(command('octocode-mcp'));
    expect(toolPackage('graphQuery')).toBe(command('octocode-graph'));
    expect(toolPackage('graphBuild')).toBe(command('octocode-graph'));
  });

  it('makes every help example an executable canonical JSON request', () => {
    for (const definition of DIRECT_TOOL_DEFINITIONS) {
      const entry = tool(definition.name);
      const validate = ajv.compile(at(entry, 'mcp', 'inputSchema'));
      const examples = commands(String(entry.help));
      expect(examples.length, definition.name).toBeGreaterThan(0);
      for (const example of examples) {
        expect(example.name).toBe(definition.name);
        expect(validate(example.input), JSON.stringify(validate.errors)).toBe(true);
      }
      expect(entry).not.toHaveProperty('cli');
    }
  });

  it('keeps every operation discoverable with its own admission constraints', () => {
    for (const definition of DIRECT_TOOL_DEFINITIONS) {
      const views = at(tool(definition.name), 'selections');
      const rows = operationRows(definition);
      expect(Object.keys(views).filter(key => !key.includes(',')).sort()).toEqual(Object.keys(rows).map(operation => `operation=${operation}`).sort());
      for (const [operation, row] of Object.entries(rows)) {
        const validate = ajv.compile(at(views, `operation=${operation}`, 'querySchema'));
        for (const variant of toolVariants(definition).filter(form => form.operations.includes(operation))) {
          const query = { ...variant.example, operation };
          expect(validate(query), JSON.stringify(validate.errors)).toBe(row.safeParse(query).success);
          expect(validate({ ...query, unknownField: true })).toBe(false);
        }
      }
    }
  });

  it('narrows an operation again by the second field that tells its forms apart', () => {
    const second = tools.flatMap(entry =>
      Object.keys(at(entry, 'selections'))
        .filter(key => key.includes(','))
        .map(key => ({ name: String(entry.name), key, pairs: key.split(',').map(pair => pair.split('=')) }))
    );
    expect(second.map(({ name, key }) => `${name} ${key}`)).toEqual(
      expect.arrayContaining(['structureSearch operation=match,view=content', 'artifactSearch operation=resolve,ecosystem=npm'])
    );
    for (const { name, key, pairs } of second) {
      const definition = DIRECT_TOOL_DEFINITIONS.find(entry => entry.name === name);
      if (!definition) throw new Error(`No tool: ${name}`);
      const [[, operation = ''] = [], [field = '', value = ''] = []] = pairs;
      const views = at(tool(name), 'selections');
      const narrowed = at(views, key, 'querySchema');
      // The narrowed view fixes both values and is never larger than the operation's own view.
      expect(at(narrowed, 'properties', field).enum, `${name} ${key}`).toEqual([value]);
      expect(JSON.stringify(narrowed).length, `${name} ${key}`).toBeLessThanOrEqual(
        JSON.stringify(at(views, `operation=${operation}`, 'querySchema')).length
      );
      const validate = ajv.compile(narrowed);
      const row = operationRows(definition)[operation];
      for (const variant of toolVariants(definition).filter(form => form.operations.includes(operation))) {
        const query: Record<string, unknown> = { ...variant.example, operation };
        if (query[field] === undefined) continue;
        expect(validate(query), `${name} ${key}: ${JSON.stringify(query)}`).toBe(
          query[field] === value && row?.safeParse(query).success === true
        );
      }
    }
  });

  // graphQuery deps/dependents/callers take an optional view that selects
  // the grouped form; help listed "operation, target, view" with no mark, so
  // view read as required. Every form's required list stays a help line
  // (native's tool_flags guard reads it); a sub-form says what selects it.
  it('labels a sub-form by the optional field that selects it, keeping every form\'s required line', () => {
    for (const definition of DIRECT_TOOL_DEFINITIONS) {
      const help = String(tool(definition.name).help);
      const block = help.split('\n\n').find(text => text.startsWith('Required fields, by '));
      const variants = toolVariants(definition);
      for (const variant of variants) {
        const listed = variant.requires.join(', ');
        if (listed && variants.length > 1)
          expect(
            help.split('\n').some(line => line.trimEnd().endsWith(listed)),
            `${definition.name}: ${listed}`
          ).toBe(true);
      }
      if (!block) continue;
      const rows = block
        .split('\n')
        .slice(1)
        .map(row => row.trim().split(/\s{2,}/))
        .map(([label = '', requires = '']) => ({
          label,
          operations: label.replace(/ \(with [^)]*\)$/, '').split(', '),
          requires: requires.split(', ').filter(Boolean),
        }));
      for (const row of rows)
        for (const other of rows) {
          if (other === row || other.label.includes('(with ')) continue;
          const sameOperations = row.operations.every(operation => other.operations.includes(operation));
          const fewer =
            other.requires.length < row.requires.length &&
            other.requires.every(field => row.requires.includes(field));
          if (sameOperations && fewer)
            expect(row.label, definition.name).toMatch(/ \(with [^)]+\)$/);
        }
    }
  });

  // localFetch, localSearch and ghGetFileContent take no operation: their
  // forms are views and field sets, so a heading "by operation" named a
  // field the tool does not have.
  it('heads the required fields by operation only when every form is one', () => {
    for (const definition of DIRECT_TOOL_DEFINITIONS) {
      const variants = toolVariants(definition);
      const block = String(tool(definition.name).help)
        .split('\n\n')
        .find(text => text.startsWith('Required fields, by '));
      if (!block) continue;
      expect(block.startsWith('Required fields, by operation:'), definition.name).toBe(
        variants.every(variant => variant.operations.length > 0)
      );
    }
  });

  it('states how many queries one call takes, as admission bounds it', () => {
    for (const definition of DIRECT_TOOL_DEFINITIONS) {
      const example = toolVariants(definition)[0]?.example;
      const admits = (rows: number) => definition.inputSchema.safeParse({ queries: Array(rows).fill(example) }).success;
      const max = Array.from({ length: 20 }, (_, index) => index + 1).findLast(admits);
      const stated = String(tool(definition.name).help).match(/^(?:One query|Up to (\d+) queries) per call\.$/m);
      expect(stated, definition.name).not.toBeNull();
      expect(stated?.[1] === undefined ? 1 : Number(stated[1]), definition.name).toBe(max);
    }
  });

  it('shows testCode in a help example of every tool that takes it', () => {
    for (const definition of DIRECT_TOOL_DEFINITIONS) {
      if (!JSON.stringify(publishedRowSchema(definition)).includes('"testCode"')) continue;
      const examples = commands(String(tool(definition.name).help));
      expect(
        examples.some(({ input }) => JSON.stringify(input).includes('"testCode"')),
        definition.name
      ).toBe(true);
    }
  });

  it('lists each required-fields form of a tool once, however many examples share it', () => {
    for (const definition of DIRECT_TOOL_DEFINITIONS) {
      const blocks = String(tool(definition.name).help).split('\n\n');
      const block = blocks.find(text => text.startsWith('Required fields, by '));
      if (!block) continue;
      const rows = block.split('\n').slice(1);
      expect(new Set(rows).size, `${definition.name}: ${rows.join(' | ')}`).toBe(rows.length);
    }
  });
});

// Each text by the channel that prints it (native `schema/text.rs`,
// `mcp_server/resources.rs`): an MCP agent reads `tools/list` and resources,
// a CLI agent runs commands. A reference names a read its own channel serves,
// and an operation's own view never sends its reader back to itself.
describe('references to further reads', () => {
  const URI = /octocode:\/\/[^\s"'`)]*[^\s"'`).,;]/g;
  const resources = readFileSync(
    new URL('../../octocode-native/crates/cli/src/cli/mcp_server/resources.rs', import.meta.url),
    'utf8'
  );
  const literal = (name: string): string => {
    const value = new RegExp(`const ${name}: &str = "([^"]+)";`).exec(resources)?.[1];
    if (!value) throw new Error(`resources.rs declares no ${name}`);
    return value;
  };
  const INPUT_VIEW = literal('INPUT_VIEW');
  const OUTPUT_VIEW = literal('OUTPUT_VIEW');
  const operationViews = new Set(
    [...(/fn has_operation_view\(tool: &str\) -> bool \{([^}]*)\}/.exec(resources)?.[1] ?? '').matchAll(/"(\w+)"/g)].map(
      match => match[1]!
    )
  );
  const references = new Set(
    [...resources.matchAll(/"(octocode:\/\/research\/[^"]+)"/g)].map(match => match[1]!)
  );
  const mcpServed = (name: string): boolean => toolPackage(name) === 'octocode-mcp';
  const texts = (value: unknown): string[] =>
    typeof value === 'string'
      ? [value]
      : Array.isArray(value)
        ? value.flatMap(texts)
        : value && typeof value === 'object'
          ? Object.values(value).flatMap(texts)
          : [];
  const selectionTexts = (entry: Json): string[] =>
    Object.values(at(entry, 'selections')).flatMap(view => texts((view as Json).description));

  /** What only the CLI prints, and what both channels print (instructions, output fields, operation views). */
  const cliTexts = (): Array<[string, string]> => [
    ['cliNotes', String(at(presentation, 'agentText').cliNotes)],
    ...texts(presentation.instructions).map(text => ['instructions', text] as [string, string]),
    ...tools.flatMap(entry => {
      const name = String(entry.name);
      return [
        ...texts(at(entry, 'views', 'query').description),
        ...texts(at(entry, 'views', 'variants').description),
        String(entry.help),
        ...texts(entry.output),
        ...selectionTexts(entry),
        // A CLI-only tool's listing is served by no MCP host.
        ...(mcpServed(name) ? [] : texts(at(entry, 'mcp').description)),
      ].map(text => [name, text] as [string, string]);
    }),
  ];

  it('names no MCP resource in a text the CLI prints', () => {
    const named = cliTexts().flatMap(([where, text]) => [...text.matchAll(URI)].map(([uri]) => `${where}: ${uri}`));
    expect(named).toEqual([]);
  });

  it('names only resources the MCP server serves in what an MCP host lists', () => {
    const served = (uri: string): boolean => {
      if (references.has(uri)) return true;
      if (uri.startsWith(OUTPUT_VIEW)) return mcpServed(uri.slice(OUTPUT_VIEW.length));
      if (!uri.startsWith(INPUT_VIEW)) return false;
      const [name = '', operation = ''] = uri.slice(INPUT_VIEW.length).split('/');
      return (
        operationViews.has(name) &&
        (operation === '{operation}' || strings(tool(name).variantNames).includes(operation))
      );
    };
    const listed = [
      ...Object.values(at(presentation, 'agentText', 'resources')).flatMap(texts),
      ...tools.filter(entry => mcpServed(String(entry.name))).flatMap(entry => texts(at(entry, 'mcp').description)),
    ];
    const uris = listed.flatMap(text => [...text.matchAll(URI)].map(([uri]) => uri));
    // structureSearch's description names its operation views: the check reads a real reference.
    expect(uris).toContain(`${INPUT_VIEW}structureSearch/{operation}`);
    expect(uris.filter(uri => !served(uri))).toEqual([]);
  });

  it('sends a CLI reader to the command that prints the view the MCP text names, changing nothing else', () => {
    // Back from each command to the URI it stands for: core's sentence, unchanged.
    const asUri = (text: string): string =>
      text
        .replace(/\b(octocode-(?:mcp|graph)) schema (\w+) --select operation=(<operation>|\w+)/g, (_, cli, name, operation) => {
          expect(cli).toBe(toolPackage(name));
          return `${INPUT_VIEW}${name}/${operation === '<operation>' ? '{operation}' : operation}`;
        })
        .replace(/\b(octocode-(?:mcp|graph)) schema (\w+) --view output/g, (_, cli, name) => {
          expect(cli).toBe(toolPackage(name));
          return `${OUTPUT_VIEW}${name}`;
        });
    let translated = 0;
    for (const definition of DIRECT_TOOL_DEFINITIONS) {
      const entry = tool(definition.name);
      for (const description of [at(entry, 'views', 'query').description, at(entry, 'views', 'variants').description]) {
        expect(asUri(String(description)), definition.name).toBe(definition.description);
        if (description !== definition.description) translated += 1;
      }
      if (mcpServed(definition.name)) expect(at(entry, 'mcp').description).toBe(definition.description);
    }
    expect(translated).toBeGreaterThan(0);
  });

  it('never names an operation view inside that view, and drops nothing else', () => {
    let dropped = 0;
    for (const definition of DIRECT_TOOL_DEFINITIONS) {
      const entry = tool(definition.name);
      for (const [key, view] of Object.entries(at(entry, 'selections'))) {
        const description = String((view as Json).description);
        expect(description, `${definition.name} ${key}`).not.toContain(`${INPUT_VIEW}${definition.name}/`);
        expect(description, `${definition.name} ${key}`).not.toContain(`schema ${definition.name} --select`);
        // What is left is core's text, but for the line that named the view: that line lost words, no more.
        const before = definition.description.split('\n');
        const after = description.split('\n');
        expect(after.length, `${definition.name} ${key}`).toBe(before.length);
        before.forEach((line, index) => {
          const kept = after[index]!;
          if (kept === line) return;
          expect(line, `${definition.name} ${key}`).toContain(`${INPUT_VIEW}${definition.name}/`);
          let from = 0;
          for (const word of kept.split(' ').filter(Boolean)) {
            from = line.indexOf(word, from);
            expect(from, `${definition.name} ${key}: ${word}`).toBeGreaterThanOrEqual(0);
            from += word.length;
          }
        });
        if (description !== definition.description) dropped += 1;
        // A host drops each gated clause from every text it prints: each still stands whole here.
        for (const clause of list(at(entry, 'mcp').gatedClauses))
          if (definition.description.includes(String(clause.text)))
            expect(description, `${definition.name} ${key}`).toContain(String(clause.text));
      }
      for (const clause of list(at(entry, 'mcp').gatedClauses))
        for (const description of [at(entry, 'views', 'query').description, at(entry, 'views', 'variants').description])
          expect(String(description), definition.name).toContain(String(clause.text));
    }
    expect(dropped).toBeGreaterThan(0);
  });
});

it('embeds plain summaries, one quick example and typed fields from the public schemas', () => {
  for (const entry of tools) {
    expect(entry.summary).toBeTruthy();
    expect(String(entry.summary)).not.toContain('<when>');
    const definition = DIRECT_TOOL_DEFINITIONS.find(item => item.name === entry.name)!;
    const quick = commands(String(entry.shortHelp));
    expect(quick).toHaveLength(1);
    expect(definition.inputSchema.safeParse(quick[0]?.input).success).toBe(true);
    const example = /^Example: (.+)$/m.exec(definition.description)?.[1];
    if (example) expect(quick[0]?.input).toEqual(JSON.parse(example));
    expect(String(entry.help)).toContain('results[].data');
    expect(String(entry.help)).toContain('Query fields');
  }
  expect(tool('localSearch').help).toContain('rgCommand: string');
  expect(tool('localSearch').help).toContain('matchCount: int');
  expect(tool('localSearch').help).toContain('files: ');
});
