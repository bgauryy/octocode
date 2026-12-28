import test from 'node:test';
import assert from 'node:assert/strict';
import { resolve } from 'node:path';
import { spec } from '../../dist/runtime.js';
import { connectStdio } from '../fixtures/mcp-client.mjs';
import {
  chromeCommands,
  chromeGuideTopics,
  chromeRecipeOptionNames,
} from '../../dist/engine/chrome-contract.mjs';

// What clients load on connect: trimmed of tokens that carry no information, and honest about
// what each tool accepts. The command's own schema still validates every call.
const bin = resolve(
  import.meta.dirname,
  '../../bin/octocode-browser-tools.mjs'
);
let cached;
const tools = async () => {
  if (cached) return cached;
  const client = await connectStdio({
    command: process.execPath,
    args: [bin, '--mcp'],
  });
  try {
    const { tools: listedTools } = await client.listTools();
    const result = { tools: listedTools };
    const calls = new Map();
    result.call = async (name, args) => {
      const key = `${name}:${JSON.stringify(args)}`;
      if (!calls.has(key))
        calls.set(key, await client.callTool({ name, arguments: args }));
      return calls.get(key);
    };
    for (const args of [
      { command: 'run' },
      { command: 'wait' },
      { command: 'check', recipe: 'nope' },
      { topic: 'operating', length: 500 },
      ...Object.keys(chromeRecipeOptionNames).map(recipe => ({
        command: 'check',
        recipe,
      })),
    ])
      await result.call('schema', args);
    await result.call('run', {
      plan: {
        steps: [
          { op: 'wait', ms: 15 },
          { op: 'wait', ms: 10 },
        ],
      },
    });
    cached = result;
    return result;
  } finally {
    await client.close();
  }
};
const command = name => spec.commands.find(row => row.name === name);
const shape = (surface, name) =>
  surface.tools.find(tool => tool.name === name).inputSchema;
const reply = result =>
  result.structuredContent ?? JSON.parse(result.content[0].text);

test('no advertised input schema carries $schema or the safe-integer bounds', async () => {
  const unsafe = String(Number.MAX_SAFE_INTEGER);
  const surface = await tools();
  for (const tool of surface.tools) {
    const text = JSON.stringify(tool.inputSchema);
    assert.ok(!('$schema' in tool.inputSchema), tool.name);
    assert.ok(!text.includes(unsafe), tool.name);
  }
});

test('every advertised property has a description', async () => {
  const surface = await tools();
  const missing = [];
  const walk = (node, path, defs) => {
    for (const [key, value] of Object.entries(node?.properties ?? {})) {
      const ref = value.$ref
        ? { ...defs[value.$ref.replace('#/$defs/', '')], ...value }
        : value;
      if (!ref.description) missing.push(`${path}.${key}`);
      walk(value, `${path}.${key}`, defs);
    }
    if (node?.items) walk(node.items, `${path}[]`, defs);
    for (const one of node?.anyOf ?? []) walk(one, path, defs);
  };
  for (const tool of surface.tools)
    walk(tool.inputSchema, tool.name, tool.inputSchema.$defs ?? {});
  assert.deepEqual(missing, []);
});

test('protocol advertises only the port of its connection, and tabs takes a top-level port', async () => {
  const surface = await tools();
  const connection = shape(surface, 'protocol').properties.connection;
  assert.deepEqual(Object.keys(connection.properties), ['port']);
  assert.equal(
    command('protocol').schema.safeParse({
      connection: { port: 9222, target: 't' },
    }).success,
    true
  );
  assert.equal(shape(surface, 'tabs').properties.connection, undefined);
  assert.ok('port' in shape(surface, 'tabs').properties);
  assert.ok('target' in shape(surface, 'run').properties.connection.properties);
  assert.ok(
    'target' in shape(surface, 'wait').properties.connection.properties
  );
});

