import test from 'node:test';
import assert from 'node:assert/strict';
import { build } from 'esbuild';
import { mkdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { fixture, data, typedCli } from './agent-fixture.mjs';
import { builtinFlows } from '../../dist/engine/flows/index.mjs';
import { expandFlow } from '../../dist/engine/flows/flow-core.mjs';
import { chromeOutputLimits } from '../../dist/engine/chrome-contract.mjs';
import { INLINE_STDOUT_BYTES } from '../../dist/engine/capture-result.mjs';

const rowsIn = areas =>
  Object.entries(areas).flatMap(([area, rows]) =>
    rows.map(row => ({ area, ...row }))
  );

for (const surface of ['mcp', 'cli'])
  test(`flow list keeps complete descriptions and exact-once continuations on ${surface}`, async () =>
    fixture(
      async ({ client, skill, cwd }) => {
        await build({
          entryPoints: [
            'flow-command',
            'flows/flow-core',
            'cdp-checks/plan-validate',
          ].map(
            name =>
              new URL(`../../src/engine/${name}.mts`, import.meta.url).pathname
          ),
          outbase: new URL('../../src/engine', import.meta.url).pathname,
          outdir: join(skill, 'dist/engine'),
          outExtension: { '.js': '.mjs' },
          bundle: false,
          platform: 'node',
          format: 'esm',
          target: 'node24',
        });
        const dir = join(cwd, '.octocode/octocode-browser-tools/flows');
        mkdirSync(dir, { recursive: true });
        const custom = {
          name: 'large-description',
          description: `First sentence. ${'Full discovery evidence. '.repeat(INLINE_STDOUT_BYTES)}END`,
          params: {},
          plan: { steps: [{ op: 'snapshot' }] },
          expects: [],
        };
        writeFileSync(join(dir, `${custom.name}.json`), JSON.stringify(custom));
        const configured = {
          name: 'configured-plan',
          description: 'Preserve every plan option.',
          params: {},
          expects: [],
          plan: {
            steps: [
              { op: 'listen', id: 'log', event: 'Runtime.consoleAPICalled' },
            ],
            waitMs: 100,
            settleMs: 1,
            traceEvents: true,
            dialog: 'accept',
            enable: ['Runtime'],
            observe: { network: false, afterMs: 200 },
            commandMs: 50,
          },
        };
        writeFileSync(
          join(dir, `${configured.name}.json`),
          JSON.stringify(configured)
        );
        const invalid = Array.from(
          { length: chromeOutputLimits.continuationRows + 1 },
          (_, n) => `invalid-${n}.json`
        );
        for (const file of invalid) writeFileSync(join(dir, file), '{}');
        const invoke = async (name, input) => {
          let reply;
          if (surface === 'mcp')
            reply = await client.callTool({ name, arguments: input });
          else {
            const result = typedCli(skill, [name, '--input', '-', '--json'], {
              cwd,
              input: JSON.stringify(input),
              timeout: 15000,
            });
            assert.equal(result.status, 0, result.stdout || result.stderr);
            reply = JSON.parse(result.stdout);
          }
          assert.notEqual(reply.isError, true, JSON.stringify(reply));
          const result = data(reply);
          assert.equal(result.ok, true, JSON.stringify(result));
          return result.data;
        };
        const listed = await invoke('flow', { action: 'list' });
        assert.ok(
          Buffer.byteLength(`${JSON.stringify(listed)}\n`) <=
            INLINE_STDOUT_BYTES
        );
        assert.ok(listed.returned < listed.total, 'the catalog spans pages');
        const collected = rowsIn(listed.areas);
        assert.equal(collected.length, listed.returned);
        const readRows = async next => {
          const values = [];
          while (next) {
            assert.equal(next.tool, 'query');
            const page = await invoke(next.tool, next.query);
            for (const row of page.rows) {
              if (!row.oversized) values.push(row.value);
              else {
                let more = row.next,
                  content = '';
                while (more) {
                  const piece = await invoke(more.tool, more.query);
                  content += piece.content;
                  more = piece.next;
                }
                values.push(JSON.parse(content).value);
              }
            }
            next = page.next;
          }
          return values;
        };
        collected.push(...(await readRows(listed.next.flows)));
        const expected = [...builtinFlows, custom, configured];
        assert.equal(collected.length, expected.length);
        assert.equal(
          new Set(collected.map(row => row.name)).size,
          expected.length
        );
        for (const flow of expected) {
          const row = collected.find(candidate => candidate.name === flow.name);
          assert.equal(row.description, flow.description);
          assert.equal(row.area, flow.area ?? 'custom');
        }
        const failures = await readRows(listed.next.invalid);
        assert.deepEqual(failures.map(row => row.file).sort(), invalid.sort());
        assert.ok(
          failures.every(row => typeof row.reason === 'string' && row.reason)
        );
        assert.equal(listed.invalid, invalid.length);
        const catalog = resolve(cwd, listed.catalog);
        assert.equal(statSync(catalog).mode & 0o777, 0o600);
        const saved = JSON.parse(readFileSync(catalog, 'utf8'));
        assert.deepEqual(saved.flows, collected);
        assert.deepEqual(saved.invalid, failures);
        assert.match(listed.hint, /flow show/);
        const shown = await invoke('flow', {
          action: 'show',
          name: configured.name,
        });
        assert.deepEqual(
          shown.plan,
          configured.plan,
          'all expanded top-level options remain executable'
        );
        assert.ok(!('steps' in shown), 'plan has one canonical representation');
        const definition = builtinFlows.find(
          flow => flow.name === 'service-worker-state'
        );
        const params = { ms: 25 };
        const worker = await invoke('flow', {
          action: 'show',
          name: definition.name,
          params,
        });
        assert.deepEqual(worker.plan, expandFlow(definition, params).plan);
      },
      { full: true, tools: ['flows'] }
    ));
