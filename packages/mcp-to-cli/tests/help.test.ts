import { expect, it } from 'vitest';
import { z } from 'zod';
import { commandHelp, commandHelpJson, defaultOutput, rootHelp, rootHelpJson, stripAnsi } from '../src/help.js';
import { defineCli, defineCommand } from '../src/spec.js';

const instructions = 'Use the index before a command.';
const description = 'Search issues by text.';

const command = defineCommand({
  name: 'search',
  description,
  schema: z.object({
    query: z.string().describe('Search text'),
    limit: z.number().int(),
    ratio: z.number(),
    state: z.enum(['open', 'closed']),
    active: z.boolean(),
    labels: z.array(z.string()),
    counts: z.array(z.number().int()),
    scores: z.array(z.number()),
    bits: z.array(z.boolean()),
    payload: z.object({ id: z.string() }),
    force: z.boolean().default(false).describe('Force'),
    note: z.string().optional(),
  }),
  run: input => input,
});

const spec = defineCli({ name: 'issues', instructions, commands: [command] });

it('prints instructions once in the default output and root help', () => {
  const bare = defaultOutput(spec);
  const root = rootHelp(spec);
  expect(bare.split(instructions)).toHaveLength(2);
  expect(root.split(instructions)).toHaveLength(2);
  expect(bare).toContain('USAGE');
  expect(bare).toContain('issues <command> [flags]');
  expect(bare).toContain('COMMANDS');
  expect(bare).toContain('search:  Search issues by text.');
  expect(bare).not.toContain('\nFLAGS\n');
  expect(root).toContain('FLAGS');
  expect(root).toContain('-h, --help');
  expect(root).toContain('--version');
  expect(root).toContain('LEARN MORE');
  expect(root).toContain('issues <command> [flags]');
  expect(rootHelpJson(spec)).toEqual({
    instructions,
    commands: [{ name: 'search', description }],
  });
});

it('starts command help with the description and omits instructions', () => {
  const help = commandHelp(spec, command);
  expect(help.startsWith(description)).toBe(true);
  expect(help).not.toContain(instructions);
  expect(help).not.toContain('\nNOTES\n');
});

it('lists every flag with its type, enum, default and required marker', () => {
  const help = commandHelp(spec, command);
  expect(help).toContain('issues search --query <string> --limit <integer>');
  expect(help).toContain('[--force]');
  expect(help).toContain('[--note <string>]');
  expect(help).toContain('FLAGS');
  expect(help).toContain('--query string');
  expect(help).toContain('Search text (required)');
  expect(help).toContain('--limit int');
  expect(help).toContain('--labels strings');
  expect(help).toContain('--counts ints');
  expect(help).toContain('--scores numbers');
  expect(help).toContain('--bits bools');
  expect(help).toContain('--state string');
  expect(help).toContain('{open|closed}');
  expect(help).toContain('--force');
  expect(help).toContain('Force (default false)');
  expect(help).toContain('--payload json');
  expect(help).toContain('id string');
  expect(help).toContain('(required)');
});

it('builds an example value for every array and object flag kind', () => {
  const help = commandHelp(spec, command);
  expect(help).toContain('EXAMPLES');
  expect(help).toContain('--counts 1');
  expect(help).toContain('--scores 1.5');
  expect(help).toContain('--bits true');
  expect(help).toContain(`--payload '{"id":"value"}'`);
});

it('shows "(none)" flags and the OUTPUT section for a command without inputs', () => {
  const empty = defineCommand({
    name: 'doctor',
    description: 'Check.',
    schema: z.object({}),
    outputSchema: { type: 'object', properties: {} },
    run: () => 'ok',
  });
  const emptyHelp = commandHelp(spec, empty);
  expect(emptyHelp).toContain('FLAGS');
  expect(emptyHelp).toContain('(none)');
  expect(emptyHelp).toContain('OUTPUT');
});

