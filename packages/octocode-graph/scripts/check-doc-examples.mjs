// Execute marked Markdown examples through the source CLI, never through a shell or a build copy.
import { spawnSync } from 'node:child_process';
import {
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { computeMetrics } from '../src/runtime/metrics.ts';
import { tokenize } from '../src/runtime/query-api.ts';

export const skillRoot = fileURLToPath(
  new URL('../skills/octocode-graph/', import.meta.url)
);
const commands = fileURLToPath(
  new URL('../src/runtime/commands/', import.meta.url)
);
const scratch = fileURLToPath(
  new URL('../../../.octocode/tmp/graph-rating-skill/', import.meta.url)
);

export function examplesIn(text, file = '<markdown>') {
  const examples = [];
  const markers = /<!--\s*graph-example:\s*(query|cli)\s*-->\s*`([^`\n]+)`/g;
  for (const match of text.matchAll(markers)) {
    examples.push({
      kind: match[1],
      command: match[2],
      file,
      line: text.slice(0, match.index).split('\n').length,
    });
  }
  if ((text.match(/<!--\s*graph-example:/g) ?? []).length !== examples.length)
    throw new Error(
      `${file}: graph-example must identify query or cli followed by one inline code span`
    );
  return examples;
}

export function readExamples(root = skillRoot) {
  return readdirSync(root, { withFileTypes: true }).flatMap(entry => {
    const file = join(root, entry.name);
    return entry.isDirectory()
      ? readExamples(file)
      : entry.name.endsWith('.md')
        ? examplesIn(readFileSync(file, 'utf8'), file)
        : [];
  });
}

export function createFixture() {
  mkdirSync(scratch, { recursive: true });
  const dir = mkdtempSync(join(scratch, 'examples-'));
  const root = join(dir, 'repo');
  const ids = [
    'src/main.ts',
    'src/service/api.ts',
    'src/lib.ts',
    'src/main.test.ts',
  ];
  for (const id of ids) {
    const file = join(root, id);
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(
      file,
      '// Fixture source for executable documentation.\nexport function main() {}\n'.repeat(
        25
      )
    );
  }
  const D = {
    section: root,
    files: ids.map(id => ({
      id,
      label: id,
      language: 'typescript',
      chunk: 'src',
      lines: 50,
      bytes: 100,
      check: { status: 'ok' },
    })),
    symbols: ids.map((file, i) => ({
      id: `${file}#${i ? 'run' : 'main'}`,
      file,
      name: i ? 'run' : 'main',
      kind: 'function',
      line: 2,
      endLine: 3,
      exported: true,
      params: '()',
      returns: 'void',
    })),
    imports: [
      ['src/main.ts', 'src/service/api.ts'],
      ['src/service/api.ts', 'src/lib.ts'],
      ['src/lib.ts', 'src/service/api.ts'],
      ['src/main.test.ts', 'src/main.ts'],
    ].map(([source, target]) => ({
      source,
      target,
      line: 1,
      lines: [1],
      count: 1,
      confidence: 'high',
      load: 'eager',
      test: source.includes('.test.'),
      kinds: ['static-import'],
    })),
    calls: [
      {
        source: 'src/main.ts#main',
        target: 'src/lib.ts#run',
        line: 2,
        lines: [2],
        count: 1,
        confidence: 'high',
        via: 'graph',
        test: false,
      },
    ],
    coverage: {
      files: ids.length,
      imports: 4,
      calls: 1,
      chunks: 1,
      built: 1,
      isPartial: false,
      partialReasons: [],
    },
    links: [],
    unresolvedLinks: [],
  };
  computeMetrics(D);
  const before = join(dir, 'before'),
    after = join(dir, 'after');
  for (const out of [before, after]) mkdirSync(out);
  writeFileSync(join(before, 'data.json'), JSON.stringify(D));
  D.symbols[0].params = '(value: string)';
  writeFileSync(join(after, 'data.json'), JSON.stringify(D));
  writeFileSync(
    join(after, 'previous.json'),
    readFileSync(join(before, 'data.json'))
  );
  const rules = join(dir, 'rules.json');
  writeFileSync(
    rules,
    JSON.stringify({
      forbidden: [
        {
          name: 'review-production-imports',
          severity: 'warn',
          from: { path: '^src/' },
          to: { path: '^src/' },
        },
      ],
    })
  );
  return {
    dir,
    root,
    before,
    after,
    rules,
    env: { ...process.env, OCTOCODE_HOME: join(dir, 'home') },
    remove: () => rmSync(dir, { recursive: true, force: true }),
  };
}

