import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import {
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  realpathSync,
  statSync,
  symlinkSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import test from 'node:test';
import { build } from 'esbuild';
import {
  memoizedGraphDigest,
  sha256,
  sha256Js,
} from '../src/runtime/paging/hash.ts';
import { freezeExecutable } from '../src/runtime/lib/pin-cli.ts';
import {
  LinkRefused,
  proposeLink,
  readProposed,
} from '../src/runtime/links-proposed.ts';
import { buildWiki, lintWiki, writeNotes } from '../src/runtime/wiki.ts';
import { checkRules, parseRules, RulesError } from '../src/runtime/rules.ts';
import { CheckError, runCheck } from '../src/runtime/check.ts';
import { safeRelativeFile } from '../src/runtime/pipeline.ts';
import { verifyPhase } from '../src/runtime/verify.ts';
import { buildSearchIndex } from '../src/runtime/search-sidecar.ts';
import { locatePositions, readSourceMap } from '../src/runtime/sourcemap.ts';
import { fakeCatalog, tempDir } from './test-tmp.mjs';

const packageRoot = fileURLToPath(new URL('..', import.meta.url));
const runtimeDir = fileURLToPath(new URL('../src/runtime/', import.meta.url));

test('sha256 matches Node OpenSSL crypto and pure-JS vectors, and memoizedGraphDigest caches O(1) until mutated', () => {
  const vectors = [
    '',
    'abc',
    'a'.repeat(55),
    'b'.repeat(56),
    'c'.repeat(64),
    'd'.repeat(1000),
    'octocode-graph 🚀 日本語 café \u0000 line\nbreak',
  ];
  for (const input of vectors) {
    const expected = createHash('sha256').update(input, 'utf8').digest('hex');
    assert.equal(sha256Js(input), expected);
    assert.equal(sha256(input), expected);
  }

  let serializeCount = 0;
  const graph = {
    section: '/repo',
    files: [{ id: 'src/a.ts' }, { id: 'src/b.ts' }],
    symbols: [],
    imports: [],
    calls: [],
  };
  const serialize = () => {
    serializeCount++;
    return JSON.stringify(graph);
  };
  const d1 = memoizedGraphDigest(graph, serialize);
  const d2 = memoizedGraphDigest(graph, serialize);
  const d3 = memoizedGraphDigest(graph, serialize);
  assert.equal(d1, d2);
  assert.equal(d2, d3);
  assert.equal(serializeCount, 1, 'unchanged graph serializes only once');

  graph.files.push({ id: 'src/c.ts' });
  const d4 = memoizedGraphDigest(graph, serialize);
  assert.notEqual(d4, d1);
  assert.equal(
    serializeCount,
    2,
    'in-place top-level array mutation invalidates digest'
  );
});

test('browser worker bundle has zero node:crypto externals while Node bundle embeds @octocodeai/config', async () => {
  const workerBundle = await build({
    absWorkingDir: packageRoot,
    entryPoints: ['src/browser/worker.ts'],
    bundle: true,
    platform: 'browser',
    format: 'esm',
    target: 'es2022',
    write: false,
    logLevel: 'silent',
  });
  const workerCode = workerBundle.outputFiles[0].text;
  assert.doesNotMatch(workerCode, /from\s*["']node:crypto["']/);

  const nodeBundle = await build({
    absWorkingDir: packageRoot,
    entryPoints: ['src/index.ts'],
    bundle: true,
    platform: 'node',
    format: 'esm',
    target: 'node24',
    external: ['octocode-mcp', '@octocodeai/octocode-mcp/*'],
    write: false,
    logLevel: 'silent',
  });
  const nodeCode = nodeBundle.outputFiles[0].text;
  assert.doesNotMatch(nodeCode, /@octocodeai\/config/);
});

test('freezeExecutable defaults under OCTOCODE_HOME/cache/pinned-cli with zero os.tmpdir() usage', async () => {
  const pinCliSource = readFileSync(
    join(runtimeDir, 'lib', 'pin-cli.ts'),
    'utf8'
  );
  assert.doesNotMatch(pinCliSource, /\btmpdir\b|\buserInfo\b/);

  const base = tempDir('graph-pin-default-home-');
  const home = join(base, 'octocode-home');
  const bin = join(base, 'fake-octocode-mcp');
  writeFileSync(bin, '#!/bin/sh\necho ok\n', { mode: 0o755 });

  const prevHome = process.env.OCTOCODE_HOME;
  process.env.OCTOCODE_HOME = home;
  try {
    const pinned = await freezeExecutable(bin);
    const expectedDir = join(realpathSync(home), 'cache', 'pinned-cli');
    assert.ok(
      realpathSync(dirname(pinned)) === expectedDir,
      `expected ${pinned} inside ${expectedDir}`
    );
    assert.ok(
      !pinned.startsWith(tmpdir()),
      `pinned executable must not live under os.tmpdir() (${pinned})`
    );
    assert.equal(statSync(pinned).mode & 0o777, 0o500);
    assert.equal(readFileSync(pinned, 'utf8'), '#!/bin/sh\necho ok\n');
  } finally {
    if (prevHome === undefined) delete process.env.OCTOCODE_HOME;
    else process.env.OCTOCODE_HOME = prevHome;
  }
});

test('proposeLink rejects ../ traversal, absolute paths, symlinks escaping root, and sensitive credential files', () => {
  const base = realpathSync(tempDir('graph-sec-links-'));
  const root = join(base, 'repo');
  const out = join(base, 'out');
  const outsideSecret = join(base, 'outside-secret.txt');
  mkdirSync(join(root, 'src'), { recursive: true });
  mkdirSync(join(root, 'certs'), { recursive: true });
  mkdirSync(out, { recursive: true });

  writeFileSync(outsideSecret, 'TOP_SECRET_OUTSIDE_LINE\n');
  writeFileSync(
    join(root, 'README.md'),
    '# Docs\nExplains `runApp` behavior.\n'
  );
  writeFileSync(
    join(root, 'src/app.ts'),
    'export function runApp() { return 1; }\n'
  );
  writeFileSync(join(root, '.env'), 'OPENAI_API_KEY=sk-secret-token-value\n');
  writeFileSync(
    join(root, 'certs/prod.pem'),
    '-----BEGIN PRIVATE KEY-----\nSECRET_PEM\n'
  );
  symlinkSync(outsideSecret, join(root, 'src/escaped-link.ts'));

  writeFileSync(
    join(out, 'data.json'),
    JSON.stringify({
      section: root,
      files: [{ id: 'src/app.ts' }],
      symbols: [
        {
          id: 'src/app.ts#runApp',
          file: 'src/app.ts',
          name: 'runApp',
          kind: 'function',
          line: 1,
          exported: true,
        },
      ],
      links: [],
    })
  );

  const validAnchorDoc = {
    path: 'README.md',
    line: 2,
    quote: 'Explains `runApp` behavior.',
  };
  const validAnchorCode = {
    path: 'src/app.ts',
    line: 1,
    quote: 'export function runApp()',
  };

  // 1. Parent traversal in endpoint / anchor
  assert.throws(
    () =>
      proposeLink(out, {
        relation: 'relates',
        source: '../outside-secret.txt',
        target: 'src/app.ts',
        claim: 'escape attempt',
        anchors: [
          {
            path: '../outside-secret.txt',
            line: 1,
            quote: 'TOP_SECRET_OUTSIDE_LINE',
          },
          validAnchorCode,
        ],
        proposedBy: 'attacker',
      }),
    err => err instanceof LinkRefused
  );

  // 2. Absolute path
  assert.throws(
    () =>
      proposeLink(out, {
        relation: 'relates',
        source: outsideSecret,
        target: 'src/app.ts',
        claim: 'abs escape attempt',
        anchors: [
          { path: outsideSecret, line: 1, quote: 'TOP_SECRET_OUTSIDE_LINE' },
          validAnchorCode,
        ],
        proposedBy: 'attacker',
      }),
    err => err instanceof LinkRefused
  );

  // 3. Symlink inside root pointing outside root
  assert.throws(
    () =>
      proposeLink(out, {
        relation: 'relates',
        source: 'src/escaped-link.ts',
        target: 'src/app.ts',
        claim: 'symlink escape attempt',
        anchors: [
          {
            path: 'src/escaped-link.ts',
            line: 1,
            quote: 'TOP_SECRET_OUTSIDE_LINE',
          },
          validAnchorCode,
        ],
        proposedBy: 'attacker',
      }),
    err => err instanceof LinkRefused
  );

  // 4. Sensitive credential files (.env, .pem)
  for (const [credPath, quote] of [
    ['.env', 'OPENAI_API_KEY=sk-secret-token-value'],
    ['certs/prod.pem', '-----BEGIN PRIVATE KEY-----'],
  ]) {
    assert.throws(
      () =>
        proposeLink(out, {
          relation: 'configures',
          source: credPath,
          target: 'src/app.ts',
          claim: 'credential read attempt',
          anchors: [{ path: credPath, line: 1, quote }, validAnchorCode],
          proposedBy: 'attacker',
        }),
      err => err instanceof LinkRefused && /credential/i.test(err.message)
    );
  }

  assert.deepEqual(readProposed(out), []);
  assert.doesNotMatch(readFileSync(join(out, 'data.json'), 'utf8'), /SECRET/);

  // Valid link still works and writes atomically under lock
  const ok = proposeLink(out, {
    relation: 'documents',
    source: 'README.md',
    target: 'src/app.ts#runApp',
    claim: 'README documents runApp',
    anchors: [validAnchorDoc, validAnchorCode],
    proposedBy: 'agent-1',
  });
  assert.equal(ok.check, 'ok');
  assert.equal(readProposed(out).length, 1);
});

test('wiki-lint rejects ../ traversal and symlinks outside root in frontmatter and notes', () => {
  const base = realpathSync(tempDir('graph-sec-wiki-'));
  const root = join(base, 'repo');
  const out = join(base, 'out');
  const outsideFile = join(base, 'outside.ts');
  mkdirSync(join(root, 'src'), { recursive: true });
  mkdirSync(out, { recursive: true });

  writeFileSync(outsideFile, 'export const secret = 42;\n');
  writeFileSync(join(root, 'src/a.ts'), 'export const a = 1;\n');
  writeFileSync(
    join(root, 'src/b.ts'),
    'import { a } from "./a";\nexport const b = a;\n'
  );
  symlinkSync(outsideFile, join(root, 'src/symlink-out.ts'));

  const D = {
    section: root,
    files: [
      {
        id: 'src/a.ts',
        label: 'src/a.ts',
        chunk: 'root',
        language: 'typescript',
        metrics: {
          pagerank: 0.6,
          betweenness: 0,
          inWeight: 1,
          outWeight: 0,
          depth: 1,
          core: 1,
          community: 0,
          cycle: null,
        },
      },
      {
        id: 'src/b.ts',
        label: 'src/b.ts',
        chunk: 'root',
        language: 'typescript',
        metrics: {
          pagerank: 0.4,
          betweenness: 0,
          inWeight: 0,
          outWeight: 1,
          depth: 0,
          core: 1,
          community: 0,
          cycle: null,
        },
      },
    ],
    symbols: [],
    imports: [
      { source: 'src/b.ts', target: 'src/a.ts', line: 1, confidence: 'high' },
    ],
    calls: [],
    fileEdges: [{ source: 'src/b.ts', target: 'src/a.ts', weight: 1 }],
    metrics: {
      communities: [
        { id: 0, label: 'src', size: 2, members: ['src/a.ts', 'src/b.ts'] },
      ],
      cycles: [],
      packages: [],
      stats: { nodes: 2, edges: 1 },
      timings: {},
      weightRule: 'default',
    },
  };
  writeFileSync(join(out, 'data.json'), JSON.stringify(D));
  const built = buildWiki({ D, out });
  const slug = built.pages[0].slug;

  writeNotes({
    out,
    slug,
    text: 'Valid `src/a.ts:1`, traversal `../outside.ts:1`, passwd `../../etc/passwd:1`, symlink `src/symlink-out.ts:1`.',
  });
  // Prepend YAML frontmatter referencing ../outside.ts
  const mdPath = join(out, 'wiki', 'pages', `${slug}.md`);
  const currentMd = readFileSync(mdPath, 'utf8');
  writeFileSync(mdPath, `---\nsources:\n  - ../outside.ts\n---\n${currentMd}`);

  const report = lintWiki({ out, root });
  const details = report.issues
    .filter(i => i.kind === 'citation-file')
    .map(i => i.detail);
  assert.ok(
    details.some(d => d.includes('../outside.ts')),
    `expected ../outside.ts rejection, got: ${JSON.stringify(details)}`
  );
  assert.ok(
    details.some(d => d.includes('../../etc/passwd')),
    `expected ../../etc/passwd rejection, got: ${JSON.stringify(details)}`
  );
  assert.ok(
    details.some(d => d.includes('src/symlink-out.ts')),
    `expected symlink rejection, got: ${JSON.stringify(details)}`
  );
  assert.ok(
    !details.some(d => d.includes('src/a.ts')),
    'contained file src/a.ts must remain valid'
  );
});

test('rules.ts rejects catastrophic ReDoS patterns and >512 char regexes, and check.ts confines baseline writes & redacts JSON errors', async () => {
  const redosPatterns = [
    '(a+)+$',
    '(.*a){10}',
    '([a-z]*)*$',
    '(?:foo|bar+)+$',
    '(\\++)+$',
    '((a+))+$',
    '(a|a)+$',
    '(a|ab)+$',
  ];
  const t0 = Date.now();
  for (const bad of redosPatterns) {
    assert.throws(
      () =>
        parseRules({
          forbidden: [{ name: 'redos', from: { path: bad }, to: {} }],
        }),
      err =>
        err instanceof RulesError &&
        /unsafe regular expression|catastrophic backtracking/.test(err.message),
      `expected ReDoS rejection for ${bad}`
    );
  }
  assert.ok(
    Date.now() - t0 < 250,
    'structural ReDoS scan must run in linear time'
  );

  assert.throws(
    () =>
      parseRules({
        forbidden: [{ name: 'long', from: { path: 'x'.repeat(513) }, to: {} }],
      }),
    err =>
      err instanceof RulesError && /exceeds 512 characters/.test(err.message)
  );

  // Legitimate group & optional group patterns continue to work
  const safeSet = parseRules({
    forbidden: [
      {
        name: 'safe-rule',
        from: { path: '^src/bc/([^/]+)/index(\\.test)?\\.ts$' },
        to: { path: '^src/bc/$1/internal\\.ts$' },
      },
    ],
  });
  const violations = checkRules(
    {
      files: [
        { id: 'src/bc/auth/index.ts' },
        { id: 'src/bc/auth/internal.ts' },
      ],
      imports: [
        {
          source: 'src/bc/auth/index.ts',
          target: 'src/bc/auth/internal.ts',
          line: 1,
          resolution: ['static-import'],
        },
      ],
      externals: [],
    },
    safeSet
  );
  assert.equal(violations.length, 1);

  // check.ts confineWriteTo + JSON error redaction
  const base = realpathSync(tempDir('graph-sec-check-'));
  const root = join(base, 'repo');
  const out = join(base, 'out');
  mkdirSync(join(root, '.octocode'), { recursive: true });
  mkdirSync(join(root, 'src'), { recursive: true });
  mkdirSync(out, { recursive: true });
  writeFileSync(join(root, 'src/a.ts'), 'export const a = 1;\n');
  writeFileSync(
    join(out, 'data.json'),
    JSON.stringify({
      section: root,
      files: [
        {
          id: 'src/a.ts',
          label: 'src/a.ts',
          chunk: 'root',
          language: 'typescript',
        },
      ],
      imports: [],
      symbols: [],
      calls: [],
    })
  );
  writeFileSync(
    join(root, '.octocode', 'graph-rules.json'),
    JSON.stringify({
      forbidden: [
        {
          name: 'no-self',
          from: { path: '^src/a\\.ts$' },
          to: { path: '^src/a\\.ts$' },
        },
      ],
    })
  );

  await assert.rejects(
    () =>
      runCheck({
        graph: out,
        baseline: join(base, 'escaped-baseline.json'),
        writeBaseline: true,
        confineWriteTo: [root, out],
      }),
    err => err instanceof CheckError && /must stay inside/.test(err.message)
  );
  assert.ok(!existsSync(join(base, 'escaped-baseline.json')));

  const nonJsonSecret = join(base, 'not-json.txt');
  writeFileSync(nonJsonSecret, 'SUPER_SECRET_RAW_TOKEN_VALUE=12345\n');
  await assert.rejects(
    () => runCheck({ graph: out, rules: nonJsonSecret }),
    err =>
      err instanceof CheckError &&
      !err.message.includes('SUPER_SECRET_RAW_TOKEN_VALUE')
  );
});

test('refreshRun preserves previous.json on unchanged no-op refreshes', async () => {
  const base = realpathSync(tempDir('graph-sec-refresh-'));
  const root = join(base, 'repo');
  const out = join(base, 'result');
  mkdirSync(join(root, 'src'), { recursive: true });
  writeFileSync(join(root, 'package.json'), '{"name":"demo"}\n');
  writeFileSync(
    join(root, 'src/a.ts'),
    "import { b } from './b';\nexport const a = b;\n"
  );
  writeFileSync(join(root, 'src/b.ts'), 'export const b = 1;\n');

  const cli = join(base, 'fake-cli.cjs');
  writeFileSync(
    cli,
    `#!/usr/bin/env node
${fakeCatalog}
const { createHash } = require('node:crypto');
const { existsSync, readFileSync, readdirSync, writeFileSync } = require('node:fs');
const { join, relative, basename } = require('node:path');
const [root, statePrefix] = [process.env.FAKE_ROOT, process.env.FAKE_STATE];
const a = process.argv.slice(2), print = v => console.log(JSON.stringify(v));
const out = data => print({ results: [{ index: 0, data }] });
const input = JSON.parse(a.find(x => x.startsWith('{')) ?? '{}'), row = input.queries?.[0] ?? {};
const snapFile = id => statePrefix + '.' + id + '.json';
const list = dir => readdirSync(dir, { recursive: true, withFileTypes: true }).filter(d => d.isFile()).map(d => relative(dir, join(d.parentPath, d.name))).filter(p => !p.startsWith('.octocode'));
const hashes = dir => Object.fromEntries(list(dir).map(p => [p, createHash('sha1').update(readFileSync(join(dir, p))).digest('hex')]));
if (a[0] === 'schema') print({ querySchema: { properties: { target: { anyOf: [{ type: 'string' }, { type: 'array', maxItems: 100 }] } } } });
else if (a[0] === 'structureSearch') { const files = list(root); out({ files: [{ [root + '/']: files }], summary: { files: files.length } }); }
else if (a[0] === 'graphBuild') {
  const h = hashes(row.path), id = 'snap-' + createHash('sha1').update(JSON.stringify(h)).digest('hex').slice(0, 12);
  writeFileSync(snapFile(id), JSON.stringify(h));
  out({ graph: id, root: row.path, counts: { nodes: 2, edges: 1 } });
} else if (row.operation === 'stale') {
  const before = existsSync(snapFile(row.graph)) ? JSON.parse(readFileSync(snapFile(row.graph), 'utf8')) : {}, now = hashes(row.path);
  const rows = [...Object.keys(before).filter(p => now[p] !== before[p]).map(p => ({ path: p, status: now[p] ? 'changed' : 'missing' })), ...Object.keys(now).filter(p => !before[p]).map(p => ({ path: p, status: 'added' }))];
  out({ graph: { id: row.graph }, rows, fresh: rows.length === 0, analysisCurrent: true });
} else if (row.operation === 'find') {
  const files = list(row.path).filter(p => p.endsWith('.ts')).toSorted();
  out({ graph: { id: row.graph }, rows: files.map(id => ({ id, kind: 'file', language: 'typescript' })) });
} else if (row.operation === 'witnesses') {
  const hasExtra = existsSync(join(row.path, 'src/b.ts')) && readFileSync(join(row.path, 'src/b.ts'), 'utf8').includes('extraSym');
  out({ graph: { id: row.graph }, rows: hasExtra ? [{ edge: 'calls', from: 'src/b.ts#extraSym', to: 'src/a.ts#a', path: 'src/b.ts', line: 2, confidence: 'high' }] : [] });
} else if (row.operation === 'symbols') {
  const files = list(row.path).filter(p => p.endsWith('.ts')).toSorted();
  out({ graph: { id: row.graph }, rows: files.flatMap(f => readFileSync(join(row.path, f), 'utf8').includes('extraSym') ? [{ id: f + '#extraSym', path: f, symbolName: 'extraSym', kind: 'function', line: 2, endLine: 2, exported: true }] : [{ id: f + '#' + basename(f, '.ts'), path: f, symbolName: basename(f, '.ts'), kind: 'variable', line: 1, endLine: 1, exported: true }]) });
} else {
  out({ graph: { id: row.graph }, rows: [], summary: { health: {}, byDetector: {} } });
}
`,
    { mode: 0o755 }
  );

  const env = {
    ...process.env,
    OCTOCODE_CLI: `${process.execPath} ${cli}`,
    FAKE_ROOT: root,
    FAKE_STATE: join(base, 'snap'),
    WORKSPACE_ROOT: root,
    OCTOCODE_HOME: join(base, 'home'),
  };

  // Initial build (v1: without extraSym)
  const b = spawnSync(
    process.execPath,
    [
      join(runtimeDir, 'commands', 'build.ts'),
      root,
      '--out',
      out,
      '--lsp',
      'off',
    ],
    { encoding: 'utf8', cwd: root, env }
  );
  assert.equal(b.status, 0, b.stderr);
  const v1Text = readFileSync(join(out, 'data.json'), 'utf8');
  assert.doesNotMatch(v1Text, /extraSym/);

  // An initial no-op gives diff a baseline without replacing a real comparison later.
  const initial = spawnSync(
    process.execPath,
    [join(runtimeDir, 'commands', 'refresh.ts'), out],
    { encoding: 'utf8', cwd: root, env }
  );
  assert.equal(initial.status, 0, initial.stderr);
  assert.equal(readFileSync(join(out, 'previous.json'), 'utf8'), v1Text);

  // Edit b.ts -> refresh #1 (v2: with extraSym; previous.json must hold v1)
  writeFileSync(
    join(root, 'src/b.ts'),
    'export const b = 1;\nexport function extraSym() {}\n'
  );
  const r1 = spawnSync(
    process.execPath,
    [join(runtimeDir, 'commands', 'refresh.ts'), out],
    { encoding: 'utf8', cwd: root, env }
  );
  assert.equal(r1.status, 0, r1.stderr);
  assert.ok(!readdirSync(out).some(name => name.endsWith('.tmp')));
  const prevAfterR1 = readFileSync(join(out, 'previous.json'), 'utf8');
  const currentAfterR1 = readFileSync(join(out, 'data.json'), 'utf8');
  assert.doesNotMatch(prevAfterR1, /extraSym/, 'previous.json holds v1');
  assert.match(currentAfterR1, /extraSym/, 'data.json holds v2');

  // No-op refresh #2 -> previous.json MUST STILL hold v1 (not overwritten by v2!)
  const r2 = spawnSync(
    process.execPath,
    [join(runtimeDir, 'commands', 'refresh.ts'), out],
    { encoding: 'utf8', cwd: root, env }
  );
  assert.equal(r2.status, 0, r2.stderr);
  const prevAfterNoop = readFileSync(join(out, 'previous.json'), 'utf8');
  assert.equal(
    prevAfterNoop,
    prevAfterR1,
    'no-op refresh must preserve previous.json'
  );
});

test('stdioWorker handles graphBuild (including streaming progress via onStderr), AbortSignal cancel frames, timeouts, id:null frames, and closeStdioWorker', () => {
  const base = realpathSync(tempDir('graph-stdio-worker-'));
  const logFile = join(base, 'stdio.log');
  const fakeWorker = join(base, 'stdio-cli.cjs');
  writeFileSync(
    fakeWorker,
    `#!/usr/bin/env node
const { appendFileSync } = require('node:fs');
const { createInterface } = require('node:readline');
const args = process.argv.slice(2);
appendFileSync(process.env.STDIO_LOG, 'spawn:' + args.join(' ') + '\\n');
if (args[0] === 'serve' && args[1] === '--stdio') {
  const rl = createInterface({ input: process.stdin, crlfDelay: Infinity });
  rl.on('line', line => {
    if (!line.trim()) return;
    const req = JSON.parse(line);
    if (req.cancel !== undefined) {
      appendFileSync(process.env.STDIO_LOG, 'cancel:' + req.cancel + '\\n');
      return;
    }
    appendFileSync(process.env.STDIO_LOG, 'stdio:' + req.tool + (req.progress ? ':progress' : '') + '\\n');
    const mode = req.input?.mode;
    if (mode === 'null-id') {
      process.stdout.write(JSON.stringify({
        id: null,
        exit: 2,
        stdout: JSON.stringify({ error: 'simulated bad frame reply' }),
        stderr: 'bad frame detail',
      }) + '\\n');
      return;
    }
    if (mode === 'hang') {
      // Intentionally never reply so AbortSignal / timeout handles it.
      return;
    }
    if (req.progress) {
      process.stdout.write(JSON.stringify({
        id: req.id,
        progress: 'progress-line-1',
      }) + '\\n');
    }
    process.stdout.write(JSON.stringify({
      id: req.id,
      exit: 0,
      stdout: JSON.stringify({ results: [{ index: 0, data: { tool: req.tool, via: 'stdio' } }] }),
      stderr: '',
    }) + '\\n');
  });
  rl.on('close', () => {
    appendFileSync(process.env.STDIO_LOG, 'closed\\n');
    process.exit(0);
  });
} else {
  const tool = args[0] === '__graph' ? args[1] : args[0];
  appendFileSync(process.env.STDIO_LOG, 'exec:' + tool + '\\n');
  process.stderr.write('exec-progress-line\\n');
  process.stdout.write(JSON.stringify({ results: [{ index: 0, data: { tool, via: 'execFile' } }] }) + '\\n');
}
`,
    { mode: 0o755 }
  );

  const probeScript = join(base, 'probe.mjs');
  const libUrl = new URL('../src/runtime/lib.ts', import.meta.url).href;
  writeFileSync(
    probeScript,
    `import assert from 'node:assert/strict';
import { closeStdioWorker, octocode } from ${JSON.stringify(libUrl)};

// 1. graphBuild without onStderr goes over persistent serve --stdio
const buildRes = await octocode(['graphBuild', '--json', JSON.stringify({ queries: [{ path: '.' }] })]);
assert.equal(buildRes.results[0].data.tool, 'graphBuild');
assert.equal(buildRes.results[0].data.via, 'stdio');

// 2. graphBuild WITH onStderr ALSO runs over warm serve --stdio and streams progress frames
const stderrLines = [];
const streamRes = await octocode(
  ['graphBuild', '--json', JSON.stringify({ queries: [{ path: '.' }] })],
  { onStderr: line => stderrLines.push(line) }
);
assert.equal(streamRes.results[0].data.via, 'stdio');
assert.deepEqual(stderrLines, ['progress-line-1']);

// 2b. OCTOCODE_GRAPH_STDIO=0 cleanly falls back to one-shot execFile with live stderr
process.env.OCTOCODE_GRAPH_STDIO = '0';
const execLines = [];
const execRes = await octocode(
  ['graphBuild', '--json', JSON.stringify({ queries: [{ path: '.' }] })],
  { onStderr: line => execLines.push(line) }
);
assert.equal(execRes.results[0].data.via, 'execFile');
assert.deepEqual(execLines, ['exec-progress-line']);
process.env.OCTOCODE_GRAPH_STDIO = '1';

// 3. id: null error frame rejects immediately without hanging and keeps worker usable
await assert.rejects(
  () => octocode(['graphQuery', '--json', JSON.stringify({ mode: 'null-id' })]),
  /simulated bad frame reply/
);
const afterNull = await octocode(['graphQuery', '--json', JSON.stringify({ mode: 'ok' })]);
assert.equal(afterNull.results[0].data.via, 'stdio');

// 4. AbortSignal cancels an inflight stdio request via {"cancel": id} without killing the worker
const ac = new AbortController();
setTimeout(() => ac.abort(new Error('caller-cancelled')), 30);
await assert.rejects(
  () => octocode(['lspSearch', '--json', JSON.stringify({ mode: 'hang' })], { signal: ac.signal }),
  /caller-cancelled/
);

// 5. Timeout rejects and recycles a wedged stdio worker when no other call is active
await assert.rejects(
  () => octocode(['lspSearch', '--json', JSON.stringify({ mode: 'hang' })], { timeout: 50 }),
  /timed out/
);
const recovered = await octocode(['localSearch', '--json', JSON.stringify({ mode: 'ok' })]);
assert.equal(recovered.results[0].data.via, 'stdio');

// 6. closeStdioWorker cleanly closes stdin and lets child exit
await closeStdioWorker();
`
  );

  const run = spawnSync(process.execPath, [probeScript], {
    encoding: 'utf8',
    env: {
      ...process.env,
      OCTOCODE_CLI: `${process.execPath} ${fakeWorker}`,
      OCTOCODE_GRAPH_STDIO: '1',
      OCTOCODE_HOME: join(base, 'home'),
      STDIO_LOG: logFile,
    },
  });
  assert.equal(run.status, 0, run.stderr || run.stdout);
  const log = readFileSync(logFile, 'utf8').trim().split('\n');
  assert.ok(
    log.includes('stdio:graphBuild'),
    `expected stdio:graphBuild in ${log.join(', ')}`
  );
  assert.ok(
    log.includes('stdio:graphBuild:progress'),
    `expected stdio:graphBuild:progress for onStderr in ${log.join(', ')}`
  );
  assert.ok(
    log.includes('exec:graphBuild'),
    `expected exec:graphBuild fallback when OCTOCODE_GRAPH_STDIO=0 in ${log.join(', ')}`
  );
  assert.ok(
    log.some(line => line.startsWith('cancel:')),
    `expected cancel frame in ${log.join(', ')}`
  );
  assert.ok(
    log.includes('closed'),
    `expected graceful stdin close in ${log.join(', ')}`
  );
});

test('containment guards hold across safeRelativeFile, verifyPhase, buildSearchIndex, and sourcemap', async () => {
  const base = realpathSync(tempDir('graph-sec-surfaces-'));
  const root = join(base, 'repo');
  const out = join(base, 'out');
  const outsideFile = join(base, 'outside.js');
  const outsideMap = join(base, 'outside.js.map');
  mkdirSync(join(root, 'src'), { recursive: true });
  mkdirSync(out, { recursive: true });

  writeFileSync(outsideFile, '// outside secret\n');
  writeFileSync(
    outsideMap,
    JSON.stringify({
      version: 3,
      sources: ['outside.js'],
      names: [],
      mappings: 'AAAA',
    })
  );
  writeFileSync(
    join(root, 'src/ok.ts'),
    '// ok header\nexport const ok = 1;\n'
  );
  writeFileSync(join(root, '.env'), '// secret comment\nSECRET=1\n');
  symlinkSync(outsideFile, join(root, 'src/escaped.ts'));

  // safeRelativeFile rejects traversal and symlinks escaping root
  assert.equal(safeRelativeFile(root, 'src/ok.ts'), 'src/ok.ts');
  assert.throws(() => safeRelativeFile(root, '../outside.js'));
  assert.throws(() => safeRelativeFile(root, 'src/escaped.ts'));

  // verifyPhase refuses reading outside root on tampered data.json
  const tamperedGraph = {
    section: root,
    files: [
      {
        id: 'src/ok.ts',
        label: 'src/ok.ts',
        chunk: 'c1',
        language: 'typescript',
      },
      {
        id: '../outside.js',
        label: '../outside.js',
        chunk: 'c1',
        language: 'javascript',
      },
      {
        id: 'src/escaped.ts',
        label: 'src/escaped.ts',
        chunk: 'c1',
        language: 'typescript',
      },
    ],
    symbols: [],
    imports: [],
    calls: [],
    coverage: {},
    insights: {},
  };
  const verified = await verifyPhase(tamperedGraph, {
    root,
    chunks: [],
    datas: new Map(),
    emit: () => {},
  });
  assert.equal(verified.ok, 1);
  assert.equal(verified.missing, 2);

  // buildSearchIndex refuses reading outside root and sensitive credential files
  const dataPath = join(out, 'data.json');
  const sidecarGraph = {
    section: root,
    files: [
      { id: 'src/ok.ts' },
      { id: '../outside.js' },
      { id: 'src/escaped.ts' },
      { id: '.env' },
    ],
    symbols: [],
    imports: [],
    calls: [],
  };
  writeFileSync(dataPath, JSON.stringify(sidecarGraph));
  const sidecar = buildSearchIndex(dataPath, { cache: false });
  assert.equal(sidecar.docs['src/ok.ts'], 'ok header');
  assert.equal(sidecar.docs['../outside.js'], undefined);
  assert.equal(sidecar.docs['src/escaped.ts'], undefined);
  assert.equal(sidecar.docs['.env'], undefined);
  assert.equal(sidecar.unread.length, 3);

  // sourcemap rejects external maps outside root and malformed file:// URLs without throwing
  const bundlePath = join(root, 'src/bundle.js');
  const bundleText =
    'function f(){}\n//# sourceMappingURL=../../outside.js.map\n';
  writeFileSync(bundlePath, bundleText);
  const rejectedMap = readSourceMap(bundlePath, bundleText, root);
  assert.equal(rejectedMap.ok, false);
  assert.match(rejectedMap.reason, /outside the allowed root/);

  const badUrlLocated = locatePositions(['file://bad host/bundle.js:1:1']);
  assert.equal(badUrlLocated.length, 1);
  assert.match(badUrlLocated[0].error ?? '', /invalid position/);
});
