// Surface and settings: what each configuration lists over MCP, the output contracts, the instructions, the
// read default, and the opt-in tools (clasify without billing, the graph package's CLI).
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { data, errorOf, mcpSession } from './harness.mjs';
import { EXPECT } from './fixtures.mjs';
import { ROOT } from '../lib/workspaces.mjs';

const LOCAL = ['localFetch', 'localSearch', 'lspSearch', 'structureSearch'];
const GITHUB = [
  'ghGetFileContent',
  'ghGetHistoryItem',
  'ghSearchCode',
  'ghSearchHistory',
  'ghSearchRepo',
  'ghStructure',
];
const text = value => JSON.stringify(value);

/** Compare the native hint with Core on the real, permission-filtered list. */
async function checkRouting(run, env, listed) {
  const { researchToolRouting } = await import('@octocodeai/octocode-core/mcp');
  const result = spawnSync(run.bin, ['schema', '--view', 'routing'], {
    cwd: run.cwd,
    env,
    encoding: 'utf8',
  });
  const expected = researchToolRouting(listed);
  run.check(
    `routing matches MCP availability (${listed.length} tools)`,
    result.status === 0 && result.stdout.trim() === expected,
    { expected, actual: result.stdout, error: result.stderr }
  );
}

/** The tools an MCP session lists, and its instructions, under `extra` settings. */
async function listing(run, extra, checkEmpty = false) {
  const env = {
    ...run.env,
    OCTOCODE_TOOLS_PRESET: 'default',
    OCTOCODE_ENABLE_LOCAL: 'false',
    OCTOCODE_ENABLE_SECURITY: 'false',
    OCTOCODE_ENABLE_CLONE: 'false',
    ...extra,
  };
  const session = await mcpSession(run.bin, { env, cwd: run.cwd });
  try {
    const listed = (await session.request('tools/list', {})).result.tools;
    await checkRouting(run, env, listed);
    if (extra.TOOLS_TO_RUN === 'localFetch') {
      const { result } = await session.request('tools/call', {
        name: 'localFetch',
        arguments: { queries: [{ path: '.' }] },
      });
      const text = result?.content?.[0]?.text ?? '';
      run.check(
        'directory recovery works with only localFetch enabled',
        text.includes('notAFile') &&
          text.includes('file path') &&
          !text.includes('structureSearch'),
        text
      );
    }
    // Hosts may ignore schema conditionals. Check native admission too,
    // even for opt-in tools. Neither refusal may invoke a provider.
    if (checkEmpty) {
      for (const { name } of listed) {
        const { result } = await session.request('tools/call', {
          name,
          arguments: {},
        });
        const message = result?.content?.[0]?.text ?? '';
        run.check(
          `${name}: empty input explains both request forms`,
          result?.isError === true &&
            message.includes('queries') &&
            message.includes('cursor'),
          message
        );
        const mixed = await session.request('tools/call', {
          name,
          arguments: { queries: [], cursor: 'opaque' },
        });
        const rejection = mixed.result?.content?.[0]?.text ?? '';
        run.check(
          `${name}: mixed request recommends copying the issued cursor`,
          mixed.result?.isError === true &&
            rejection.includes('cursor alone') &&
            rejection.includes('queries'),
          rejection
        );
      }
    }
    // What a tool says about itself, without its example call: a name there can be a search term.
    const said = listed.map(tool => ({
      tool: tool.name,
      text: `${tool.description.replace(/^Example: .*$/m, '')}\n${JSON.stringify(tool.inputSchema)}`,
    }));
    return {
      tools: listed.map(tool => tool.name).sort(),
      said,
      instructions: session.init.result?.instructions ?? '',
    };
  } finally {
    await session.close();
  }
}

/** Every tool name the binary knows (the CLI lists them all). */
function known(run, extra = {}) {
  const result = spawnSync(run.bin, ['schema', '--json'], {
    cwd: run.cwd,
    env: { ...run.env, ...extra },
    encoding: 'utf8',
  });
  if (result.status !== 0)
    throw new Error(result.stderr || 'CLI schema failed');
  const names = JSON.parse(result.stdout).tools.map(tool => tool.name);
  if (!names.length) throw new Error('No tool names in CLI catalog');
  return names.sort();
}

