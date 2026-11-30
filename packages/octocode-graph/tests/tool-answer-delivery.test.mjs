import assert from 'node:assert/strict';
import test from 'node:test';
import { spawnSync } from 'node:child_process';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { mkdirSync, readFileSync, writeFileSync, rmSync } from 'node:fs';
import { tempDir } from './test-tmp.mjs';
import { pageToolAnswer } from '../src/runtime/tool-answer-delivery.ts';

test('retained tool pages preserve nested evidence and failure status without repeating the producer', async () => {
  const home = tempDir('tool-pages-');
  const options = { cache: { home, log() {} }, identity: 'saved-graph-v1' };
  const full = {
    failed: true,
    counts: { error: 30 },
    violations: Array.from({ length: 30 }, (_, i) => ({
      id: i,
      chain: ['entry', `node-${i}`],
      evidence: '🦀'.repeat(40),
    })),
    fixed: [{ id: 'old' }],
  };
  let calls = 0,
    args = { result: '/saved/result', format: 'json', tokens: 500 };
  const pages = [],
    seen = new Set();
  while (args) {
    const page = await pageToolAnswer(
      'check_graph',
      args,
      () => {
        calls++;
        return full;
      },
      options
    );
    pages.push(page);
    assert.equal(page.failed, true);
    assert.equal(
      page.pagination.tokens,
      Math.ceil(JSON.stringify(page).length / 4)
    );
    assert.ok(page.pagination.tokens <= 500 || page.pagination.oversized);
    if (!page.next) break;
    assert.equal(page.next.tool, 'check_graph');
    assert.ok(!seen.has(page.next.arguments.cursor));
    seen.add(page.next.arguments.cursor);
    args = page.next.arguments;
  }
  assert.ok(pages.length > 1);
  assert.equal(calls, 1);
  assert.deepEqual(
    pages.flatMap(p => p.violations),
    full.violations
  );
  assert.deepEqual(
    pages.flatMap(p => p.fixed),
    full.fixed
  );
  rmSync(home, { recursive: true, force: true });
});

test('wiki markdown pages preserve every newline and an oversized line exactly once', async () => {
  const home = tempDir('wiki-pages-'),
    options = { cache: { home, log() {} } };
  const markdown = `# A\r\n\r\n${'long'.repeat(600)}\n\`\`\`ts\nconst x = 1;\n\`\`\`\nlast`;
  let calls = 0,
    args = { result: '/saved/wiki', slug: 'a', tokens: 300 };
  const chunks = [];
  do {
    const page = await pageToolAnswer(
      'wiki_read',
      args,
      () => {
        calls++;
        return { ok: true, slug: 'a', markdown };
      },
      options
    );
    chunks.push(page.markdown);
    assert.equal(
      page.pagination.tokens,
      Math.ceil(JSON.stringify(page).length / 4)
    );
    assert.ok(page.pagination.tokens <= 300 || page.pagination.oversized);
    args = page.next?.arguments;
  } while (args);
  assert.equal(calls, 1);
  assert.equal(chunks.join(''), markdown);
  rmSync(home, { recursive: true, force: true });
});

test('retained tool continuations reject mismatched inputs, missing receipts and invalid delivery controls', async () => {
  const home = tempDir('tool-pages-invalid-'),
    cache = { home, log() {} };
  let calls = 0;
  const produce = () => {
    calls++;
    return {
      links: Array.from({ length: 20 }, (_, i) => ({
        id: i,
        evidence: 'x'.repeat(100),
      })),
    };
  };
  const first = await pageToolAnswer(
    'link_graph',
    { result: '/saved', action: 'list', tokens: 300 },
    produce,
    { cache, identity: 1 }
  );
  assert.ok(first.next);
  const args = first.next.arguments;
  await assert.rejects(
    () =>
      pageToolAnswer('link_graph', { ...args, result: '/other' }, produce, {
        cache,
        identity: 1,
      }),
    /query|request|scope/
  );
  await assert.rejects(
    () => pageToolAnswer('link_graph', args, produce, { cache, identity: 2 }),
    /stale|changed/
  );
  await assert.rejects(
    () => pageToolAnswer('wiki_read', args, produce, { cache, identity: 1 }),
    /tool|query|request/
  );
  for (const cursor of ['', 1, null])
    await assert.rejects(
      () =>
        pageToolAnswer('link_graph', { ...args, cursor }, produce, { cache }),
      /cursor/
    );
  for (const tokens of [0, -1, NaN])
    await assert.rejects(
      () => pageToolAnswer('link_graph', { tokens }, produce, { cache }),
      /tokens|budget|positive/
    );
  rmSync(home, { recursive: true, force: true });
  await assert.rejects(
    () => pageToolAnswer('link_graph', args, produce, { cache, identity: 1 }),
    /missing|expired/
  );
  assert.equal(calls, 1);
});

