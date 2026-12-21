// Security through the real CLI and MCP adapters, with synthetic credentials only.
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { fixtureBinary } from './workers.mjs';
import { data, environment, mcpSession } from './harness.mjs';

const exec = promisify(execFile);
const TOKEN = `ghp_${'A'.repeat(36)}`;
const CANARY = 'DENIED_FILE_CONTENT_74913';

export const securityCases = [
  [
    'security',
    'every tool input, output redaction, source as written and local denylist',
    async run => {
      const root = path.join(run.cwd, 'security-cases');
      const dirs = Object.fromEntries(
        ['home', 'work', 'tmp'].map(name => {
          const dir = path.join(root, name);
          fs.mkdirSync(dir, { recursive: true });
          return [name, dir];
        })
      );
      const { bin, drain } = fixtureBinary(run.bin, dirs.tmp);
      const received = [];
      let forceSplit = false;
      let forceFailure = false;
      const server = http.createServer(async (request, response) => {
        let body = '';
        for await (const chunk of request) body += chunk;
        received.push(body);
        const input = JSON.parse(body);
        if (
          forceFailure ||
          (forceSplit && Object.keys(input.questions ?? {}).length > 1)
        ) {
          response.writeHead(400, { 'content-type': 'application/json' });
          response.end(
            JSON.stringify({
              detail: forceFailure
                ? TOKEN
                : { error_type: 'max_tokens_exceeded' },
            })
          );
          return;
        }

        const answers = Object.fromEntries(
          Object.keys(input.questions ?? {}).map(key => [
            key,
            { type: 'noul', noul: 0.9 },
          ])
        );
        response.writeHead(200, { 'content-type': 'application/json' });
        response.end(
          JSON.stringify({
            model: TOKEN,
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
            await exec(bin, args, {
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
      const session = await mcpSession(bin, { env, cwd: dirs.work });
      const call = async (tool, input, label, verify) => {
        for (const channel of ['MCP', 'CLI']) {
          // A deliberate size refusal teaches a model-specific window bound.
          // Each independent probe gets its own model so that learned state
          // cannot prevent the other transport from reaching the mock.
          const requestInput =
            tool === 'clasify' && input.queries
              ? {
                  ...input,
                  queries: input.queries.map(query =>
                    query.operation === 'evaluate'
                      ? {
                          ...query,
                          model: `fixture-${channel}-${run.current.calls.length}`,
                        }
                      : query
                  ),
                }
              : input;
          const raw =
            channel === 'CLI'
              ? await cli([tool, JSON.stringify(requestInput), '--json'])
              : JSON.stringify(
                  await session.request('tools/call', {
                    name: tool,
                    arguments: requestInput,
                  })
                );
          run.check(`${label} (${channel})`, verify(raw), raw);
          run.current.calls.push({
            tool,
            input: requestInput,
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

        const beforeKey = received.length;
        await call(
          'clasify',
          {
            queries: [
              {
                operation: 'evaluate',
                content: { [TOKEN]: 'visible-control' },
                questions: {
                  q: { type: 'noul', instructions: 'Is the control visible?' },
                },
              },
            ],
          },
          'credential-bearing input keys are refused without echo',
          raw => !raw.includes(TOKEN) && raw.includes('invalidInput')
        );
        run.check(
          'refused input keys cause zero provider requests',
          received.length === beforeKey,
          received.length - beforeKey
        );

        // Nested content can use the same names as executable continuations.
        // Those names must not exempt provider-bound strings or object keys.
        const classified = {
          queries: [
            {
              operation: 'evaluate',
              view: 'details',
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
          'nested evidence and provider metadata are redacted and disclosed',
          raw => {
            const wire = JSON.parse(raw);
            const reply = wire.result
              ? JSON.parse(
                  wire.result.content.find(part => part.type === 'text').text
                )
              : wire;
            return !raw.includes(TOKEN) && data(reply)?.redacted === true;
          }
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

        // The input gate screens the whole block before classification adds
        // line markers or splits it into provider requests.
        const keyBody = `MIIEpQIBAAKCAQEA${'X'.repeat(48)}`;
        const privateText = [
          'visible-control\n'.repeat(300),
          '-----BEGIN RSA PRIVATE KEY-----',
          keyBody,
          keyBody,
          '-----END RSA PRIVATE KEY-----',
          'visible-control\n'.repeat(300),
        ].join('\n');
        const start = received.length;
        await call(
          'clasify',
          {
            queries: [
              {
                operation: 'evaluate',
                content: privateText,
                questions: {
                  q: { type: 'noul', instructions: 'Is the control visible?' },
                },
              },
            ],
          },
          'whole-source protection survives classification splitting',
          raw =>
            !raw.includes(TOKEN) &&
            !raw.includes(keyBody) &&
            !raw.includes('errorCode')
        );
        run.check(
          'split provider requests never contain private-key bodies',
          received.length > start &&
            received.slice(start).every(body => !body.includes(keyBody)),
          received.slice(start)
        );

        forceSplit = true;
        const splitStart = received.length;
        await call(
          'clasify',
          {
            queries: [
              {
                operation: 'evaluate',
                content: privateText,
                longContext: false,
                questions: {
                  first: {
                    type: 'noul',
                    instructions: 'Is the control visible?',
                  },
                  second: {
                    type: 'noul',
                    instructions: 'Is there readable evidence?',
                  },
                },
              },
            ],
          },
          'provider-refused groups split without exposing secrets',
          raw =>
            !raw.includes(TOKEN) &&
            !raw.includes(keyBody) &&
            !raw.includes('errorCode')
        );
        forceSplit = false;
        const splitBodies = received
          .slice(splitStart)
          .map(body => JSON.parse(body));
        run.check(
          'both grouped and single request bodies were observed',
          splitBodies.some(body => Object.keys(body.questions).length > 1) &&
            splitBodies.some(body => Object.keys(body.questions).length === 1),
          splitBodies
        );
        run.check(
          'every fallback request is redacted',
          received
            .slice(splitStart)
            .every(body => !body.includes(TOKEN) && !body.includes(keyBody)),
          splitBodies
        );

        const sourceFile = path.join(dirs.work, 'typesafe-source.rs');
        fs.writeFileSync(
          sourceFile,
          `const KEY: &str = "${TOKEN}";\n${privateText}`
        );
        const sourceStart = received.length;
        await call(
          'clasify',
          {
            queries: [
              {
                operation: 'evaluate',
                source: { tool: 'localFetch', query: { path: sourceFile } },
                questions: {
                  q: { type: 'noul', instructions: 'Is the control visible?' },
                },
              },
            ],
          },
          'captured source reaches TypeSafe already redacted',
          raw =>
            !raw.includes(TOKEN) &&
            !raw.includes(keyBody) &&
            !raw.includes('errorCode')
        );
        run.check(
          'captured-source HTTP bodies are redacted',
          received.length > sourceStart &&
            received
              .slice(sourceStart)
              .every(body => !body.includes(TOKEN) && !body.includes(keyBody)),
          received.slice(sourceStart)
        );

        forceFailure = true;
        await call(
          'clasify',
          {
            queries: [
              {
                operation: 'evaluate',
                content: 'visible-control',
                questions: {
                  q: { type: 'noul', instructions: 'Is the control visible?' },
                },
              },
            ],
          },
          'provider errors are redacted before reaching the agent',
          raw => !raw.includes(TOKEN) && raw.includes('errorCode')
        );
        forceFailure = false;

        const repeatedSecret = 'syntheticPasswordValue83';
        const repeatedStart = received.length;
        await call(
          'clasify',
          {
            queries: [
              {
                operation: 'evaluate',
                content: {
                  source: { path: 'config/settings.yaml' },
                  text: `password: ${repeatedSecret}\n`,
                  capture: repeatedSecret,
                },
                questions: {
                  q: {
                    type: 'noul',
                    instructions: `This passage includes ${repeatedSecret} as a sample value.`,
                  },
                },
              },
            ],
          },
          'source-context redaction survives repeated metadata values',
          raw => !raw.includes(repeatedSecret)
        );
        run.check(
          'no recognized source secret survives in another provider-bound field',
          received.length > repeatedStart &&
            received
              .slice(repeatedStart)
              .every(body => !body.includes(repeatedSecret)),
          received.slice(repeatedStart)
        );

        forceSplit = true;
        const cappedStart = received.length;
        const cappedQuestions = {
          first: {
            type: 'noul',
            instructions: `Is ${repeatedSecret} described?`,
          },
          second: { type: 'noul', instructions: 'Is a setting present?' },
        };
        await call(
          'clasify',
          {
            queries: [
              {
                operation: 'evaluate',
                maxRequests: 10,
                content: {
                  source: { path: 'config/settings.yaml' },
                  text: `password: ${repeatedSecret}\n`,
                },
                questions: cappedQuestions,
              },
            ],
          },
          'capped fallback waits for unused retries and answers every question',
          raw => {
            const wire = JSON.parse(raw);
            const reply = wire.result
              ? JSON.parse(
                  wire.result.content.find(part => part.type === 'text').text
                )
              : wire;
            return (
              !raw.includes(TOKEN) &&
              !raw.includes(repeatedSecret) &&
              !raw.includes('errorCode') &&
              Object.keys(data(reply)?.answers ?? {}).length ===
                Object.keys(cappedQuestions).length
            );
          }
        );
        forceSplit = false;
        run.check(
          'every capped fallback HTTP body remains screened',
          received.length > cappedStart &&
            received
              .slice(cappedStart)
              .every(
                body => !body.includes(TOKEN) && !body.includes(repeatedSecret)
              ),
          received.slice(cappedStart)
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
        const beforeDenied = received.length;
        await call(
          'clasify',
          {
            queries: [
              {
                operation: 'evaluate',
                source: {
                  tool: 'localFetch',
                  query: { path: path.join(dirs.work, '.env') },
                },
                questions: {
                  q: { type: 'noul', instructions: 'Is there any content?' },
                },
              },
            ],
          },
          'denied source is never sent to TypeSafe',
          raw => !raw.includes(CANARY) && raw.includes('pathPolicyDenied')
        );
        run.check(
          'a denied source caused zero HTTP requests',
          received.length === beforeDenied,
          received.length - beforeDenied
        );

        // Each tool, and each structureSearch engine: a listing and code-shape
        // rows. The path policy withholds these files from every tool, the
        // ones that serve source as written included.
        const queries = [
          ['localFetch', file => ({ path: file })],
          [
            'localSearch',
            file => ({
              rgCommand: `rg --hidden --no-ignore ${CANARY} '${file}'`,
            }),
          ],
          [
            'structureSearch',
            file => ({
              path: file,
              operation: 'files',
              includeHidden: true,
              includeIgnored: true,
              defaultExcludes: false,
            }),
          ],
          ['structureSearch', file => ({ path: file, operation: 'symbols' })],
          [
            'structureSearch',
            file => ({
              path: file,
              operation: 'match',
              parser: 'typescript',
              rule: { kind: 'string' },
            }),
          ],
          ['lspSearch', file => ({ path: file, operation: 'documentSymbols' })],
        ];
        for (const [tool, query] of queries) {
          for (const file of files) {
            const asked = query(path.join(dirs.work, file));
            await call(
              tool,
              { queries: [asked] },
              `${[tool, asked.operation].filter(Boolean).join(' ')}: denies ${file}`,
              raw => !raw.includes(CANARY) && raw.includes('pathPolicyDenied')
            );
          }
        }

        const readable = path.join(dirs.work, 'ordinary.ts');
        fs.writeFileSync(
          readable,
          `export const token = "paginationCursor123";\nexport const key = "${TOKEN}";\n`
        );
        for (const [tool, query] of /** @type {const} */ ([
          ['localFetch', { path: readable }],
          ['localSearch', { rgCommand: `rg export '${readable}'` }],
        ])) {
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
        // Code shape and language-server rows return the source as written
        // (docs/SECURITY.md "Source as written"): the fake token comes back
        // in a file the path policy does not withhold.
        await call(
          'structureSearch',
          {
            queries: [
              {
                path: readable,
                operation: 'match',
                rule: { pattern: 'export const $NAME = $VALUE' },
                includeCaptures: true,
              },
            ],
          },
          'structureSearch match: source as written',
          raw =>
            raw.includes(TOKEN) &&
            raw.includes('paginationCursor123') &&
            !raw.includes('[REDACTED')
        );
        const lsp = {
          queries: [
            {
              operation: 'definition',
              path: readable,
              line: 2,
              symbolName: 'key',
              view: 'content',
            },
          ],
        };
        const probe = await cli(['lspSearch', JSON.stringify(lsp), '--json']);
        if (
          /"serverAvailable"\s*:\s*false/.test(probe) ||
          /no language server/i.test(probe)
        ) {
          run.unverified(
            'lspSearch: source as written',
            'typescript-language-server not found'
          );
        } else {
          await call(
            'lspSearch',
            lsp,
            'lspSearch definition: source as written',
            raw => raw.includes(TOKEN) && !raw.includes('[REDACTED')
          );
        }
      } finally {
        await session.close();
        try {
          await drain();
        } finally {
          await new Promise(resolve => server.close(resolve));
          fs.rmSync(root, { recursive: true, force: true });
        }
      }
    },
  ],
];
