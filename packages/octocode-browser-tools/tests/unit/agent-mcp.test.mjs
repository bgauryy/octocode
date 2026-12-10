import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, renameSync, writeFileSync, existsSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import { runCli, spec } from '../../dist/runtime.js';
import { connectStdio, cliFromMcp } from '../fixtures/mcp-client.mjs';
import { chromeCommands } from '../../dist/engine/chrome-contract.mjs';
import { fixture, data, typedCli } from './agent-fixture.mjs';

const bin = resolve(
  import.meta.dirname,
  '../../bin/octocode-browser-tools.mjs'
);
const listNames = async args => {
  const client = await connectStdio({
    command: process.execPath,
    args: [bin, ...args],
  });
  try {
    return { client, tools: (await client.listTools()).tools };
  } catch (error) {
    await client.close();
    throw error;
  }
};
test('MCP surface exposes all 15 unified tools with zero presets, matching /cli spec 1:1', async () => {
  const surface = await listNames([]);
  try {
    assert.deepEqual(
      surface.tools.map(tool => tool.name),
      spec.commands.map(command => command.name)
    );
    assert.deepEqual(
      surface.tools.map(tool => tool.name),
      Object.keys(chromeCommands)
    );
    assert.match(
      surface.client.getInstructions(),
      /plans stop at the first failing step/
    );
    assert(!surface.tools.some(tool => tool.name === 'snapshot'));
    const command = surface.tools.find(tool => tool.name === 'cdp');
    assert(command.inputSchema.properties.method);
    assert(command.inputSchema.properties.connection);
    assert.equal(command.annotations.readOnlyHint, false);
  } finally {
    await surface.client.close();
  }
});
test('legacy --preset and --tools flags are refused with unified MCP usage text', () => {
  for (const args of [
    ['--preset', 'slim'],
    ['--mcp', '--preset', 'full'],
    ['--mcp', '--tools', 'flows'],
    ['--mcp', '--browser-lifetime=invalid'],
    ['--mcp', '--browser-lifetime=host', 'extra'],
  ]) {
    const result = spawnSync(process.execPath, [bin, ...args], {
      encoding: 'utf8',
      timeout: 10000,
    });
    assert.notEqual(result.status, 0);
    assert.match(result.stderr, /Usage: octocode-browser-tools --mcp/);
  }
});
test('success text is the one-line compact reply itself; failure text leads with cause and next call', async () =>
  fixture(async ({ client }) => {
    const ok = await client.callTool({
      name: 'schema',
      arguments: { command: 'run' },
    });
    assert.notEqual(ok.isError, true);
    const text = ok.content[0].text;
    assert(!text.includes('\n'));
    // A text-only client sees the whole reply: the text is the structured content.
    assert.deepEqual(JSON.parse(text), ok.structuredContent);
    assert.equal(ok.structuredContent.ok, true);
    for (const dropped of [
      'exitCode',
      'signal',
      'isPartial',
      'capture',
      'logs',
    ])
      assert(!(dropped in ok.structuredContent), dropped);
    const failure = await client.callTool({
      name: 'run',
      arguments: { plan: { steps: [{ op: 'waitEvent', listener: 'none' }] } },
    });
    assert.equal(failure.isError, true);
    const body = JSON.parse(failure.content[0].text);
    assert.match(body.summary, /^Failed: .*earlier listener/);
    assert(body.summary.length < 700);
    assert.equal(Object.keys(body)[0], 'summary');
  }));
test('flow save takes an opaque plan and the engine validates it before writing anything', async () =>
  fixture(
    async ({ client, cwd }) => {
      const flow = (await client.listTools()).tools.find(
        t => t.name === 'flow'
      );
      assert.equal(flow.inputSchema.properties.plan.type, 'object');
      assert.equal(flow.inputSchema.properties.plan.properties, undefined);
      for (const plan of [{ steps: [] }, { steps: [{ op: 'nope' }] }]) {
        const result = await client.callTool({
          name: 'flow',
          arguments: { action: 'save', name: 'junk', plan },
        });
        assert.equal(result.isError, true, JSON.stringify(plan));
      }
      assert.equal(
        existsSync(join(cwd, '.octocode/octocode-browser-tools/flows')),
        false
      );
    },
    { full: true, tools: ['flows'] }
  ));
