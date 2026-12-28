// node packages/octocode-benchmark/results/lsp-latency/grammars.mjs [native-binary]
// Exercise a build with all grammars on both surfaces without installing or running servers.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {
  environment,
  Run,
  mcpSession,
  rows,
  runDirectory,
} from '../../../../skills-dev/octocode-dev/scripts/e2e/harness.mjs';

// Independent examples keyed by structureSearch parser. Require a real named node,
// an exact declaration match and an outline, so text-only recovery cannot pass.
const samples = {
  typescript: [
    'function_declaration',
    'function Probe(): number { return 1; }',
  ],
  tsx: ['function_declaration', 'function Probe() { return <div />; }'],
  javascript: ['function_declaration', 'function Probe() { return 1; }'],
  python: ['function_definition', 'def Probe(): return 1'],
  go: ['function_declaration', 'package sample\nfunc Probe() {}'],
  rust: ['function_item', 'fn Probe() {}'],
  java: ['class_declaration', 'public class Probe {}'],
  c: ['function_definition', 'int Probe(void) { return 1; }'],
  asm: ['label', 'Probe:\n  ret'],
  scala: ['object_definition', 'object Probe {}'],
  cpp: ['class_specifier', 'class Probe {};'],
  cuda: ['function_definition', '__global__ void Probe() {}'],
  csharp: ['class_declaration', 'namespace Example { public class Probe {} }'],
  bash: ['function_definition', 'Probe() { :; }'],
  php: ['function_definition', '<?php function Probe() {}'],
  powershell: ['function_statement', 'function Probe { return 1 }'],
  kotlin: ['function_declaration', 'fun Probe() = 1'],
};

const bin = process.argv[2]
  ? path.resolve(process.argv[2])
  : (
      await import('../../../octocode-mcp/dist/native.js')
    ).resolveInstalledNativeBin();