it('shows the title beside the description and lists annotation hints', () => {
  const weather = defineCommand({
    name: 'get_weather',
    title: 'Weather Information Provider',
    description: 'Get current weather information for a location',
    inputSchema: { type: 'object', properties: {}, additionalProperties: false },
    outputSchema: { type: 'string' },
    annotations: { readOnlyHint: true, openWorldHint: true },
    run: () => 'ok',
  });
  const weatherHelp = commandHelp(spec, weather);
  expect(weatherHelp.startsWith('Get current weather information for a location')).toBe(true);
  expect(weatherHelp).toContain('Weather Information Provider');
  expect(weatherHelp).toContain('OUTPUT\n      string');
  expect(weatherHelp).toContain('HINTS\n  read-only\n  open-world');
  expect(defaultOutput(defineCli({ name: 'issues', instructions, commands: [weather] }))).toContain(
    'get_weather:  Weather Information Provider — Get current weather information for a location',
  );
  expect(commandHelpJson(spec, weather)).toMatchObject({
    name: 'get_weather',
    title: 'Weather Information Provider',
    inputSchema: weather.inputSchema,
    outputSchema: { type: 'string' },
    annotations: { readOnlyHint: true, openWorldHint: true },
  });
});

it('indexes only the first sentence of a description and keeps the full text in command help', () => {
  const long = defineCommand({
    name: 'local',
    title: 'Local search',
    description: 'Find text in a file. Then read the hit.',
    schema: z.object({}),
    run: () => 'ok',
  });
  const longSpec = defineCli({ name: 'issues', instructions, commands: [long] });
  expect(defaultOutput(longSpec)).toContain('local:  Local search — Find text in a file.');
  expect(defaultOutput(longSpec)).not.toContain('Then read the hit.');
  expect(commandHelp(longSpec, long).startsWith('Find text in a file. Then read the hit.')).toBe(true);
});

it('renders nested output object fields with their required marker', () => {
  const nestedOut = defineCommand({
    name: 'place',
    description: 'Place',
    inputSchema: { type: 'object', properties: {} },
    outputSchema: {
      type: 'object',
      properties: {
        place: { type: 'object', required: ['id'], properties: { id: { type: 'string' } } },
      },
    },
    run: () => 'ok',
  });
  const placeHelp = commandHelp(spec, nestedOut);
  expect(placeHelp).toContain('place json');
  expect(placeHelp).toContain('id string');
  expect(placeHelp).toContain('(required)');
});

it('returns the same flags from --help --json', () => {
  const json = commandHelpJson(spec, command);
  expect(json.description).toBe(description);
  expect(json.flags).toBe(command.flags);
  expect(json.usage).toContain('--query <string>');
  expect(json.inputSchema).toBe(json.schema);
  expect(Object.keys(json.schema.properties ?? {}).toSorted()).toEqual(command.flags.map(flag => flag.property).toSorted());
});

it('strips ANSI from rendered help and keeps it in the JSON description', () => {
  expect(stripAnsi('\u001b[31mred\u001b[0m')).toBe('red');
  const colored = defineCommand({
    name: 'paint',
    description: '\u001b[31mPaint\u001b[0m',
    schema: z.object({}),
    run: () => 'ok',
  });
  const coloredSpec = defineCli({
    name: 'issues',
    instructions: '\u001b[32mUse the index\u001b[0m',
    commands: [colored],
  });
  expect(defaultOutput(coloredSpec)).toContain('Use the index');
  expect(defaultOutput(coloredSpec)).not.toContain('\u001b');
  expect(rootHelp(coloredSpec)).not.toContain('\u001b');
  expect(commandHelp(coloredSpec, colored).startsWith('Paint')).toBe(true);
  expect(commandHelp(coloredSpec, colored)).not.toContain('\u001b');
  expect(commandHelpJson(coloredSpec, colored).description).toBe('\u001b[31mPaint\u001b[0m');
});

it('documents a Zod field JSON Schema cannot express as the partial JSON flag it reads', () => {
  const when = defineCommand({
    name: 'when',
    description: 'Schedule at a time.',
    schema: z.object({ at: z.date().describe('Start time'), label: z.string() }),
    run: input => input,
  });
  const dated = defineCli({ name: 'cal', instructions, commands: [when] });
  const help = stripAnsi(commandHelp(dated, when));
  for (const flag of when.flags) expect(help).toContain(`--${flag.name}`);
  expect(commandHelpJson(dated, when).flags.map(flag => flag.name)).toEqual(when.flags.map(flag => flag.name));
});