function substitute(text, fixture) {
  const values = {
    file: 'src/main.ts',
    fn: 'src/main.ts#main',
    'cli-file': 'src/main.ts',
    'store-file': 'src/lib.ts',
    'service-dir': 'src/service',
    entry: 'src/main.ts',
    outcome: 'src/lib.ts',
    before: fixture.before,
    after: fixture.after,
    dir: fixture.after,
    out: fixture.after,
    'result-dir': fixture.after,
    'data.json': join(fixture.after, 'data.json'),
    'rules-file': fixture.rules,
  };
  return text.replace(/<([^>]+)>/g, (_, key) => {
    if (!(key in values)) throw new Error(`no fixture value for <${key}>`);
    return values[key];
  });
}

export function executeExample(example, fixture) {
  const label = `${example.file}:${example.line}: ${example.command}`;
  let args =
    example.kind === 'query'
      ? ['query', fixture.after, substitute(example.command, fixture), '--json']
      : tokenize(example.command).map(arg => substitute(arg, fixture));
  if (args[0] === 'octocode-graph') args.shift();
  const command = args.shift();
  // These fixture-only commands do not start servers, read remote data or invoke the native engine.
  if (!['query', 'diff', 'render', 'check'].includes(command))
    throw new Error(`${label}: unsupported fixture command ${command}`);
  const flags = args.flatMap(arg => tokenize(arg));
  if (
    flags.some(flag =>
      ['--refresh', '--provider', '--since'].includes(flag.split('=')[0])
    )
  )
    throw new Error(
      `${label}: source refresh and external providers require integration fixtures`
    );
  let pages = 0;
  const seen = new Set();
  for (;;) {
    const run = spawnSync(
      process.execPath,
      [join(commands, `${command}.ts`), ...args],
      {
        cwd: fixture.root,
        env: fixture.env,
        encoding: 'utf8',
      }
    );
    if (run.error || run.status !== 0)
      throw new Error(
        `${label}: exit ${run.status}: ${run.error?.message ?? ''}${run.stderr}${run.stdout}`
      );
    const answer = JSON.parse(run.stdout);
    if (answer.ok === false || answer.failed === true)
      throw new Error(`${label}: ${answer.error ?? answer.summary}`);
    pages++;
    const next =
      command === 'query'
        ? answer.next?.query
        : command === 'diff' || command === 'check'
          ? answer.next?.arguments
          : undefined;
    if (!next) return { command, pages };
    if (command !== 'query' && answer.next.tool !== `${command}_graph`)
      throw new Error(`${label}: continuation names an unexpected tool`);
    const key = JSON.stringify(next);
    if (seen.has(key))
      throw new Error(`${label}: continuation did not advance`);
    seen.add(key);
    args =
      command === 'query'
        ? [fixture.after, next, '--json']
        : command === 'check'
          ? [
              next.result,
              '--format',
              next.format,
              '--tokens',
              String(next.tokens),
              '--cursor',
              next.cursor,
              ...['rules', 'baseline', 'since'].flatMap(field =>
                next[field] === undefined ? [] : [`--${field}`, next[field]]
              ),
            ]
          : [
              next.before,
              next.after,
              '--tokens',
              String(next.tokens),
              '--cursor',
              next.cursor,
              '--json',
            ];
  }
}

export function validateExamples(examples = readExamples()) {
  if (!examples.length)
    throw new Error('No executable documentation examples found');
  const fixture = createFixture();
  try {
    const results = examples.map(example => executeExample(example, fixture));
    return {
      examples: examples.length,
      pages: results.reduce((sum, result) => sum + result.pages, 0),
      commands: [...new Set(results.map(result => result.command))].sort(),
    };
  } finally {
    fixture.remove();
  }
}

if (
  process.argv[1] &&
  resolve(process.argv[1]) === fileURLToPath(import.meta.url)
) {
  try {
    const report = validateExamples();
    console.log(
      `Executable documentation: ${report.examples} examples, ${report.pages} pages (${report.commands.join(', ')}) passed.`
    );
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
