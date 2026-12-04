// Surface and settings: what each configuration lists over MCP, the output contracts, the instructions, the
// read default, and the opt-in tools (clasify without billing, the graph package's CLI).
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { data, errorOf, mcpSession } from './harness.mjs';
import { EXPECT } from './fixtures.mjs';
import { ROOT } from '../lib/workspaces.mjs';

const LOCAL = [
  'astSearch',
  'localFetch',
  'localSearch',
  'lspSearch',
  'structureSearch',
];
const GITHUB = [
  'ghGetFileContent',
  'ghGetHistoryItem',
  'ghSearchCode',
  'ghSearchHistory',
  'ghSearchRepo',
  'ghStructure',
];
const text = value => JSON.stringify(value);

/** The tools an MCP session lists, and its instructions, under `extra` settings. */
async function listing(run, extra) {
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
    const tools = (await session.request('tools/list', {})).result.tools
      .map(tool => tool.name)
      .sort();
    return { tools, instructions: session.init.result?.instructions ?? '' };
  } finally {
    await session.close();
  }
}

/** Every tool name the binary knows (the CLI lists them all). */
function known(run) {
  const reply = run.cli('schema', {}).reply;
  const names =
    text(reply).match(
      /"(gh[A-Z]\w+|local[A-Z]\w+|structureSearch|astSearch|lspSearch|artifactSearch|securityCheck|clasify)"/g
    ) ?? [];
  return [...new Set(names.map(name => name.slice(1, -1)))].sort();
}

export const surfaceCases = [
  [
    'surface',
    'presets and enable flags',
    async run => {
      const local = await listing(run, { OCTOCODE_TOOLS_PRESET: 'local' });
      run.check(
        'preset local lists the five local tools',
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
      for (const [name, session] of Object.entries({
        local,
        github,
        full,
        external,
      })) {
        const named = [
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
        ].filter(tool =>
          new RegExp(`\\b${tool}\\b`).test(session.instructions)
        );
        run.check(
          `${name}: instructions name only listed tools`,
          named.every(tool => session.tools.includes(tool)),
          named.filter(tool => !session.tools.includes(tool))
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
    'output contracts and the read default',
    async run => {
      const tools = (await run.mcp.request('tools/list', {})).result.tools;
      for (const tool of tools) {
        const resource = await run.mcp.request('resources/read', {
          uri: `octocode://contract/output/${tool.name}`,
        });
        const cli = spawnSync(
          run.bin,
          ['schema', tool.name, '--view', 'output', '--json'],
          { cwd: run.cwd, env: run.env, encoding: 'utf8' }
        );
        let same = false;
        try {
          same =
            text(JSON.parse(resource.result.contents[0].text)) ===
            text(JSON.parse(cli.stdout));
        } catch {
          same = false;
        }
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
      // The key as the repository's scripts read it: process, then the home .env.
      const { getKey } = await import('@octocodeai/config');
      const key = getKey('OCTOCODE_TYPESAFE_KEY').value;
      if (!key)
        return run.unverified(
          'clasify preview',
          'no OCTOCODE_TYPESAFE_KEY in the process or the home .env'
        );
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
