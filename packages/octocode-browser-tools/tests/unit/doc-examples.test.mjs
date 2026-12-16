import assert from 'node:assert/strict';
import test from 'node:test';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import {
  examplesIn,
  readExamples,
  shellWords,
  validateExample,
  validateExamples,
} from '../../tools/doc-examples.mjs';

test('example discovery includes package-level guides and nested documentation', () => {
  const directory = mkdtempSync(join(tmpdir(), 'chrome-doc-examples-'));
  try {
    mkdirSync(join(directory, 'docs/nested'), { recursive: true });
    mkdirSync(join(directory, 'skills'), { recursive: true });
    const files = ['README.md', 'ARCHITECTURE.md', 'docs/nested/guide.md'];
    for (const file of files)
      writeFileSync(
        join(directory, file),
        '```json chrome=query\n{"file":"capture.json"}\n```\n'
      );
    assert.deepEqual(
      readExamples(directory).map(row => row.file),
      [...files].sort()
    );
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});

test('documented typed inputs validate against the shipped contracts without running commands', async t => {
  const report = await validateExamples();
  assert.deepEqual(report.failures, []);
  assert.ok(report.checked > 0);
  t.diagnostic(
    `${report.blocks} blocks; ${report.checked} validated inputs; ${report.unchecked.length} explicitly unvalidated examples`
  );
});

test('example extraction preserves locations, quotes and complete adjacent JSON inputs', async () => {
  const [example] = examplesIn(
    'Title\n\n```json chrome=query\n{"file":"one.json"}\n{"file":"two.json"}\n```\n',
    'guide.md'
  );
  assert.equal(example.file, 'guide.md');
  assert.equal(example.line, 4);
  assert.equal((await validateExample(example)).checked, 2);
  assert.deepEqual(shellWords('cmd --value \'a # b\' "c d" # note'), [
    'cmd',
    '--value',
    'a # b',
    'c d',
  ]);
  assert.throws(() => shellWords("cmd 'unfinished"), /Unterminated/);
  assert.throws(
    () => examplesIn('```json chrome=run\n{}'),
    /Unclosed example fence/
  );
});

test('native examples keep cursor requests separate from fresh queries and page sizes', async () => {
  const check = input =>
    validateExample({
      language: 'json',
      tags: ['native=localSearch'],
      body: JSON.stringify(input),
    });
  const page = { cursor: 'returned-cursor' };
  const search = { queries: [{ rgCommand: 'rg error src' }] };
  assert.equal((await check(page)).checked, 1);
  assert.equal((await check(search)).checked, 1);
  await assert.rejects(check({ ...page, ...search }));
  await assert.rejects(check({ ...page, responseChars: 100 }));
  await assert.rejects(check({}));
});

test('changes to real examples fail for stale fields and invalid plan operations', async () => {
  const examples = readExamples();
  const native = examples.find(row =>
    row.body.includes('octocode-mcp localSearch')
  );
  assert.ok(native);
  await assert.rejects(
    validateExample({
      ...native,
      // The field localSearch took before its one command: refused.
      body: native.body.replaceAll('rgCommand', 'matchString'),
    })
  );
  const run = examples.find(
    row => row.tags.includes('chrome=run') && row.body.includes('"op":')
  );
  assert.ok(run);
  await assert.rejects(
    validateExample({
      ...run,
      body: run.body.replace(/"op"\s*:\s*"[^"]+"/, '"op":"nonexistent"'),
    })
  );
});

test('a new raw, configuration or unclassified example cannot be counted as schema validated', async () => {
  const report = await validateExamples(
    examplesIn(
      '```json config\n{"mcpServers":{}}\n```\n```sh\noctocode-browser-tools /raw targets\n```\n'
    )
  );
  assert.equal(report.checked, 0);
  assert.equal(report.unchecked.length, 2);
  assert.deepEqual(report.failures, []);
  const [unknown] = examplesIn('```json chrome=does-not-exist\n{}\n```\n');
  await assert.rejects(validateExample(unknown), /Unknown Chrome command/);
  const [help] = examplesIn('```sh\noctocode-browser-tools /cli --help\n```\n');
  assert.equal((await validateExample(help)).checked, 0);
  const [unknownShell] = examplesIn('```sh typo=route\ntrue\n```\n');
  await assert.rejects(
    validateExample(unknownShell),
    /Unknown shell example route/
  );
});
