import test from 'node:test';
import assert from 'node:assert/strict';
import { build } from 'esbuild';
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fixture, data, typedCli } from './agent-fixture.mjs';

const queryFixture = fn =>
  fixture(async context => {
    await build({
      entryPoints: ['evidence-query', 'json-array-stream'].map(
        name =>
          new URL(`../../src/engine/${name}.mts`, import.meta.url).pathname
      ),
      outdir: join(context.skill, 'dist/engine'),
      outExtension: { '.js': '.mjs' },
      bundle: false,
      platform: 'node',
      format: 'esm',
      target: 'node24',
    });
    const query = async args => {
      const reply = await context.client.callTool({
        name: 'query',
        arguments: args,
      });
      assert.notEqual(reply.isError, true, JSON.stringify(reply));
      const result = data(reply);
      assert.equal(result.ok, true, JSON.stringify(result));
      return result.data;
    };
    await fn({ ...context, query });
  });

test('default object queries return the original evidence on both typed CLI and MCP', async () =>
  queryFixture(async ({ cwd, skill, query }) => {
    const captures = [
      ['evidence.json', { ok: true, files: [{ path: 'app.js' }], next: null }],
      [
        'source-map-index.json',
        {
          version: 1,
          scripts: [{ url: 'https://app.test/app.js', sources: [] }],
        },
      ],
    ];
    for (const [name, value] of captures) {
      const file = join(cwd, name);
      writeFileSync(file, JSON.stringify(value));
      const cli = typedCli(skill, ['query', '--file', file, '--json'], {
        cwd,
        timeout: 10000,
      });
      assert.equal(cli.status, 0, cli.stdout || cli.stderr);
      const page = await query({ file });
      assert.deepEqual(data(JSON.parse(cli.stdout)).data.rows, page.rows);
      assert.deepEqual(page.rows, [
        { sourceIndex: 0, sourcePointer: '', value },
      ]);
      assert.equal(page.scanned, 1);
      assert.equal(page.matched, 1);
      assert.equal(page.next, undefined);
    }
  }));

test('selected objects and scalars use their exact pointer and support filtering and projection', async () =>
  queryFixture(async ({ cwd, query }) => {
    const file = join(cwd, 'selected.json');
    const value = { object: { status: 200, message: 'ready' }, 'a/b~c': false };
    writeFileSync(file, JSON.stringify(value));
    const selected = await query({ file, pointer: '/object' });
    assert.deepEqual(selected.rows, [
      { sourceIndex: 0, sourcePointer: '/object', value: value.object },
    ]);
    const projection = await query({
      file,
      pointer: '/object',
      where: [{ path: '/status', op: 'eq', value: 200 }],
      select: ['/message'],
    });
    assert.deepEqual(projection.rows[0].value, { '/message': 'ready' });
    assert.equal(
      (
        await query({
          file,
          pointer: '/object',
          where: [{ path: '/status', op: 'eq', value: 500 }],
        })
      ).matched,
      0
    );
    const scalar = await query({ file, pointer: '/a~1b~0c' });
    assert.deepEqual(scalar.rows, [
      { sourceIndex: 0, sourcePointer: '/a~1b~0c', value: false },
    ]);
    for (const scalarValue of [null, false, 0, 'ready']) {
      writeFileSync(file, JSON.stringify(scalarValue));
      assert.deepEqual((await query({ file })).rows, [
        { sourceIndex: 0, sourcePointer: '', value: scalarValue },
      ]);
    }
  }));

test('array rows retain exact source pointers and paginate without duplication', async () =>
  queryFixture(async ({ cwd, query }) => {
    const file = join(cwd, 'arrays.json');
    const rows = [{ id: 1 }, null, [1, 2], { id: 4 }];
    for (const pointer of ['', '/rows']) {
      writeFileSync(file, JSON.stringify(pointer ? { rows } : rows));
      let page = await query({ file, pointer, limit: 1 });
      const collected = [];
      for (;;) {
        collected.push(...page.rows);
        if (!page.next) break;
        page = await query(page.next.query);
      }
      assert.deepEqual(
        collected,
        rows.map((value, sourceIndex) => ({
          sourceIndex,
          sourcePointer: `${pointer}/${sourceIndex}`,
          value,
        }))
      );
    }
    writeFileSync(file, '[]');
    assert.deepEqual((await query({ file })).rows, []);
  }));

test('an oversized object exposes executable pages that reconstruct its entire original value', async () =>
  queryFixture(async ({ cwd, query }) => {
    const file = join(cwd, 'large.json');
    const value = {
      scripts: Array.from({ length: 600 }, (_, id) => ({
        id,
        url: `https://app.test/script-${id}.js`,
      })),
    };
    writeFileSync(file, JSON.stringify(value));
    const result = await query({ file });
    assert.equal(result.rows.length, 1);
    assert.equal(result.rows[0].oversized, true);
    assert.equal(result.rows[0].sourcePointer, '');
    let next = result.rows[0].next;
    const pages = [];
    while (next) {
      assert.equal(next.tool, 'query');
      const page = await query(next.query);
      pages.push(page.content);
      next = page.next;
    }
    assert.ok(pages.length > 1);
    assert.deepEqual(JSON.parse(pages.join('')), {
      sourceIndex: 0,
      sourcePointer: '',
      value,
    });
  }));

test('duplicate selected keys remain a refusal and missing pointers report absence', async () =>
  queryFixture(async ({ cwd, client }) => {
    const file = join(cwd, 'ambiguous.json');
    for (const [source, expected] of [
      ['{"value":{},"value":{}}', /duplicate selected paths/],
      ['{"other":{}}', /JSON pointer not found/],
    ]) {
      writeFileSync(file, source);
      const result = data(
        await client.callTool({
          name: 'query',
          arguments: { file, pointer: '/value' },
        })
      );
      assert.equal(result.ok, false);
      assert.match(result.error, expected);
    }
  }));