test('SARIF pages retain run structure, rule indices and complete code flows', async () => {
  const home = tempDir('sarif-tool-pages-');
  const rules = [{ id: 'rule', shortDescription: { text: 'boundary' } }];
  const results = Array.from({ length: 20 }, (_, i) => ({
    ruleIndex: 0,
    message: { text: `violation ${i}` },
    codeFlows: [
      {
        threadFlows: [
          {
            locations: [
              { location: { message: { text: 'witness '.repeat(50) } } },
            ],
          },
        ],
      },
    ],
  }));
  const options = {
    cache: { home, log() {} },
    containerArrays: ['runs'],
    repeatPaths: ['runs.*.tool.driver.rules'],
  };
  let args = { result: '/saved', format: 'sarif', tokens: 500 },
    calls = 0;
  const all = [];
  do {
    const page = await pageToolAnswer(
      'check_graph',
      args,
      () => {
        calls++;
        return {
          version: '2.1.0',
          failed: true,
          runs: [{ tool: { driver: { name: 'graph', rules } }, results }],
        };
      },
      options
    );
    assert.deepEqual(page.runs[0].tool.driver.rules, rules);
    assert.equal(page.failed, true);
    assert.equal(
      page.pagination.tokens,
      Math.ceil(JSON.stringify(page).length / 4)
    );
    assert.ok(page.pagination.tokens <= 500 || page.pagination.oversized);
    all.push(...structuredClone(page.runs[0].results));
    args = page.next?.arguments;
    if (page.runs[0].results[0])
      page.runs[0].results[0].message.text = 'external mutation';
  } while (args);
  assert.deepEqual(all, results);
  assert.equal(calls, 1);
  rmSync(home, { recursive: true, force: true });
});

test('CLI check and wiki replay pages across processes without rereading changed sources', () => {
  const home = tempDir('cli-tool-pages-'),
    out = join(home, 'result');
  mkdirSync(join(out, 'wiki'), { recursive: true });
  const markdown = `${Array.from(
    { length: 60 },
    (_, i) => `line ${i}: ${'evidence '.repeat(20)}\r\n`
  ).join('')}last`;
  writeFileSync(join(out, 'wiki', 'index.md'), markdown);
  const files = Array.from({ length: 31 }, (_, i) => ({
    id: `f${i}.ts`,
    label: `f${i}.ts`,
    chunk: 'root',
  }));
  const imports = files.slice(1).map((f, i) => ({
    source: 'f0.ts',
    target: f.id,
    line: i + 1,
    lines: [i + 1],
    confidence: 'high',
    resolution: ['static-import'],
  }));
  writeFileSync(
    join(out, 'data.json'),
    JSON.stringify({ section: home, files, imports, symbols: [], calls: [] })
  );
  const rules = join(home, 'rules.json');
  const ruleContent = JSON.stringify({
    forbidden: [
      {
        name: 'boundary',
        severity: 'error',
        from: { path: '^f0\\.ts$' },
        to: { path: '^f' },
      },
    ],
  });
  writeFileSync(rules, ruleContent);
  const commands = fileURLToPath(
    new URL('../src/runtime/commands/', import.meta.url)
  );
  const env = { ...process.env, OCTOCODE_HOME: join(home, 'cache') };
  for (const format of ['json', 'text', 'sarif']) {
    writeFileSync(rules, ruleContent);
    const evidence = [];
    let cursor;
    do {
      const r = spawnSync(
        process.execPath,
        [
          join(commands, 'check.ts'),
          out,
          '--rules',
          rules,
          '--format',
          format,
          '--tokens',
          '700',
          ...(cursor ? ['--cursor', cursor] : []),
        ],
        { encoding: 'utf8', env }
      );
      assert.equal(r.status, 1, r.stderr);
      const page = JSON.parse(r.stdout);
      assert.equal(page.failed, true);
      assert.ok(page.pagination.tokens <= 700 || page.pagination.oversized);
      const rows = format === 'sarif' ? page.runs[0].results : page.violations;
      if (format === 'sarif')
        for (const row of rows)
          assert.equal(
            page.runs[0].tool.driver.rules[row.ruleIndex].id,
            row.ruleId
          );
      evidence.push(...rows);
      cursor = page.next?.arguments.cursor;
      writeFileSync(rules, 'invalid source after first page');
    } while (cursor);
    assert.equal(evidence.length, imports.length);
  }
  let cursor;
  const chunks = [];
  do {
    const r = spawnSync(
      process.execPath,
      [
        join(commands, 'wiki.ts'),
        'read',
        out,
        'index',
        '--tokens',
        '400',
        ...(cursor ? ['--cursor', cursor] : []),
      ],
      { encoding: 'utf8', env }
    );
    assert.equal(r.status, 0, r.stderr);
    const page = JSON.parse(r.stdout);
    chunks.push(page.markdown);
    cursor = page.next?.arguments.cursor;
    writeFileSync(join(out, 'wiki', 'index.md'), 'changed');
  } while (cursor);
  assert.equal(chunks.join(''), markdown);
  writeFileSync(rules, ruleContent);
  const baseline = join(home, 'baseline.json');
  for (const baselineFormat of ['sarif', 'json']) {
    const baselineRows = [];
    cursor = undefined;
    do {
      const result = spawnSync(
        process.execPath,
        [
          join(commands, 'check.ts'),
          out,
          '--rules',
          rules,
          '--baseline',
          baseline,
          '--write-baseline',
          '--format',
          baselineFormat,
          '--tokens',
          '700',
          ...(cursor ? ['--cursor', cursor] : []),
        ],
        { encoding: 'utf8', env }
      );
      assert.equal(result.status, 0, result.stderr);
      const page = JSON.parse(result.stdout);
      assert.equal(page.failed, false);
      assert.ok(page.pagination.tokens <= 700 || page.pagination.oversized);
      if (baselineFormat === 'sarif') assert.equal(page.version, '2.1.0');
      baselineRows.push(
        ...(baselineFormat === 'sarif' ? page.runs[0].results : page.violations)
      );
      if (cursor)
        assert.equal(
          readFileSync(baseline, 'utf8'),
          'do not rewrite this marker'
        );
      cursor = page.next?.arguments.cursor;
      if (page.next) assert.equal(page.next.arguments.write_baseline, true);
      writeFileSync(baseline, 'do not rewrite this marker');
    } while (cursor);
    assert.equal(baselineRows.length, imports.length);
  }
  rmSync(home, { recursive: true, force: true });
});
