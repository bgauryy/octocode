import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import test from 'node:test';
import {
  connectStdio,
  childEnvironment,
  cliFromMcp,
  runCli,
} from '@octocodeai/mcp-to-cli';
import { tempDir } from './test-tmp.mjs';

const bin = fileURLToPath(
  new URL('../bin/octocode-graph.mjs', import.meta.url)
);
function cli(cwd, args, status = 0) {
  const r = spawnSync(process.execPath, [bin, ...args], {
    cwd,
    encoding: 'utf8',
    env: { ...process.env, OCTOCODE_HOME: join(cwd, 'home') },
  });
  assert.equal(
    r.status,
    status,
    `${args.join(' ')}\n${r.stderr}${r.stdout.slice(0, 300)}`
  );
  return r.stdout;
}

test('native tool commands match saved results and retain structured errors', () => {
  const dir = tempDir('graph-tool-cli-');
  for (const file of ['data.json', 'previous.json'])
    writeFileSync(
      join(dir, file),
      JSON.stringify({
        section: dir,
        files: [{ id: 'index.mjs', label: 'index', chunk: 'root' }],
        symbols: [],
        calls: [],
        imports: [],
        fileEdges: [],
      })
    );
  const json = (...args) => JSON.parse(cli(dir, [...args, '--json']));
  assert.deepEqual(
    json('query_graph', '--result', dir, '--query', 'overview 3'),
    json('query', dir, 'overview', '3')
  );
  assert.deepEqual(
    json('diff_graph', '--result', dir, '--view', 'quick'),
    json('diff', dir, '--quick')
  );
  cli(dir, ['diff_graph'], 2);
  cli(
    dir,
    ['link_graph', '--result', dir, '--action', 'review', '--id', 'x'],
    2
  );
  cli(dir, ['diff_graph', '--result', dir, '--profiles', 'cpu'], 2);
  cli(dir, ['diff_graph', '--before', dir, '--after', dir, '--result', dir], 2);
  cli(dir, ['query_graph', '--query', 'overview'], 2);
  const invalid = JSON.parse(
    cli(
      dir,
      [
        'query_graph',
        '--result',
        dir,
        '--query',
        'no-such-operation',
        '--json',
      ],
      1
    )
  );
  assert.equal(invalid.ok, false);
  cli(
    dir,
    ['diff_graph', '--result', dir, '--view', 'quick', '--tokens', '2000'],
    2
  );
  const err = JSON.parse(
    cli(
      dir,
      ['query_graph', '--result', 'missing', '--query', 'overview', '--json'],
      1
    )
  );
  assert.equal(err.ok, false);
  assert.ok(err.error);
});

function project() {
  const cwd = tempDir('graph-commands-');
  mkdirSync(join(cwd, '.octocode'));
  writeFileSync(
    join(cwd, 'index.mjs'),
    "import { work } from './lib.mjs';\nwork();\n"
  );
  writeFileSync(
    join(cwd, 'lib.mjs'),
    'export function work() { return 42; }\n'
  );
  writeFileSync(
    join(cwd, '.octocode', 'graph-rules.json'),
    JSON.stringify({
      forbidden: [
        { name: 'no-self', from: { path: '^lib' }, to: { path: '^lib' } },
      ],
    })
  );
  return cwd;
}

test('each rendered example runs as printed, from build through link listing', () => {
  const cwd = project();
  const runExample = (args, name) => {
    const example = cli(cwd, args).match(
      /^ +\$ (?:octocode-graph|npx -y @octocodeai\/octocode-graph) (.+)$/m
    )?.[1];
    assert.ok(example, name);
    const words = example.split(' ');
    assert.equal(words[0], name);
    return cli(cwd, words);
  };
  const limited = JSON.parse(
    cli(
      cwd,
      [
        'build_graph',
        '--path',
        '.',
        '--max-files',
        '1',
        '--lsp',
        'off',
        '--json',
      ],
      1
    )
  );
  assert.equal(limited.ok, false);
  assert.match(limited.error, /max-files/);
  assert.doesNotMatch(limited.error, /--scope\b/);
  const { commands } = JSON.parse(cli(cwd, ['tools', '--json']));
  assert.equal(commands.length, 6);
  runExample(['tools'], commands[0].name);
  for (const { name } of commands)
    assert.ok(runExample([name, '--help'], name).trim());
});

