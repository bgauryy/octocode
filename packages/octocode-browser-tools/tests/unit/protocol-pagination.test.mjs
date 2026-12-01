import test from 'node:test';
import assert from 'node:assert/strict';
import { build } from 'esbuild';
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fixture, data } from './agent-fixture.mjs';
import { SEARCH_PAGE } from '../../dist/engine/cdp-schema.mjs';

for (const mode of ['domains', 'hits'])
  test(`protocol ${mode} pages are executable using only advertised MCP tools`, async () =>
    fixture(async ({ client, skill }) => {
      const schema = {
        domains: Array.from({ length: SEARCH_PAGE * 2 + 3 }, (_, index) => ({
          domain: `Probe${String(index).padStart(3, '0')}`,
          commands: [{ name: 'enable', description: 'Enable observation.' }],
        })),
      };
      const engine = join(skill, 'dist/engine');
      await build({
        entryPoints: [
          new URL('../../src/engine/cli.mts', import.meta.url).pathname,
        ],
        outfile: join(engine, 'cli.mjs'),
        bundle: false,
        platform: 'node',
        format: 'esm',
        target: 'node24',
      });
      const originalSchema = new URL(
        '../../dist/engine/cdp-schema.mjs',
        import.meta.url
      );
      // Only the Chrome schema transport is replaced; routing, shaping and MCP readers are real.
      writeFileSync(join(engine, 'schema.json'), JSON.stringify(schema));
      writeFileSync(
        join(engine, 'cdp-schema.mjs'),
        `import { readFileSync } from 'node:fs'; export * from ${JSON.stringify(originalSchema.href)}; export async function loadSchema(){return JSON.parse(readFileSync(new URL('./schema.json', import.meta.url), 'utf8'))};\n`
      );
      const response = await client.callTool({
        name: 'protocol',
        arguments: {
          connection: { port: 9222 },
          ...(mode === 'domains' ? { member: '*' } : { search: 'Probe' }),
        },
      });
      assert.notEqual(response.isError, true);
      const first = data(response).data;
      const expected =
        mode === 'domains'
          ? schema.domains.map(domain => domain.domain)
          : schema.domains
              .flatMap(domain => [domain.domain, `${domain.domain}.enable`])
              .sort();
      const collected = first[mode].map(row => row.name);
      const advertised = new Set(
        (await client.listTools()).tools.map(tool => tool.name)
      );
      let next = first.next;
      assert.ok(next, 'fixture spans more than one page');
      while (next) {
        assert.equal(
          next.tool,
          'query',
          'continuation is a typed saved-evidence reader'
        );
        assert.ok(advertised.has(next.tool));
        const reply = await client.callTool({
          name: next.tool,
          arguments: next.query,
        });
        assert.notEqual(reply.isError, true, JSON.stringify(reply));
        const page = data(reply).data;
        collected.push(...page.rows.map(row => row.value.name));
        next = page.next;
      }
      assert.equal(collected.length, expected.length);
      assert.equal(new Set(collected).size, expected.length);
      assert.deepEqual([...collected].sort(), [...expected].sort());
    }));
