// Security through the real CLI and MCP adapters, with synthetic credentials only.
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { environment, mcpSession } from './harness.mjs';

const exec = promisify(execFile);
const TOKEN = `ghp_${'A'.repeat(36)}`;
const CANARY = 'DENIED_FILE_CONTENT_74913';

export const securityCases = [
  [
    'security',
    'every tool input, output redaction and local denylist',
    async run => {
      const root = path.join(run.cwd, 'security-cases');
      const dirs = Object.fromEntries(
        ['home', 'work', 'tmp'].map(name => {
          const dir = path.join(root, name);
          fs.mkdirSync(dir, { recursive: true });
          return [name, dir];
        })
      );
      const received = [];
      const server = http.createServer(async (request, response) => {
        let body = '';
        for await (const chunk of request) body += chunk;
        received.push(body);
        const input = JSON.parse(body);
        const answers = Object.fromEntries(
          Object.keys(input.questions ?? {}).map(key => [
            key,
            { type: 'noul', noul: 0.9 },
          ])
        );
        response.writeHead(200, { 'content-type': 'application/json' });
        response.end(
          JSON.stringify({
            model: 'fixture',
            answers,
            usage: { input_tokens: 1, output_tokens: 1 },
          })
        );
      });
      await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
      const env = environment({
        ...dirs,
        extra: {
          OCTOCODE_TOOLS_PRESET: 'full',
          OCTOCODE_TYPESAFE_HOST: `http://127.0.0.1:${server.address().port}`,
          OCTOCODE_TYPESAFE_KEY: 'synthetic-fixture-key',
          GITHUB_TOKEN: 'synthetic-fixture-token',
          OCTOCODE_STORAGE_MODE: 'persistent',
        },
      });
      const cli = async args => {
        try {
          return (
            await exec(run.bin, args, {
              env,
              cwd: dirs.work,
              maxBuffer: 16 << 20,
            })
          ).stdout;
        } catch (error) {
          if (typeof error.stdout === 'string' && error.stdout.trim())
            return error.stdout;
          throw error;
        }
      };
      const session = await mcpSession(run.bin, { env, cwd: dirs.work });
      const call = async (tool, input, label, verify) => {
        for (const channel of ['MCP', 'CLI']) {
          const raw =
            channel === 'CLI'
              ? await cli([tool, JSON.stringify(input), '--json'])
              : JSON.stringify(
                  await session.request('tools/call', {
                    name: tool,
                    arguments: input,
                  })
                );
          run.check(`${label} (${channel})`, verify(raw), raw);
          run.current.calls.push({
            tool,
            input,
            channel,
            label,
            chars: raw.length,
          });
        }
      };
      try {
        const tools = (await session.request('tools/list', {})).result.tools;
        const catalog = JSON.parse(await cli(['schema', '--json'])).tools;
        run.check(
          'all registered tools are present on MCP',
          catalog.every(tool =>
            tools.some(listed => listed.name === tool.name)
          ),
          { catalog: catalog.map(t => t.name), mcp: tools.map(t => t.name) }
        );
        for (const { name } of catalog) {
          const schema = JSON.parse(
            await cli(['schema', name, '--view', 'variants', '--json'])
          );
          const example = schema.variants.find(
            variant => variant.example
          )?.example;
          run.check(
            `${name} has an authored executable example`,
            Boolean(example),
            schema
          );
          if (!example) continue;
          await call(
            name,
            { mainGoal: TOKEN, queries: [example] },
            `${name}: input credential refused`,
            raw =>
              !raw.includes(TOKEN) &&
              raw.includes('invalidInput') &&
              raw.includes('credential')
          );
        }

        // Nested content can use the same names as executable continuations.
        // Those names must not exempt provider-bound strings or object keys.
        const classified = {
          queries: [
            {
              operation: 'evaluate',
              content: {
                next: { tool: TOKEN, query: { text: TOKEN } },
                ordinary: 'visible-control',
                stateImpostor: {
                  kind: 'continue',
                  tool: 'localFetch',
                  input: { cursor: TOKEN },
                },
              },
              questions: {
                q: { type: 'noul', instructions: 'Is the control visible?' },
              },
            },
          ],
        };
        await call(
          'clasify',
          classified,
          'nested evidence output contains no credential',
          raw => !raw.includes(TOKEN)
        );
        run.check(
          'classification reached the local provider',
          received.length > 0,
          received.length
        );
        run.check(
          'provider-bound evidence contains no credential',
          received.every(body => !body.includes(TOKEN)),
          received
        );

        const files = [
          '.env',
          '.env.example',
          '.ENV.production',
          'app.env',
          'credentials.json.bak.old',
          'id_ed25519.bak~',
          'kubernetes/admin.conf.bak.old',
          '.ssh/config',
          '.config/gh/hosts.yml',
          'service.pem',
        ];
        for (const file of files) {
          const absolute = path.join(dirs.work, file);
          fs.mkdirSync(path.dirname(absolute), { recursive: true });
          fs.writeFileSync(absolute, `${CANARY}\n`);
        }
        fs.symlinkSync(
          path.join(dirs.work, '.env'),
          path.join(dirs.work, 'innocent.txt')
        );
        files.push('innocent.txt');
        const queries = {
          localFetch: file => ({ path: file }),
          localSearch: file => ({
            path: file,
            matchString: [CANARY],
            includeHidden: true,
            includeIgnored: true,
            defaultExcludes: false,
          }),
          structureSearch: file => ({
            path: file,
            operation: 'files',
            includeHidden: true,
            includeIgnored: true,
            defaultExcludes: false,
          }),
          astSearch: file => ({ path: file, operation: 'symbols' }),
          lspSearch: file => ({ path: file, operation: 'documentSymbols' }),
        };
        for (const [tool, query] of Object.entries(queries)) {
          for (const file of files) {
            await call(
              tool,
              { queries: [query(path.join(dirs.work, file))] },
              `${tool}: denies ${file}`,
              raw => !raw.includes(CANARY) && raw.includes('pathPolicyDenied')
            );
          }
        }

        const readable = path.join(dirs.work, 'ordinary.ts');
        fs.writeFileSync(
          readable,
          `export const token = "paginationCursor123";\nexport const key = "${TOKEN}";\n`
        );
        for (const [tool, query] of [
          ['localFetch', { path: readable }],
          ['localSearch', { path: readable, matchString: ['export'] }],
          [
            'astSearch',
            {
              path: readable,
              operation: 'match',
              rule: { pattern: 'export const $NAME = $VALUE' },
              includeCaptures: true,
            },
          ],
        ]) {
          await call(
            tool,
            { queries: [query] },
            `${tool}: secrets hidden and cursor preserved`,
            raw =>
              !raw.includes(TOKEN) &&
              raw.includes('paginationCursor123') &&
              raw.includes('[REDACTED')
          );
        }
      } finally {
        await session.close();
        await cli(['cache', 'clear', '--json']);
        await new Promise(resolve => server.close(resolve));
        fs.rmSync(root, { recursive: true, force: true });
      }
    },
  ],
];
