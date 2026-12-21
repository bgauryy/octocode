// Surface and settings: what each configuration lists over MCP, the output contracts, the instructions, the
// read default, and the opt-in tools (clasify without billing, the graph package's CLI).
import { spawnSync } from 'node:child_process';
import http from 'node:http';
import { isDeepStrictEqual } from 'node:util';
import { TOOL_DEFINITIONS, toolPackage } from '@octocodeai/config/schema';
import { data, mcpSession, querySchemaDifferences } from './harness.mjs';
import { EXPECT, FILES, linesOf } from './fixtures.mjs';
import { graphCli, ready, SEM_SOURCES } from './graph-map.mjs';

const MCP_TOOLS = Object.keys(TOOL_DEFINITIONS)
  .filter(name => toolPackage(name) === 'octocode-mcp')
  .sort();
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
async function listing(run, extra, checkContracts = false) {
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
      const refusal = data(JSON.parse(result.content[0].text));
      run.check(
        'directory refusal offers no disabled tool',
        result.isError === true &&
          refusal.errorCode === 'notAFile' &&
          refusal.errorClass === 'correctInput' &&
          (refusal.related ?? []).every(lead => lead.tool === 'localFetch'),
        refusal
      );
    }
    // Hosts may ignore schema conditionals. Check native admission too,
    // even for opt-in tools. Neither refusal may invoke a provider.
    if (checkContracts) {
      const resources = (await session.request('resources/list', {})).result
        .resources;
      const prefix = 'octocode://contract/output/';
      const advertised = resources
        .filter(r => r.uri.startsWith(prefix))
        .map(r => r.uri.slice(prefix.length))
        .sort();
      run.check(
        'every enabled tool advertises an output reference',
        isDeepStrictEqual(advertised, listed.map(t => t.name).sort()),
        advertised
      );
      for (const tool of listed) {
        const resource = await session.request('resources/read', {
          uri: `octocode://contract/output/${tool.name}`,
        });
        // Both are the text an agent reads, not JSON.
        const cli = spawnSync(
          run.bin,
          ['schema', tool.name, '--view', 'output'],
          { cwd: run.cwd, env, encoding: 'utf8' }
        );
        const served = resource.result?.contents?.[0]?.text;
        const same =
          cli.status === 0 && !!served && served === cli.stdout.trimEnd();
        run.check(
          `${tool.name}: output contract resource equals schema --view output`,
          same,
          tool.name
        );
      }
      for (const { name, inputSchema } of listed) {
        const cliSchema = spawnSync(run.bin, ['schema', name, '--json'], {
          cwd: run.cwd,
          env,
          encoding: 'utf8',
        });
        const definition = JSON.parse(cliSchema.stdout);
        const diff = querySchemaDifferences(
          definition.querySchema,
          inputSchema
        );
        run.check(
          `${name}: CLI and MCP agree on the full query schema`,
          cliSchema.status === 0 && definition.name === name && !diff.length,
          diff
        );
        // Bad envelopes must stop before dispatch. Derive the boundary
        // from the exposed schema, including single-query tools.
        const max = inputSchema.properties.queries.maxItems;
        for (const [kind, input, field] of [
          ['empty', {}],
          ['mixed', { queries: [], cursor: 'opaque' }],
          ['empty batch', { queries: [] }, 'queries'],
          ['non-object row', { queries: [null] }, 'queries'],
          [
            'oversized batch',
            { queries: Array(max + 1).fill(null) },
            'queries',
          ],
          ['invalid cursor', { cursor: [] }, 'cursor'],
        ]) {
          const { result } = await session.request('tools/call', {
            name,
            arguments: input,
          });
          const cli = run.cli(name, input, { env });
          const mcp = JSON.parse(result.content[0].text);
          run.check(
            `${name}: both clients reject ${kind} input and name the correction`,
            result.isError === true &&
              cli.status > 0 &&
              [cli.reply, mcp].every(
                r =>
                  r.errorCode === 'invalidInput' &&
                  r.errorClass === 'correctInput' &&
                  !r.next &&
                  (field
                    ? r.error?.includes(field)
                    : r.error?.includes('queries') &&
                      r.error?.includes('cursor'))
              ),
            { cli, mcp }
          );
        }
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
            !materializeRow.path &&
            materializeRow.error?.includes('persistent'),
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
        const unlisted = MCP_TOOLS.filter(
          tool => !session.tools.includes(tool)
        );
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
      }
    },
  ],
  [
    'surface',
    'tool discovery, input validation, output contracts and one-tool allowlists',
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
        'Keyed full and CLI expose the registered MCP tools',
        isDeepStrictEqual(names, MCP_TOOLS) && text(names) === text(full.tools),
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
    'the default read configuration',
    async run => {
      const shown = spawnSync(
        run.bin,
        ['config', 'get', 'output.minifyDefault', '--json'],
        { cwd: run.cwd, env: run.env, encoding: 'utf8' }
      ).stdout;
      run.check(
        'minifyDefault is false by default',
        JSON.parse(shown).value === false,
        shown.slice(0, 300)
      );
    },
  ],
  [
    'clasify',
    'key refusal, model catalog, previews and loopback evaluation',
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
            const keyed = run.inSession(session, { env, tools });
            // Include the opt-in tool's actual schema in the selector gate.
            run.tools = [...run.tools.filter(t => t.name !== tool.name), tool];
            const preview = await keyed.call('clasify', query);
            const selection = data(preview).preview?.selection;
            run.check(
              'a preview preserves the complete input without billing',
              isDeepStrictEqual(selection?.content, query.queries[0].content) &&
                !/"usage"|"costUsd"|"billed"/.test(text(preview)),
              data(preview)
            );
            const previewContent = content =>
              keyed.pages(
                'clasify',
                { queries: [{ ...query.queries[0], content }] },
                { label: 'large preview' }
              );
            const large = query.queries[0].content.rows.map(
              line => `${line} ${'🦀'.repeat(60)}`
            );
            const scalar = large.join('\n');
            const parts = await previewContent(scalar);
            run.check(
              'a large preview pages text without losing Unicode or billing',
              parts.length > 1 &&
                parts
                  .map(page => data(page).preview?.selection?.content)
                  .join('') === scalar &&
                parts.every(page => !data(page).usage),
              { pages: parts.length }
            );
            // This is arbitrary user JSON, with no declared collection paths.
            const content = { rows: large };
            const [opaque] = await previewContent(content);
            run.check(
              'an indivisible structured preview is preserved and disclosed',
              opaque.oversized === true &&
                !opaque.next &&
                isDeepStrictEqual(
                  data(opaque).preview?.selection?.content,
                  content
                ),
              { oversized: opaque.oversized, hasNext: !!opaque.next }
            );
            const local = path => ({ tool: 'localFetch', query: { path } });
            const resources = {
              first: local('local/tree/parent/child/a.txt'),
              second: local('local/tree/parent/b.txt'),
            };
            const row = {
              operation: 'evaluate',
              questions: {
                containsA: {
                  type: 'noul',
                  instructions: 'Does the file contain a?',
                },
              },
              preview: true,
              resources,
            };
            const plan = async maxRequests =>
              data(await call({ queries: [{ ...row, maxRequests }] })).preview;
            const inspect = async (view, operation = row.operation) =>
              data(
                await keyed.call('clasify', {
                  queries: [{ ...row, operation, view }],
                })
              ).preview;
            const normal = await inspect('summary');
            const inspected = await inspect('details');
            const sections = await inspect('summary', 'sections');
            const scope = normal?.selection?.scope;
            const captured = inspected?.selection?.captured;
            run.check(
              'sections plans a unit for every section in the selected files',
              sections?.requestsPlanned > 0 &&
                sections.selection?.units ===
                  Object.values(scope ?? {}).reduce(
                    (sum, item) => sum + item.sections,
                    0
                  ),
              sections
            );
            run.check(
              'summary shows scope without bodies and details shows both captures',
              Object.entries(resources).every(([id, resource]) => {
                const file = resource.query.path;
                const units = captured?.[id]?.content?.units ?? {};
                return (
                  scope?.[id]?.lines === linesOf(file).length &&
                  Object.values(units)
                    .map(unit => unit.text)
                    .join('') === FILES[file]
                );
              }) &&
                !normal.selection.captured &&
                normal.requestsPlanned === inspected.requestsPlanned &&
                normal.requestsCeiling === inspected.requestsCeiling &&
                normal.inputTokensAtMost === inspected.inputTokensAtMost,
              [normal?.selection?.scope, inspected?.requestsPlanned]
            );
            const unresolved = await keyed.call('clasify', {
              queries: [
                {
                  ...row,
                  resources: { missing: local('local/data/absent.txt') },
                },
                { ...row, resources: { first: resources.first } },
              ],
            });
            const [unknown, known] = unresolved.results.map(
              result => result.data
            );
            run.check(
              'an unread resource has no price and does not suppress its valid sibling',
              unknown.preview?.selection?.resources?.missing &&
                unknown.preview.requestsPlanned === undefined &&
                unknown.warnings?.length > 0 &&
                known.preview?.requestsPlanned > 0 &&
                known.preview.selection.scope?.first?.lines ===
                  linesOf(resources.first.query.path).length,
              unresolved
            );
            const tight = await plan(1);
            const loose = await plan(40);
            // The run the preview priced, against a stand-in provider on
            // loopback that answers every question: the files' units share
            // their requests, so the run's usage.calls (stated on the first
            // resource, none on the other) is what the preview planned.
            const received = [];
            const models = [
              {
                name: 'fixture-model',
                description: 'Fixture',
                release_date: '2026-09-10T18:39:06.057655+00:00',
              },
            ];
            const stand = http.createServer(async (request, response) => {
              if (request.method === 'GET' && request.url === '/v1/models') {
                response.writeHead(200, { 'content-type': 'application/json' });
                return response.end(JSON.stringify({ models }));
              }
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
            const providerEnv = {
              ...env,
              OCTOCODE_TYPESAFE_HOST: `http://127.0.0.1:${stand.address().port}`,
            };
            let judged;
            let calls;
            try {
              judged = await mcpSession(run.bin, {
                env: providerEnv,
                cwd: run.cwd,
              });
              const client = run.inSession(judged, { env: providerEnv });
              const catalog = await client.call(
                'clasify',
                { queries: [{ operation: 'models' }] },
                {
                  invokeCli: (name, input) => client.asyncCli(name, input),
                }
              );
              run.check(
                'models returns the provider catalog',
                isDeepStrictEqual(
                  data(catalog).models,
                  models.map(({ release_date, ...model }) => ({
                    ...model,
                    releaseDate: release_date,
                  }))
                ),
                data(catalog)
              );
              const evaluate = async () => {
                const message = await judged.request('tools/call', {
                  name: 'clasify',
                  arguments: { queries: [{ ...row, preview: false }] },
                });
                return data(JSON.parse(message.result.content[0].text))
                  .resources;
              };
              const billed = results =>
                Object.values(results).reduce(
                  (sum, resource) => sum + (resource.usage?.calls ?? 0),
                  0
                );
              const ran = await evaluate();
              calls = billed(ran);
              const repeated = await evaluate();
              run.check(
                'a repeated packed evaluation preserves each answer without another provider request',
                received.length === calls &&
                  billed(repeated) === 0 &&
                  Object.keys(resources).every(
                    id =>
                      ran[id]?.answers?.containsA &&
                      isDeepStrictEqual(ran[id].answers, repeated[id]?.answers)
                  ),
                { calls, sent: received.length, repeated: billed(repeated) }
              );
            } finally {
              await judged?.close();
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
              'disabled reader refusal identifies the available content input',
              Boolean(content) &&
                data(bad).errorCode === 'invalidInput' &&
                data(bad).errorClass === 'correctInput' &&
                data(bad).error?.includes('content') &&
                !data(bad).related?.some(lead => lead.tool === 'localFetch'),
              text(bad).slice(0, 300)
            );
          }
        } finally {
          await session.close();
        }
      }
    },
  ],
  [
    'graph',
    'graphBuild and graphQuery on the CLI',
    async run => {
      if (!ready(run)) return;
      const graph = graphCli(run);
      const built = data(graph('graphBuild', { queries: [{ path: 'sem' }] }));
      if (
        !run.check(
          'graphBuild indexes the fixture sources and import edges',
          !!built.graph &&
            built.counts?.nodesByKind?.file === SEM_SOURCES.length &&
            built.counts?.edgesByKind?.imports === EXPECT.semImports.length,
          built
        )
      )
        return;
      const dependents = graph('graphQuery', {
        queries: [
          { operation: 'dependents', path: 'sem', target: 'sem/core.js' },
        ],
      });
      const importers = EXPECT.semImports
        .filter(([, to]) => to === 'core.js')
        .map(([from]) => 'sem/' + from)
        .sort();
      const result = data(dependents);
      const actual = result.rows
        ?.filter(row => row.edge === 'imports')
        .map(row => row.id)
        .sort();
      run.check(
        'dependents of core.js are its importers',
        result.graph?.id === built.graph &&
          result.target?.id === 'sem/core.js' &&
          isDeepStrictEqual(actual, importers),
        { want: importers, got: result }
      );
      const cycles = data(
        graph('graphQuery', {
          queries: [{ operation: 'cycles', path: 'sem' }],
        })
      );
      const expected = EXPECT.semCycle.map(file => 'sem/' + file).sort();
      const cycle = cycles.rows?.[0];
      run.check(
        'cycles identifies exactly the fixture cycle with a witness on each source',
        cycles.graph?.id === built.graph &&
          cycles.rows?.length === 1 &&
          isDeepStrictEqual(cycle.nodes?.toSorted(), expected) &&
          isDeepStrictEqual(
            cycle.witness?.map(site => site.from).sort(),
            expected
          ),
        cycles
      );
    },
  ],
];

export { LOCAL, GITHUB, known };
