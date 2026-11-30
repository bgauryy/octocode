import test from 'node:test';
import assert from 'node:assert/strict';
import { measure } from '../../tools/measure-surface.mjs';
import { fixture, data } from './agent-fixture.mjs';
import { chromeFlagDenylist } from '../../dist/engine/chrome-contract.mjs';

// Invariants of the schema token cost clients load on connect (see README.md, Unified 15-tool surface).
const unified = await measure();
const size = name => unified.rows.find(row => row.name === name).schemaChars;

test('served tool schemas across all 15 enabled tools stay under 5,300 est. tokens', () => {
  assert.equal(unified.rows.length, 15);
  assert.ok(
    Math.ceil(unified.servedToolChars / 4) < 5300,
    String(unified.servedToolChars)
  );
  // Tool descriptions + inputSchema JSON across all 15 tools stays compact (~19.2k chars; ceiling +10%).
  const measuredUnifiedChars = 19200;
  assert.ok(unified.chars <= measuredUnifiedChars * 1.1, String(unified.chars));
});

test('flow does not embed a copy of the plan schema', () => {
  assert.ok(size('flow') <= size('run'));
});

test('the shared connection object is one compact copy, identical in every tool that takes full connection', () => {
  const sizes = unified.rows
    // protocol advertises the port alone, so its connection is smaller by design.
    .filter(
      row => row.connectionChars > 2 && !['tabs', 'protocol'].includes(row.name)
    )
    .map(row => row.connectionChars);
  assert.ok(sizes.length >= 5, 'tools that take a connection');
  assert.equal(new Set(sizes).size, 1);
  assert.ok(sizes[0] <= unified.chars * 0.05, String(sizes[0]));
  assert.ok(sizes[0] * sizes.length <= unified.chars * 0.25);
});

test('open and check advertise plain objects while the contract still validates them', () =>
  fixture(async ({ client }) => {
    const listed = await client.listTools();
    const props = name =>
      listed.tools.find(tool => tool.name === name).inputSchema.properties;
    for (const [tool, field] of [
      ['open', 'launch'],
      ['check', 'options'],
    ]) {
      const advertised = props(tool)[field];
      assert.equal(advertised.type, 'object', field);
      assert.equal(advertised.properties, undefined, field);
      assert.ok(advertised.description.split(/\s+/).length <= 25, field);
    }
    for (const key of [
      'enableFeatures',
      'disableFeatures',
      'blinkFeatures',
      'windowSize',
      'userAgent',
      'proxy',
      'chromePath',
      'chromeFlags',
    ])
      assert.equal(props('open')[key], undefined, key);
    // Every denylisted flag is still refused, by name, through MCP.
    for (const denied of chromeFlagDenylist) {
      const flag = denied.prefix ? `${denied.flag}x` : denied.flag;
      const refused = await client.callTool({
        name: 'open',
        arguments: { launch: { chromeFlags: [flag] } },
      });
      assert.equal(refused.isError, true, flag);
      assert.match(JSON.stringify(refused), new RegExp(`${flag} is refused`));
      assert.ok(JSON.stringify(refused).includes(denied.reason), flag);
    }
    const attach = await client.callTool({
      name: 'open',
      arguments: {
        attach: true,
        acknowledge: true,
        port: 9,
        launch: { windowSize: '800x600' },
      },
    });
    assert.equal(attach.isError, true);
    assert.match(
      JSON.stringify(attach),
      /attach cannot combine with windowSize/
    );
    // A recipe option is still validated per recipe, with the same messages.
    const missing = await client.callTool({
      name: 'check',
      arguments: { recipe: 'source-map', options: {} },
    });
    assert.equal(missing.isError, true);
    assert.match(
      JSON.stringify(missing),
      /source-map requires SOURCEMAP_SCRIPT/
    );
    const foreign = await client.callTool({
      name: 'check',
      arguments: { recipe: 'page-pdf', options: { SCRIPTS_MATCH: 'x' } },
    });
    assert.match(
      JSON.stringify(foreign),
      /page-pdf does not read SCRIPTS_MATCH/
    );
    // The schema tool serves the fields the advertised objects leave out.
    const open = data(
      await client.callTool({
        name: 'schema',
        arguments: { command: 'open' },
      })
    );
    assert.ok(open.data.launch.fields.chromeFlags.type);
    const recipe = data(
      await client.callTool({
        name: 'schema',
        arguments: { command: 'check', recipe: 'source-map' },
      })
    );
    const guide = recipe.data.checks['source-map'];
    assert.deepEqual(guide.required, ['SOURCEMAP_SCRIPT']);
    assert.ok(guide.fields.SOURCEMAP_SCRIPT.type);
    assert.ok(guide.example.options.SOURCEMAP_SCRIPT);
  }));
