// V5: node selectors.mjs <native binary> <all|standard> <new output directory>
// Local replies stay in raw.json. The portable checks are in selectors.json.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import {
  data,
  environment,
  mcpSession,
  sha256,
} from '../../../../skills-dev/octocode-dev/scripts/e2e/harness.mjs';
import { evidence } from '../../../../skills-dev/octocode-dev/scripts/e2e/mcp-evidence.mjs';

const [, , binary, mode, destination] = process.argv;
assert(
  ['all', 'standard'].includes(mode) && destination,
  'usage: selectors.mjs <binary> <all|standard> <new directory>'
);
const bin = resolve(binary);
const out = resolve(destination);
const cwd = join(out, 'work');
const home = join(out, 'home');
const tmp = join(out, 'tmp');
mkdirSync(out);
for (const directory of [cwd, home, tmp]) mkdirSync(directory);
const env = environment({ home, work: cwd, tmp, extra: { HOME: home } });
const fixtures = {
  bash: ['sh', 'leaf() { echo 1; }\nentry() { leaf; }'],
  php: [
    'php',
    '<?php\nfunction leaf(){return 1;}\nfunction entry(){return leaf();}',
  ],
  kotlin: ['kt', 'fun leaf(): Int = 1\nfun entry(): Int = leaf()'],
  powershell: ['ps1', 'function leaf { return 1 }\nfunction entry { leaf }'],
};
for (const [parser, [ext, source]] of Object.entries(fixtures)) {
  for (const [dir, type] of [
    ['auto', ext],
    ['mapped', 'probe'],
  ]) {
    const path = join(cwd, parser, dir);
    mkdirSync(path, { recursive: true });
    writeFileSync(join(path, `code.${type}`), `${source}\n`);
  }
}
const cli = args => {
  const proc = spawnSync(bin, [...args, '--json'], {
    cwd,
    env,
    encoding: 'utf8',
  });
  if (proc.error) throw proc.error;
  assert(proc.stdout, proc.stderr);
  return JSON.parse(proc.stdout);
};
const checks = [];
const raw = [];
const enabled = mode === 'all';
const capabilities = cli(['schema', '--view', 'full']).grammarCapabilities;
const mcp = await mcpSession(bin, { cwd, env });
async function check(surface, parser, feature, run) {
  const row = { surface, parser, feature, pass: false };
  try {
    await run();
    row.pass = true;
  } catch (error) {
    row.failure = error.message;
    process.exitCode = 1;
  }
  checks.push(row);
  process.stdout.write(`${JSON.stringify(row)}\n`);
}
async function call(surface, tool, input) {
  let reply;
  if (surface === 'cli') {
    reply = cli([
      ...(tool === 'graphBuild' ? ['__graph'] : []),
      tool,
      JSON.stringify(input),
    ]);
  } else {
    const message = await mcp.request('tools/call', {
      name: tool,
      arguments: input,
    });
    reply =
      message.error ??
      evidence(tool, JSON.parse(message.result.content[0].text), input);
  }
  raw.push({ surface, tool, input, reply });
  return reply;
}
async function outline(surface, query) {
  const pages = [];
  const seen = new Set();
  let input = { queries: [{ operation: 'symbols', ...query }] };
  while (input) {
    const reply = await call(surface, 'structureSearch', input);
    pages.push(data(reply));
    if (!reply.next) break;
    assert.equal(reply.next.tool, 'structureSearch');
    input = reply.next.input;
    assert(input.cursor && !seen.has(input.cursor), 'invalid continuation');
    seen.add(input.cursor);
  }
  return pages;
}
const symbols = pages =>
  pages.flatMap(
    page => page.symbols ?? page.files?.flatMap(file => file.symbols) ?? []
  );
const refused = (row, reason) => {
  assert(row.error || row.message, 'expected a refusal');
  assert.match(JSON.stringify(row), reason);
};
const graph = async query =>
  data(await call('cli', 'graphBuild', { queries: [query] }));