export const surfaceCases = [
  [
    'surface',
    'presets and enable flags',
    async run => {
      await checkRouting(
        run,
        {
          ...run.env,
          OCTOCODE_TOOLS_PRESET: 'default',
          TOOLS_TO_RUN: 'localFetch',
          DISABLE_TOOLS: 'localFetch',
        },
        []
      );
      const local = await listing(run, { OCTOCODE_TOOLS_PRESET: 'local' });
      run.check(
        'preset local lists the four local tools',
        text(local.tools) === text(LOCAL),
        local.tools
      );
      const github = await listing(run, { OCTOCODE_TOOLS_PRESET: 'github' });
      run.check(
        'preset github lists the six GitHub readers',
        text(github.tools) === text(GITHUB),
        github.tools
      );
      const full = await listing(run, { OCTOCODE_TOOLS_PRESET: 'full' });
      run.check(
        'preset full lists local and GitHub tools, and no clasify without a key',
        [...LOCAL, ...GITHUB].every(name => full.tools.includes(name)) &&
          !full.tools.includes('clasify'),
        full.tools
      );
      const external = await listing(run, {});
      run.check(
        'the default lists no local tool',
        !external.tools.some(name => LOCAL.includes(name)) &&
          GITHUB.every(name => external.tools.includes(name)),
        external.tools
      );
      const enabled = await listing(run, {
        OCTOCODE_ENABLE_LOCAL: 'true',
        DISABLE_TOOLS: 'localFetch',
      });
      run.check(
        'DISABLE_TOOLS removes exactly its tool',
        !enabled.tools.includes('localFetch') &&
          enabled.tools.includes('localSearch'),
        enabled.tools
      );
      const memoryEnv = {
        ...run.env,
        OCTOCODE_TOOLS_PRESET: 'full',
        OCTOCODE_ENABLE_LOCAL: 'true',
        OCTOCODE_ENABLE_CLONE: 'true',
        OCTOCODE_STORAGE_MODE: 'memory',
        GITHUB_API_URL: 'http://127.0.0.1:1/api/v3',
      };
      const memorySession = await mcpSession(run.bin, {
        env: memoryEnv,
        cwd: run.cwd,
      });
      try {
        const memoryTools = (await memorySession.request('tools/list', {}))
          .result.tools;
        await checkRouting(run, memoryEnv, memoryTools);
        const memoryNames = memoryTools.map(tool => tool.name).sort();
        run.check(
          'memory storage mode omits ghCloneRepo from tools/list even when clone is enabled',
          !memoryNames.includes('ghCloneRepo') &&
            memoryNames.includes('ghStructure'),
          memoryNames
        );
        const materializeCall = await memorySession.request('tools/call', {
          name: 'ghStructure',
          arguments: {
            queries: [
              { owner: 'bgauryy', repo: 'octocode', materialize: true },
            ],
          },
        });
        const materializeReply = JSON.parse(
          materializeCall.result?.content?.[0]?.text ?? '{}'
        );
        const materializeRow = data(materializeReply);
        run.check(
          'memory storage mode refuses ghStructure materialize: true cleanly without network',
          materializeRow.errorCode === 'persistentStorageDisabled' &&
            typeof materializeRow.error === 'string' &&
            materializeRow.error.includes('storage.mode is memory') &&
            materializeRow.error.includes('OCTOCODE_STORAGE_MODE=persistent'),
          materializeReply
        );
      } finally {
        await memorySession.close();
      }
      for (const [name, session] of Object.entries({
        local,
        github,
        full,
        external,
      })) {
        const unlisted = [
          'ghSearchRepo',
          'ghSearchCode',
          'ghStructure',
          'ghGetFileContent',
          'ghSearchHistory',
          'ghGetHistoryItem',
          'artifactSearch',
          'securityCheck',
          'ghCloneRepo',
          'clasify',
          ...LOCAL,
        ].filter(tool => !session.tools.includes(tool));
        const names = body =>
          unlisted.filter(tool => new RegExp(`\\b${tool}\\b`).test(body));
        run.check(
          `${name}: instructions name only listed tools`,
          names(session.instructions).length === 0,
          names(session.instructions)
        );
        const phantom = session.said.flatMap(({ tool, text: body }) =>
          names(body).map(other => `${tool} names ${other}`)
        );
        run.check(
          `${name}: tool descriptions name only listed tools`,
          phantom.length === 0,
          phantom
        );
        run.check(
          `${name}: instructions fit 4,096 characters`,
          session.instructions.length <= 4096,
          session.instructions.length
        );
      }
    },
  ],
  [
    'surface',
    'each one-tool allowlist keeps its instructions, descriptions and schema usable',
    async run => {
      const extra = {
        OCTOCODE_TYPESAFE_KEY: 'synthetic-preview-key',
        OCTOCODE_ENABLE_LOCAL: 'true',
        OCTOCODE_ENABLE_SECURITY: 'true',
        OCTOCODE_ENABLE_CLONE: 'true',
      };
      const names = known(run, extra);
      const full = await listing(
        run,
        {
          ...extra,
          OCTOCODE_TOOLS_PRESET: 'full',
        },
        true
      );
      run.check(
        'Keyed full and CLI expose all fourteen tools',
        names.length === 14 &&
          names.includes('clasify') &&
          text(names) === text(full.tools),
        { names, listed: full.tools }
      );
      for (const name of names) {
        const session = await listing(run, { ...extra, TOOLS_TO_RUN: name });
        const shown = [
          session.instructions,
          ...session.said.map(t => t.text),
        ].join('\n');
        const leaks = names.filter(
          peer => peer !== name && shown.includes(peer)
        );
        run.check(
          `${name}: only this tool is listed and no disabled peer is recommended`,
          text(session.tools) === text([name]) && leaks.length === 0,
          { tools: session.tools, leaks }
        );
      }
    },
  ],
  [
    'surface',
    'output contracts and the read default',
    async run => {
      const tools = (await run.mcp.request('tools/list', {})).result.tools;
      for (const tool of tools) {
        const resource = await run.mcp.request('resources/read', {
          uri: `octocode://contract/output/${tool.name}`,
        });
        // Both are the text an agent reads, not JSON.
        const cli = spawnSync(
          run.bin,
          ['schema', tool.name, '--view', 'output'],
          { cwd: run.cwd, env: run.env, encoding: 'utf8' }
        );
        const served = resource.result?.contents?.[0]?.text;
        const same =
          cli.status === 0 &&
          typeof served === 'string' &&
          served === cli.stdout.trimEnd();
        run.check(
          `${tool.name}: output contract resource equals schema --view output`,
          same,
          tool.name
        );
      }
      const shown = spawnSync(
        run.bin,
        ['config', 'get', 'output.minifyDefault', '--json'],
        { cwd: run.cwd, env: run.env, encoding: 'utf8' }
      ).stdout;
      run.check(
        'minifyDefault is false by default',
        /"value":\s*false|^false/m.test(shown),
        shown.slice(0, 300)
      );
      const readers = tools.filter(tool =>
        ['localFetch', 'ghGetFileContent'].includes(tool.name)
      );
      for (const tool of readers)
        run.check(
          `${tool.name}: the views say an omitted view is content`,
          text(tool.inputSchema).includes('Omit: content'),
          tool.name
        );
    },
  ],
  [
    'clasify',
    'no key, then a preview that bills nothing',
    async run => {
      const query = {
        queries: [
          {
            operation: 'evaluate',
            preview: true,
            content: {
              constructor: 'fn',
              rows: Array.from({ length: 105 }, (_, i) => `row ${i}`),
            },
            questions: {
              list: { type: 'noul', instructions: 'Is this a list of rows?' },
            },
          },
        ],
      };
      const refused = run.cli('clasify', query).reply;
      run.check(
        'without a key clasify says what is missing',
        (refused.errorCode ?? data(refused).errorCode) ===
          'missingConfiguration',
        refused
      );
      // Preview is local: a synthetic key exercises configuration without
      // loading the user's home .env or contacting a billing provider.
      const key = 'synthetic-preview-key';
      // Exercise the served example, including the readerless case. Only
      // previews are sent and the host is a loopback endpoint with no service.
      for (const [mode, settings] of Object.entries({
        full: {},
        memory: { OCTOCODE_STORAGE_MODE: 'memory' },
        alone: { OCTOCODE_TOOLS_PRESET: 'default', TOOLS_TO_RUN: 'clasify' },
      })) {
        const env = {
          ...run.env,
          ...settings,
          OCTOCODE_TYPESAFE_KEY: key,
          OCTOCODE_TYPESAFE_HOST: 'http://127.0.0.1:1',
        };
        const session = await mcpSession(run.bin, { env, cwd: run.cwd });
        try {
          const tools = (await session.request('tools/list', {})).result.tools;
          const tool = tools.find(t => t.name === 'clasify');
          const example = JSON.parse(
            tool.description.match(/^Example: (.+)$/m)[1]
          );
          // Never modify an advertised request to make a billing test pass.
          const safe =
            example.queries.length > 0 &&
            example.queries.every(
              row => row.preview === true && row.maxRequests === 1
            );
          run.check(
            `${mode}: copied example previews with a one-request cap`,
            safe,
            example
          );
          if (!safe) continue;
          const call = async input => {
            const message = await session.request('tools/call', {
              name: 'clasify',
              arguments: input,
            });
            return JSON.parse(message.result.content[0].text);
          };
          const reply = await call(example);
          run.check(
            `${mode}: the advertised clasify example previews without billing`,
            reply.data?.preview?.requestsPlanned === 1 &&
              reply.data.preview.requestsCeiling === 1 &&
              !/"usage"|"costUsd"|"billed"/.test(text(reply)),
            text(reply).slice(0, 300)
          );
          if (mode === 'full') {
            const local = path => ({ tool: 'localFetch', query: { path } });
            const resources = {
              first: local('local/tree/parent/child/a.txt'),
              second: local('local/tree/parent/b.txt'),
            };
            const row = {
              operation: 'evaluate',
              predicates: ['Does the file contain a?'],
              preview: true,
              resources,
            };
            const plan = async maxRequests =>
              data(await call({ queries: [{ ...row, maxRequests }] })).preview;
            const normal = await plan(undefined);
            const inspected = data(
              await call({ queries: [{ ...row, view: 'details' }] })
            ).preview;
            run.check(
              'summary shows scope without bodies and details shows both captures',
              normal?.selection?.scope?.first?.lines > 0 &&
                normal.selection.scope.second?.lines > 0 &&
                !normal.selection.captured &&
                !!inspected?.selection?.captured?.first &&
                !!inspected.selection.captured.second &&
                normal.requestsPlanned === inspected.requestsPlanned &&
                normal.requestsCeiling === inspected.requestsCeiling &&
                normal.inputTokensAtMost === inspected.inputTokensAtMost,
              [normal?.selection?.scope, inspected?.requestsPlanned]
            );
            const tight = await plan(1);
            const loose = await plan(40);
            // The run the preview priced, against a stand-in provider on
            // loopback that answers every question: the files' units share
            // their requests, so the run's usage.calls (stated on the first
            // resource, none on the other) is what the preview planned.
            const received = [];
            const stand = http.createServer(async (request, response) => {
              let body = '';
              for await (const chunk of request) body += chunk;
              received.push(body);
              const asked = Object.keys(JSON.parse(body).questions ?? {});
              response.writeHead(200, { 'content-type': 'application/json' });
              response.end(
                JSON.stringify({
                  model: 'fixture-model',
                  answers: Object.fromEntries(
                    asked.map(id => [id, { type: 'noul', noul: 0.5 }])
                  ),
                  usage: { input_tokens: 1, output_tokens: 1 },
                })
              );
            });
            await new Promise(resolve => stand.listen(0, '127.0.0.1', resolve));
            const judged = await mcpSession(run.bin, {
              env: {
                ...env,
                OCTOCODE_TYPESAFE_HOST: `http://127.0.0.1:${stand.address().port}`,
              },
              cwd: run.cwd,
            });
            let calls;
            try {
              const message = await judged.request('tools/call', {
                name: 'clasify',
                arguments: { queries: [{ ...row, preview: false }] },
              });
              const ran = data(JSON.parse(message.result.content[0].text));
              calls = Object.values(ran?.resources ?? {}).reduce(
                (sum, resource) => sum + (resource.usage?.calls ?? 0),
                0
              );
            } finally {
              await judged.close();
              stand.close();
            }
            run.check(
              'preview prices the packed plan the run sends, its ceiling within maxRequests',
              normal?.requestsPlanned >= 1 &&
                calls === normal.requestsPlanned &&
                received.length === calls &&
                normal.requestsCeiling >= normal.requestsPlanned &&
                normal.requestsCeiling < 40 &&
                tight?.requestsPlanned === normal.requestsPlanned &&
                tight.requestsCeiling <= 1 &&
                loose?.requestsCeiling === normal.requestsCeiling,
              {
                plans: [normal, tight, loose].map(p => [
                  p?.requestsPlanned,
                  p?.requestsCeiling,
                ]),
                calls,
                received: received.length,
              }
            );
          }
          if (mode === 'alone') {
            const { content, ...row } = example.queries[0];
            const bad = await call({
              queries: [
                {
                  ...row,
                  source: { tool: 'localFetch', query: { path: 'a.txt' } },
                },
              ],
            });
            run.check(
              'disabled reader repair names content and omits an unusable example',
              Boolean(content) &&
                text(bad).includes('content instead') &&
                !text(bad).includes('Example:'),
              text(bad).slice(0, 300)
            );
          }
        } finally {
          await session.close();
        }
      }
      const preview = run.cli('clasify', query, {
        env: { ...run.env, OCTOCODE_TYPESAFE_KEY: key },
      }).reply;
      const body = text(preview);
      run.check(
        'a preview keeps every row of the evidence',
        body.includes('constructor') &&
          (body.match(/row \d+/g) ?? []).length === 105,
        body.slice(0, 300)
      );
      run.check(
        'a preview bills nothing',
        !/"usage"|"costUsd"|"billed"/.test(body),
        body.slice(0, 300)
      );
    },
  ],
  [
    'graph',
    'graphBuild and graphQuery on the CLI',
    async run => {
      const cli = path.join(
        ROOT,
        'packages',
        'octocode-graph',
        'bin',
        'octocode-graph.mjs'
      );
      if (
        !fs.existsSync(
          path.join(ROOT, 'packages', 'octocode-graph', 'dist', 'cli.js')
        )
      )
        return run.unverified('graph tools', 'octocode-graph is not built');
      const graph = (tool, input) => {
        const ran = spawnSync(
          process.execPath,
          [cli, tool, JSON.stringify(input), '--json'],
          {
            cwd: run.cwd,
            env: { ...run.env, OCTOCODE_NATIVE_BIN: run.bin },
            encoding: 'utf8',
            maxBuffer: 2 ** 28,
          }
        );
        try {
          return JSON.parse(ran.stdout);
        } catch {
          return { unparsed: (ran.stdout + ran.stderr).slice(0, 1500) };
        }
      };
      const built = graph('graphBuild', { queries: [{ path: 'sem' }] });
      if (!run.check('graphBuild builds the folder', !errorOf(built), built))
        return;
      const dependents = graph('graphQuery', {
        queries: [
          { operation: 'dependents', path: 'sem', target: 'sem/core.js' },
        ],
      });
      const importers = EXPECT.semImports
        .filter(([, to]) => to === 'core.js')
        .map(([from]) => from);
      run.check(
        'dependents of core.js are its importers',
        importers.every(file => text(dependents).includes(file)),
        { want: importers, got: text(dependents).slice(0, 400) }
      );
      const cycles = graph('graphQuery', {
        queries: [{ operation: 'cycles', path: 'sem' }],
      });
      run.check(
        'cycles finds the one import cycle',
        EXPECT.semCycle.every(file => text(cycles).includes(file)),
        text(cycles).slice(0, 400)
      );
    },
  ],
];

export { LOCAL, GITHUB, known };