test('stdio advertises all six output contracts and generated help reproduces them', async () => {
  const cwd = project();
  const client = await connectStdio({
    command: process.execPath,
    args: [bin, 'mcp'],
    cwd,
    env: { ...childEnvironment(), OCTOCODE_HOME: join(cwd, 'home') },
  });
  try {
    const { tools } = await client.listTools();
    assert.equal(tools.length, 6);
    const spec = await cliFromMcp(client);
    let result;
    for (const tool of tools) {
      assert.equal(tool.outputSchema?.type, 'object', tool.name);
      assert.ok(tool.inputSchema.examples.length);
      const help = JSON.parse(cli(cwd, [tool.name, '--help', '--json']));
      assert.deepEqual(help.outputSchema, tool.outputSchema);
      assert.deepEqual(help.inputSchema, tool.inputSchema);
      assert.deepEqual(help.annotations, tool.annotations);
      const args = {
        ...tool.inputSchema.examples[0],
        ...(result && { result }),
      };
      const response = await client.callTool({
        name: tool.name,
        arguments: args,
      });
      assert.ok(!response.isError, JSON.stringify(response.content));
      const data = response.structuredContent;
      assert.ok(data, tool.name);
      if (tool.name === 'build_graph') {
        assert.equal(data.files, 2);
        assert.equal(data.result, data.out);
        result = data.result;
        assert.deepEqual(data.next, {
          tool: 'query_graph',
          arguments: { result, query: 'overview' },
        });
        const follow = await client.callTool({
          name: data.next.tool,
          arguments: data.next.arguments,
        });
        assert.equal(follow.structuredContent.op, 'overview');
      } else if (tool.name === 'query_graph') {
        let stdout = '';
        const code = await runCli(
          spec,
          [tool.name, '--result', result, '--query', 'overview', '--json'],
          { stdout: s => (stdout += s), stderr: s => assert.fail(s) }
        );
        assert.equal(code, 0);
        assert.deepEqual(JSON.parse(stdout).structuredContent, data);
        assert.deepEqual(
          JSON.parse(
            cli(cwd, [
              tool.name,
              '--result',
              result,
              '--query',
              'overview',
              '--json',
            ])
          ),
          data
        );
      } else if (tool.name === 'refresh_graph') {
        assert.equal(data.result, result);
        assert.equal(Object.hasOwn(data, 'out'), false);
        assert.equal(
          /no file changes reported/i.test(response.content[0].text),
          [data.changed, data.added, data.removed].every(list => list.length === 0),
          JSON.stringify(data)
        );
        assert.deepEqual(data.next, {
          tool: 'diff_graph',
          arguments: { result, view: 'quick' },
        });
        const quick = await client.callTool({
          name: data.next.tool,
          arguments: data.next.arguments,
        });
        assert.equal(quick.structuredContent.details.tool, 'diff_graph');
      } else if (tool.name === 'diff_graph') {
        const full = await client.callTool({
          name: data.details.tool,
          arguments: data.details.arguments,
        });
        assert.ok(full.structuredContent.summary);
        assert.deepEqual(
          JSON.parse(full.content[0].text),
          full.structuredContent
        );
      } else if (tool.name === 'check_graph') assert.equal(data.failed, false);
      else assert.deepEqual(data.links, []);
    }
    const link = {
      relation: 'relates',
      source: 'index.mjs',
      target: 'lib.mjs',
      claim: 'entry uses lib',
      proposedBy: 'reader',
      anchors: [
        {
          path: 'index.mjs',
          line: 1,
          quote: "import { work } from './lib.mjs';",
        },
        {
          path: 'lib.mjs',
          line: 1,
          quote: 'export function work() { return 42; }',
        },
      ],
    };
    const { id } = JSON.parse(
      cli(cwd, [
        'link_graph',
        '--result',
        result,
        '--action',
        'add',
        '--link',
        JSON.stringify(link),
        '--json',
      ])
    );
    assert.ok(id);
    const review = await client.callTool({
      name: 'link_graph',
      arguments: { result, action: 'review', id, reviewer: 'other' },
    });
    assert.equal(review.structuredContent.id, id);
    const removed = await client.callTool({
      name: 'link_graph',
      arguments: { result, action: 'remove', id },
    });
    assert.deepEqual(removed.structuredContent, { removed: true, id });
    const refused = await client.callTool({
      name: 'link_graph',
      arguments: { result, action: 'review', id, reviewer: 'other' },
    });
    assert.equal(refused.isError, true);
    assert.equal(refused.structuredContent.ok, false);
    const sarif = await client.callTool({
      name: 'check_graph',
      arguments: { result, format: 'sarif' },
    });
    assert.equal(sarif.structuredContent.version, '2.1.0');
    writeFileSync(
      join(cwd, '.octocode', 'graph-rules.json'),
      JSON.stringify({
        forbidden: [
          {
            name: 'no-lib',
            severity: 'error',
            from: { path: '^index' },
            to: { path: '^lib' },
          },
        ],
      })
    );
    const violation = JSON.parse(
      cli(cwd, ['check_graph', '--result', result, '--json'], 1)
    );
    assert.equal(violation.failed, true);
    assert.equal(violation.violations.length, 1);
    const failed = await client.callTool({
      name: 'check_graph',
      arguments: { result },
    });
    assert.equal(failed.isError, true);
    assert.deepEqual(failed.structuredContent, violation);
  } finally {
    await client.close();
  }
});

test('bundled tool commands use local validation without loading schema compilers', async () => {
  const { readdirSync, readFileSync } = await import('node:fs');
  const dir = new URL('../dist/shared/', import.meta.url);
  const entry = readdirSync(dir).find(file => /^tool-cli-.*\.js$/.test(file));
  assert.ok(entry);
  const bundle = readFileSync(new URL(entry,dir),'utf8');
  assert.ok(!/node_modules\/(ajv|zod)\//.test(bundle), 'the local CLI still loads AJV or Zod');
});