const glob = ['*.probe'];
try {
  const listed = (await mcp.request('tools/list', {})).result.tools.map(
    t => t.name
  );
  assert(listed.includes('structureSearch'));
  // Native graphBuild is a CLI command. The saved graph MCP has its own build_graph.
  assert(!listed.includes('graphBuild'));
  for (const [parser, [ext]] of Object.entries(fixtures)) {
    const path = `${parser}/mapped`;
    const file = `${path}/code.probe`;
    const typed = `${parser}/auto`;
    const parserGlobs = { [parser]: glob };
    const overlap = enabled
      ? { ...parserGlobs, javascript: glob }
      : { javascript: glob, typescript: glob };
    await check('cli', parser, 'capability', () => {
      const present = capabilities.some(
        g => g.extensions.includes(ext) && g.graphFacts && g.signatureOutline
      );
      assert.equal(present, enabled);
    });
    for (const surface of ['cli', 'mcp']) {
      await check(surface, parser, 'single and directory', async () => {
        const auto = await outline(surface, { path: `${typed}/code.${ext}` });
        const single = await outline(surface, { path: file, parser });
        const dir = await outline(surface, { path, parserGlobs, limit: 1 });
        if (!enabled) {
          refused(auto[0], /languageUnsupported|omits the optional/);
          refused(single[0], /languageUnsupported|omits the optional/);
          refused(
            dir[0],
            /registered grammar|languageUnsupported|omits the optional/
          );
          return;
        }
        assert.equal(symbols(auto).length, 2);
        assert.deepEqual(symbols(single), symbols(auto));
        assert(dir.length > 1, 'missing pagination');
        assert.deepEqual(symbols(dir), symbols(auto));
      });
      await check(surface, parser, 'overlap', async () => {
        const pages = await outline(surface, { path, parserGlobs: overlap });
        assert.equal(pages[0].filesSkipped, 1);
        assert.match(JSON.stringify(pages), /ambiguousParser/);
        assert.deepEqual(symbols(pages), []);
      });
    }
    await check('cli', parser, 'graphBuild', async () => {
      const mapped = await graph({ path, parserGlobs });
      if (!enabled) {
        refused(
          mapped,
          /registered grammar|languageUnsupported|omits the optional/
        );
        return;
      }
      const auto = await graph({ path: typed });
      assert.equal(mapped.scan?.filesScanned, 1);
      assert.equal(mapped.counts?.nodesByKind?.symbol, 2);
      assert.equal(mapped.linkage?.linked, 1);
      assert.deepEqual(mapped.counts, auto.counts);
      assert.deepEqual(mapped.linkage, auto.linkage);
    });
    await check('cli', parser, 'graph overlap', async () => {
      const result = await graph({ path, parserGlobs: overlap });
      assert.equal(result.scan?.filesScanned, 0);
      assert.equal(result.scan?.filesSkipped, 1);
      assert.equal(result.diagnostics?.['scan-skip'], 1);
    });
  }
  const path = 'bash/mapped';
  const parserGlobs = { unknown: glob };
  for (const surface of ['cli', 'mcp']) {
    for (const query of [
      { path: `${path}/code.probe`, parser: 'unknown' },
      { path, parserGlobs },
    ]) {
      await check(
        surface,
        'unknown',
        query.parser ? 'single' : 'globs',
        async () => {
          refused((await outline(surface, query))[0], /invalid|parser/i);
        }
      );
    }
  }
  await check('cli', 'unknown', 'graphBuild', async () => {
    refused(await graph({ path, parserGlobs }), /invalid|parser/i);
  });
} finally {
  const closed = await mcp.close();
  writeFileSync(join(out, 'raw.json'), `${JSON.stringify(raw, null, 2)}\n`);
  writeFileSync(
    join(out, 'selectors.json'),
    `${JSON.stringify(
      { mode, sha256: sha256(bin), closed, checks },
      null,
      2
    )}\n`
  );
  assert(closed, 'MCP failed to shut down');
}