test('typed CLI help is standalone and creates no workspace state', async () =>
  fixture(async ({ cwd, skill }) => {
    const help = typedCli(skill, ['run', '--help', '--json'], { cwd });
    assert.equal(help.status, 0, help.stderr);
    assert(JSON.parse(help.stdout).inputSchema.properties.plan);
    assert.equal(existsSync(join(cwd, '.octocode')), false);
  }));
test('malformed tool schemas and plans fail without contacting Chrome', async () =>
  fixture(async ({ client }) => {
    for (const [name, input] of [
      ['schema', { extra: true }],
      ['run', { plan: { steps: [] } }],
      ['tabs', { extra: true }],
    ]) {
      const result = await client.callTool({ name, arguments: input });
      assert.equal(result.isError, true);
      assert.doesNotMatch(result.content[0].text, /ECONNREFUSED/);
    }
  }));
test('core typed CLI and MCP report the same failure for a plan with no browser', async () =>
  fixture(async ({ client, cwd, skill, work }) => {
    const input = {
      plan: {
        steps: [
          {
            op: 'cdp',
            method: 'Runtime.evaluate',
            acknowledge: true,
            params: { expression: '42' },
          },
        ],
      },
      connection: { port: 9 },
    };
    const mcp = await client.callTool({ name: 'run', arguments: input });
    assert.equal(mcp.isError, true);
    const { error } = JSON.parse(mcp.content[0].text);
    assert.match(error, /No Chrome on port 9/);
    const file = join(work, 'input.json');
    writeFileSync(file, JSON.stringify(input));
    const cli = typedCli(skill, ['run', '--input', file, '--json'], { cwd });
    assert.notEqual(cli.status, 0);
    assert.ok((cli.stdout + cli.stderr).includes(error), cli.stderr);
  }));
test('a policy refusal fails with a small payload that keeps one continuation', async () =>
  fixture(async ({ client }) => {
    const refused = await client.callTool({
      name: 'cdp',
      arguments: { method: 'Browser.close' },
    });
    assert.equal(refused.isError, true);
    const text = refused.content[0].text;
    assert.ok(text.length < 700, `${text.length} chars`);
    const body = JSON.parse(text);
    assert.equal(Object.keys(body)[0], 'summary');
    assert.equal(body.ok, false);
    assert.equal(typeof body.exitCode, 'number');
    assert.ok(body.next.query.file, 'one executable continuation remains');
    for (const dropped of ['capture', 'logs', 'search', 'artifacts', 'root'])
      assert.equal(Object.hasOwn(body, dropped), false, dropped);
  }));
test('MCP-to-CLI discovery and success retain structure; MCP failures retain evidence', async () =>
  fixture(async ({ client }) => {
    const imported = await cliFromMcp(client);
    assert.equal(imported.commands.length, spec.commands.length);
    const output = [],
      errors = [];
    const ok = await runCli(
      imported,
      ['schema', '--command', 'run', '--json'],
      { stdout: text => output.push(text), stderr: text => errors.push(text) }
    );
    assert.equal(ok, 0);
    assert(JSON.parse(output.join('')).structuredContent.ok);
    assert.equal(errors.length, 0);
    // The typed plan refuses an empty plan before the engine runs.
    const refused = await client.callTool({
      name: 'run',
      arguments: { plan: { steps: [] } },
    });
    assert.equal(refused.isError, true);
    assert.match(refused.content[0].text, /steps/);
    // A typed plan the executor rejects keeps the engine's evidence.
    const failure = await client.callTool({
      name: 'run',
      arguments: { plan: { steps: [{ op: 'waitEvent', listener: 'none' }] } },
    });
    assert.equal(failure.isError, true);
    assert.equal(data(failure).exitCode, 2);
    assert.match(data(failure).error, /earlier listener/);
  }));
test('bare schema answers inline with names to drill into, no second call', async () =>
  fixture(async ({ client }) => {
    const result = data(
      await client.callTool({ name: 'schema', arguments: {} })
    );
    assert.equal(result.next, undefined);
    const index = result.data;
    assert(index.commands.includes('run'));
    assert(index.plan.operations.extract);
    assert(index.checks.length > 0);
  }));