test('run advertises a smaller plan; schema --command run still lists the dropped options, and a plan with them validates', async () => {
  const surface = await tools();
  const dropped = ['observe', 'traceEvents', 'commandMs', 'settleMs'];
  const advertised = shape(surface, 'run').properties.plan.properties;
  for (const key of dropped) assert.equal(advertised[key], undefined, key);
  const listing = JSON.stringify(
    reply(await surface.call('schema', { command: 'run' }))
  );
  for (const key of dropped) assert.ok(listing.includes(`"${key}"`), key);
  const step = { op: 'goto', url: 'https://example.com' };
  for (const plan of [
    { steps: [step], observe: { network: true, afterMs: 5 } },
    { steps: [step], traceEvents: true, commandMs: 5, settleMs: 0 },
  ])
    assert.equal(command('run').schema.safeParse({ plan }).success, true);
  assert.equal(
    command('run').schema.safeParse({
      plan: { steps: [step], observe: { network: 'yes' } },
    }).success,
    false
  );
});

test('MCP and CLI expose the exact same unified 15-tool registry, and schema serves both contract and guide topics', async () => {
  const surface = await tools();
  const names = surface.tools.map(tool => tool.name);
  assert.deepEqual(names, Object.keys(chromeCommands));
  assert.deepEqual(
    spec.commands.map(row => row.name),
    Object.keys(chromeCommands)
  );
  const {
    command: field,
    recipe,
    operation,
    topic,
  } = shape(surface, 'schema').properties;
  assert.deepEqual([...field.enum].sort(), [...names].sort());
  assert.deepEqual([...topic.enum].sort(), [...chromeGuideTopics].sort());
  assert.equal(recipe.enum, undefined);
  assert.equal(operation.enum, undefined);
  const guideReply = reply(
    await surface.call('schema', { topic: 'operating', length: 500 })
  );
  assert.equal(guideReply.ok, true);
  assert.match(guideReply.data.content, /^# Octocode Browser Tools/m);
  const refused = await surface.call('schema', {
    command: 'check',
    recipe: 'nope',
  });
  assert.equal(refused.isError, true);
  assert.match(JSON.stringify(refused), /page-snapshot/);
});

test('every check recipe has option guidance and an example that its own schema accepts', async () => {
  const surface = await tools();
  const enumerated = shape(surface, 'check').properties.recipe.enum;
  assert.deepEqual(
    [...enumerated].sort(),
    Object.keys(chromeRecipeOptionNames).sort()
  );
  for (const recipe of enumerated) {
    const guide = reply(
      await surface.call('schema', { command: 'check', recipe })
    ).data.checks[recipe];
    assert.ok(guide.example, recipe);
    assert.equal(
      command('check').schema.safeParse(guide.example).success,
      true,
      recipe
    );
    if (recipe === 'stealth-check' || recipe === 'affiliates-stealth-check')
      assert.equal(guide.example.connection?.stealth, true, recipe);
  }
});

test('tabs takes port as a top-level field and refuses connection', () => {
  const tabs = command('tabs').schema;
  assert.equal(tabs.safeParse({}).success, true);
  assert.equal(tabs.safeParse({ action: 'groups', port: 9222 }).success, true);
  assert.equal(
    tabs.safeParse({ action: 'list', connection: { port: 9222 } }).success,
    false
  );
});

test('wait advertises a compact schema while validating all 15 fields, and pure-timer run needs no browser', async () => {
  const surface = await tools();
  const waitProps = shape(surface, 'wait').properties;
  assert.ok('ms' in waitProps && 'selector' in waitProps && 'ref' in waitProps);
  for (const omitted of [
    'nth',
    'exact',
    'value',
    'expression',
    'idleMs',
    'frame',
  ])
    assert.equal(omitted in waitProps, false, omitted);
  const waitGuide = reply(await surface.call('schema', { command: 'wait' }))
    .data.wait;
  for (const field of [
    'nth',
    'exact',
    'value',
    'expression',
    'idleMs',
    'frame',
  ])
    assert.ok(field in waitGuide.fields, field);
  assert.equal(
    command('wait').schema.safeParse({
      expression: 'window.ready === true',
      timeoutMs: 1000,
    }).success,
    true
  );
  const pureTimer = reply(
    await surface.call('run', {
      plan: {
        steps: [
          { op: 'wait', ms: 15 },
          { op: 'wait', ms: 10 },
        ],
      },
    })
  );
  assert.equal(pureTimer.ok, true);
  assert.equal(pureTimer.flow.completedSteps, 2);
  const openSchema = command('open').schema;
  assert.equal(
    openSchema.safeParse({ browser: 'safari', headless: false }).success,
    true
  );
  assert.equal(
    openSchema.safeParse({ browser: 'safari', headless: true }).success,
    false
  );
});