it('uses routing prose for discovery and preserves the source in JSON', () => {
  const routing = '<when>Find e.g. a module. Read the source next.</when>\nUse the exact name.';
  const find = defineCommand({ name: 'find', description: routing, schema: z.object({}), run: () => '' });
  const cli = defineCli({ name: 'code', instructions: '', commands: [find] });
  expect(defaultOutput(cli)).toContain('find:  Find e.g. a module.');
  expect(defaultOutput(cli)).not.toContain('Read the source');
  expect(commandHelp(cli, find)).toContain('Find e.g. a module. Read the source next.\nUse the exact name.');
  expect(commandHelpJson(cli, find).description).toBe(routing);
});

it('shows the Zod output shape, including required defaults, without CLI switches', () => {
  const outputSchema = z.object({
    rows: z.array(z.object({ score: z.number().min(0).max(1).describe('Confidence') })),
    cached: z.boolean().default(false),
  });
  const find = defineCommand({ name: 'find', description, schema: z.object({}), outputSchema, run: () => ({ rows: [] }) });
  const help = commandHelp(spec, find);
  expect(commandHelpJson(spec, find).outputSchema).toEqual(z.toJSONSchema(outputSchema));
  expect(help).toContain('score number');
  expect(help).toContain('Confidence');
  expect(help).toContain('0..1');
  expect(help).toMatch(/cached boolean\s+\(required\) \(default false\)/);
  expect(help).not.toContain('repeat or JSON array');
});

it('prints validated inputs before flags, never transformed values or implicit defaults', () => {
  const find = defineCommand({
    name: 'find', description, schema: z.object({
      term: z.string().meta({ examples: ['--help'] }).transform(s => s.length),
      limit: z.int().min(1).max(12).default(5),
    }), run: input => input,
  });
  const help = commandHelp(spec, find);
  expect(help).toContain('$ issues find --term=--help\n');
  expect(help.indexOf('EXAMPLES')).toBeLessThan(help.indexOf('FLAGS'));
  expect(help).toContain('1..12');
});

it('uses schema prose when a tool has no description, and retains intersection fields', () => {
  const lookup = defineCommand({
    name: 'lookup', description: '', schema: z.object({}).describe('Read a record.'),
    outputSchema: z.intersection(z.object({ name: z.string() }), z.object({ age: z.int() })),
    run: () => ({ name: 'Pat', age: 26 }),
  });
  const help = commandHelp(spec, lookup);
  expect(help.startsWith('Read a record.')).toBe(true);
  expect(help).toContain('name string');
  expect(help).toContain('age int');
  expect(commandHelpJson(spec, lookup).description).toBe('');
});

it('wraps long human usage between flags and keeps JSON usage on one line', () => {
  const usage = commandHelp(spec, command).split('USAGE\n')[1]?.split('\n\n')[0];
  expect(usage?.split('\n').every(line => line.length <= 88)).toBe(true);
  expect(usage?.replace(/\s+/g, ' ').trim()).toBe(commandHelpJson(spec, command).usage);
});

it('turns explicit description examples into validated flags and leaves other prose alone', () => {
  const commandFor = (example: string) => defineCommand({
    name: 'find', description: `Find code.\nExample: ${example}\nRead the hit.`,
    inputSchema: {
      type: 'object', properties: { queries: { type: 'array', items: { type: 'object' } } },
      required: ['queries'], additionalProperties: false,
    }, run: input => input,
  });
  const payload = '{"queries":[{"path":"src"}]}';
  const find = commandFor(payload);
  const help = commandHelp(spec, find);
  expect(help).toContain(`$ issues find --queries '[{"path":"src"}]'`);
  expect(help).toContain('Find code.\nRead the hit.');
  expect(commandHelpJson(spec, find).description).toContain(payload);
  for (const text of ['see docs', '{"queries":false}', '{"queries":[],"other":1}']) {
    expect(commandHelp(spec, commandFor(text))).toContain(`Example: ${text}`);
  }
});

it('uses a real command in root examples and omits examples for an empty catalog', () => {
  expect(rootHelp(spec)).toContain('$ issues search --help');
  expect(rootHelp({ ...spec, commands: [] })).not.toContain('EXAMPLES');
});

it('quotes each launcher word independently without changing the protocol name', () => {
  const cli = defineCli({ ...spec, invocation: ['node', 'path to/cli.js'] });
  expect(cli.name).toBe('issues');
  expect(rootHelp(cli)).toContain('$ node "path to/cli.js" search --help');
  expect(commandHelp(cli, command)).toContain('$ node "path to/cli.js" search --query');
  expect(commandHelpJson(cli, command).usage).toMatch(/^node "path to\/cli.js" search /);
});