test('large MCP output is bounded and its continuation reconstructs every byte', async () =>
  fixture(async ({ client, cwd, skill }) => {
    // schema prints an output well past the inline limit; the reads that page it run the real engine.
    const engine = join(skill, 'dist/engine');
    renameSync(join(engine, 'cli.mjs'), join(engine, 'cli-real.mjs'));
    writeFileSync(
      join(engine, 'cli.mjs'),
      "if (process.argv[2] === 'schema') console.log(JSON.stringify({ rows: Array.from({ length: 4000 }, (_, i) => 'row ' + i) }, null, 2)); else await import('./cli-real.mjs');"
    );
    const result = data(
      await client.callTool({ name: 'schema', arguments: {} })
    );
    assert(Buffer.byteLength(JSON.stringify(result)) <= 16000);
    assert(result.next.stdout);
    const expected = readFileSync(
      join(cwd, result.next.stdout.query.file),
      'utf8'
    );
    let next = result.next.stdout,
      restored = '';
    for (let page = 0; next; page++) {
      assert(page < 100, 'Continuation did not terminate');
      const response = data(
        await client.callTool({ name: next.tool, arguments: next.query })
      );
      assert(response.ok);
      assert(response.data, 'Reader page must fit directly');
      const part = response.data;
      restored += part.text ?? part.content ?? '';
      next = part.next;
    }
    assert.equal(restored, expected);
  }));
test('concurrent MCP requests serialize engine execution', async () =>
  fixture(async ({ client, skill }) => {
    writeFileSync(
      join(skill, 'dist/engine/cli.mjs'),
      'const started=Date.now();setTimeout(()=>console.log(JSON.stringify({started,finished:Date.now()})),100);'
    );
    const results = await Promise.all([
      client.callTool({ name: 'tabs', arguments: {} }),
      client.callTool({ name: 'tabs', arguments: {} }),
    ]);
    const times = results.map(result => data(result).data);
    assert(times[1].started >= times[0].finished);
  }));
test('closing the MCP session cancels the active CLI child', async () =>
  fixture(async ({ client, skill, cwd }) => {
    writeFileSync(
      join(skill, 'dist/engine/cli.mjs'),
      "import {writeFileSync} from 'node:fs';writeFileSync('child.pid',String(process.pid));process.on('SIGTERM',()=>{writeFileSync('stopped','yes');process.exit(0);});setInterval(()=>{},1000);"
    );
    const pending = client
      .callTool({ name: 'tabs', arguments: {} })
      .catch(() => {});
    const until = Date.now() + 3000;
    while (!existsSync(join(cwd, 'child.pid')) && Date.now() < until)
      await new Promise(done => setTimeout(done, 20));
    assert(existsSync(join(cwd, 'child.pid')));
    await client.close();
    await pending;
    while (!existsSync(join(cwd, 'stopped')) && Date.now() < until)
      await new Promise(done => setTimeout(done, 20));
    assert.equal(readFileSync(join(cwd, 'stopped'), 'utf8'), 'yes');
  }));

test('unified MCP surface exports every contract command once with typed query filters and zero retired aliases', async () => {
  const client = await connectStdio({
    command: process.execPath,
    args: [bin, '--mcp'],
  });
  try {
    const tools = (await client.listTools()).tools;
    const names = tools.map(tool => tool.name);
    assert.deepEqual(
      new Set(names),
      new Set(spec.commands.map(command => command.name))
    );
    assert.equal(names.length, new Set(names).size);
    assert.equal(names.length, Object.keys(chromeCommands).length);
    assert(names.every(name => Object.hasOwn(chromeCommands, name)));
    for (const retired of [
      'cookies',
      'artifact',
      'targets',
      'group',
      'dev-check',
      'skill',
      'snapshot',
      'screenshot',
    ])
      assert(!names.includes(retired), retired);
    for (const present of [
      'wait',
      'flow',
      'check',
      'helper',
      'session',
      'proxy',
      'script',
    ])
      assert(names.includes(present), present);
    assert(
      tools.find(tool => tool.name === 'query').inputSchema.properties.where
    );
    assert(
      tools.find(tool => tool.name === 'query').inputSchema.properties.offset
    );
    assert.deepEqual(
      spec.commands.map(command => command.name),
      Object.keys(chromeCommands)
    );
  } finally {
    await client.close();
  }
});
test('every tool declares read-only, destructive and idempotent hints, and read-only tools are idempotent', () =>
  fixture(async ({ client }) => {
    const { tools } = await client.listTools();
    for (const { name, annotations } of tools) {
      for (const hint of ['readOnlyHint', 'destructiveHint', 'idempotentHint'])
        assert.equal(typeof annotations?.[hint], 'boolean', `${name}.${hint}`);
      if (annotations.readOnlyHint)
        assert.equal(annotations.idempotentHint, true, name);
    }
  }));