assert.ok(bin, 'Build the native CLI or provide its path');
const {
  dir: root,
  home,
  work,
  tmp,
} = runDirectory(`grammar-smoke-${randomUUID()}`);
let session;
try {
  fs.mkdirSync(path.join(work, '.git'));
  const env = environment({
    work,
    home,
    tmp,
    extra: {
      OCTOCODE_STORAGE_MODE: 'memory',
      OCTOCODE_LSP_AUTO_INSTALL: 'off',
      OCTOCODE_LSP_PREWARM: 'off',
    },
  });
  const options = { cwd: work, env, encoding: 'utf8' };
  process.stdout.write(execFileSync(bin, ['--version'], options));
  const schema = (...args) =>
    JSON.parse(execFileSync(bin, ['schema', ...args, '--json'], options));
  const { grammarCapabilities, tools } = schema('--view', 'full');
  const { querySchema } = schema('structureSearch');
  const { parser: field } = querySchema.properties;
  const declared = field.$ref
    ? querySchema.$defs[field.$ref.split('/').at(-1)]
    : field;
  assert.deepEqual([...declared.enum].sort(), Object.keys(samples).sort());
  const factsOnly = grammarCapabilities.filter(g => !g.structuralSearch);
  assert.deepEqual(factsOnly.flatMap(g => g.extensions).sort(), [
    'sql',
    'svelte',
    'vue',
  ]);
  for (const g of factsOnly) {
    assert.ok(g.graphFacts && !g.syntaxTree && !g.signatureOutline, g.language);
  }
  const parserIds = new Map([
    ['typescriptreact', 'tsx'],
    ['shellscript', 'bash'],
  ]);
  const inventory = grammarCapabilities
    .filter(g => g.structuralSearch)
    .map(
      ({
        languageId,
        extensions,
        structuralSearch,
        syntaxTree,
        signatureOutline,
      }) => {
        const parser = parserIds.get(languageId) ?? languageId;
        assert.ok(
          structuralSearch &&
            syntaxTree &&
            signatureOutline &&
            extensions.length,
          parser
        );
        return { parser, languageId, extensions };
      }
    );
  assert.deepEqual(
    inventory.map(entry => entry.parser).sort(),
    Object.keys(samples).sort()
  );
  const languageServers = {};
  for (const { parser, languageId, extensions } of inventory) {
    for (const ext of extensions) {
      fs.writeFileSync(
        path.join(work, `Probe.${ext}`),
        `${samples[parser][1]}\n`,
        { flag: 'wx' }
      );
      languageServers[`.${ext}`] = {
        command: path.join(root, 'absent'),
        languageId,
      };
    }
  }
  fs.writeFileSync(
    path.join(home, 'lsp-servers.json'),
    JSON.stringify({ languageServers })
  );
  session = await mcpSession(bin, options);

  // Reuse the e2e reader for schema replay, parity, exit codes and MCP errors.
  const run = new Run({ bin, env, cwd: work, mcp: session });
  async function call(name, queries) {
    const max = tools.find(tool => tool.name === name).maxQueries;
    assert.ok(Number.isInteger(max) && max > 0);
    const result = [];
    await run.case(name, 'grammars', async () => {
      for (let i = 0; i < queries.length; i += max) {
        const batch = queries.slice(i, i + max);
        const reply = await run.call(name, { queries: batch });
        assert.equal(reply.results.length, batch.length);
        assert.equal(reply.responsePagination, undefined);
        result.push(...rows(reply));
      }
    });
    for (const [label, check] of Object.entries(run.cases.at(-1).checks)) {
      assert.ok(check.ok, `${label} ${check.evidence}`);
    }
    return result;
  }

  for (const { parser, extensions } of inventory) {
    const [kind, content] = samples[parser];
    const file = `Probe.${extensions[0]}`;
    for (const source of [{ parser, content }, { path: file }]) {
      const [tree, match] = await call('structureSearch', [
        { operation: 'syntaxTree', ...source },
        { operation: 'match', ...source, rule: { kind } },
      ]);
      assert.ok(
        tree.nodes?.some(node => node.includes(` ${kind} `)),
        JSON.stringify({ parser, tree })
      );
      assert.ok(!tree.nodes.some(node => node.includes('ERROR')), parser);
      assert.equal(match.matchCount, 1, parser);
      assert.match(match.files[0].matches[0], /\bProbe\b/);
    }
    const outlines = await call(
      'structureSearch',
      extensions.map(ext => ({
        operation: 'symbols',
        path: `Probe.${ext}`,
      }))
    );
    for (const [i, outline] of outlines.entries()) {
      assert.ok(
        outline.symbols?.some(symbol => /\bProbe\b/.test(symbol)),
        JSON.stringify({ ext: extensions[i], outline })
      );
    }
    const [fallback] = await call('lspSearch', [
      { operation: 'documentSymbols', path: file },
    ]);
    assert.equal(fallback.lsp?.level, 'syntax', JSON.stringify(fallback));
    assert.ok(
      fallback.symbols?.some(symbol => /\bProbe\b/.test(symbol)),
      JSON.stringify(fallback)
    );
    process.stdout.write(
      `${parser} tree, match, syntax fallback and outlines for ${extensions.join(', ')}\n`
    );
  }
  for (const ext of factsOnly.flatMap(g => g.extensions)) {
    const file = `Probe.${ext}`;
    const source =
      ext === 'sql'
        ? 'CREATE TABLE Probe (id int);'
        : '<script>function Probe(){}</script>';
    fs.writeFileSync(path.join(work, file), source);
    const [symbols, tree] = await call('structureSearch', [
      { operation: 'symbols', path: file },
      { operation: 'syntaxTree', path: file },
    ]);
    assert.equal(symbols.errorCode, 'symbolsUnsupported', ext);
    assert.equal(tree.errorCode, 'capabilityUnavailable', ext);
    process.stdout.write(`${ext} graph facts only\n`);
  }
  for (const [ext, source] of [
    ['css', '/* discard */ .Probe   { color:  yellow; }'],
    ['scss', '$hue: yellow; /* discard */ .Probe  { color: $hue; }'],
    ['unknown', 'Probe {}'],
  ]) {
    const file = `Probe.${ext}`;
    fs.writeFileSync(path.join(work, file), source);
    const [unsupported] = await call('structureSearch', [
      { operation: 'syntaxTree', path: file },
    ]);
    assert.equal(unsupported.errorCode, 'languageRequired');
    if (ext === 'unknown') {
      const [missing] = await call('lspSearch', [
        { operation: 'documentSymbols', path: file },
      ]);
      assert.equal(missing.errorCode, 'serverUnavailable');
      assert.equal(missing.lsp.level, 'text');
    } else {
      const [compact] = await call('localFetch', [
        { view: 'compact', path: file },
      ]);
      assert.equal(compact.minified, true);
      assert.equal(
        compact.content.replace(/^1:|\s/g, ''),
        source.replace('/* discard */', '').replace(/\s/g, '')
      );
    }
    process.stdout.write(
      `${ext} ${ext === 'unknown' ? 'unsupported' : 'compact only'}\n`
    );
  }
} finally {
  const closed = await session?.close();
  fs.rmSync(root, { recursive: true, force: true });
  assert.notEqual(closed, false, 'MCP session did not exit cleanly');
}
