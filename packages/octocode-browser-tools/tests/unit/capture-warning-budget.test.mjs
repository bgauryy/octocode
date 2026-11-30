import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import {
  captureResult,
  INLINE_STDOUT_BYTES,
  REPLY_SUMMARY_LINES,
  REPLY_WARNINGS,
} from '../../dist/engine/capture-result.mjs';

const engine = resolve(import.meta.dirname, '../../dist/engine');
function read(command, args, cwd) {
  const result = spawnSync(command, args, { cwd, encoding: 'utf8' });
  assert.equal(result.status, 0, result.stderr);
  return JSON.parse(result.stdout);
}
function valueOf(row, cwd) {
  if (!row.oversized) return row.value;
  let next = row.next.continue,
    text = '';
  while (next) {
    const page = read(next.command, next.args, cwd);
    text += page.content;
    next = page.next?.continue;
  }
  return JSON.parse(text).value;
}

test('repeated equal findings keep every occurrence across inline and continuation boundaries', async () => {
  const work = mkdtempSync(join(tmpdir(), 'warning-repeated-'));
  try {
    const line = '[FINDING] same observation';
    const findings = Array(REPLY_SUMMARY_LINES + REPLY_WARNINGS + 3).fill(line);
    const stdout = join(work, 'stdout.txt'),
      stderr = join(work, 'stderr.txt');
    const text = ['[METRIC] events observed', ...findings].join('\n');
    writeFileSync(stdout, text);
    writeFileSync(stderr, '');
    const result = await captureResult(
      { exitCode: 0 },
      {
        stdout: { file: stdout, bytes: Buffer.byteLength(text) },
        stderr: { file: stderr, bytes: 0 },
      },
      work,
      'check',
      engine,
      work
    );
    assert.deepEqual(result.summary, ['[METRIC] events observed']);
    assert.equal(result.warnings.length, REPLY_WARNINGS);
    const next = result.next.findings;
    const args = Object.entries(next.query).flatMap(([name, value]) => [
      `--${name}`,
      typeof value === 'object' ? JSON.stringify(value) : String(value),
    ]);
    let page = read(
      process.execPath,
      [join(engine, 'evidence-query.mjs'), ...args],
      work
    );
    const restored = [...result.warnings];
    while (true) {
      restored.push(...page.rows.map(row => valueOf(row, work)));
      if (!page.next?.continue) break;
      page = read(page.next.continue.command, page.next.continue.args, work);
    }
    assert.deepEqual(restored, findings);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
});

for (const prefix of [[], ['[ERROR] earlier finding']])
  test(`oversized warning stays complete behind continuation after ${prefix.length} inline rows`, async () => {
    const work = mkdtempSync(join(tmpdir(), 'warning-budget-'));
    try {
      const oversized = `[FINDING] ${'\\'.repeat(INLINE_STDOUT_BYTES * 8)}`;
      const findings = [...prefix, oversized, '[ERROR] later finding'];
      const stdout = join(work, 'stdout.txt'),
        stderr = join(work, 'stderr.txt');
      writeFileSync(stdout, findings.join('\n'));
      writeFileSync(stderr, '');
      const result = await captureResult(
        { exitCode: 0 },
        {
          stdout: {
            file: stdout,
            bytes: Buffer.byteLength(findings.join('\n')),
          },
          stderr: { file: stderr, bytes: 0 },
        },
        work,
        'check',
        engine,
        work
      );
      assert(
        Buffer.byteLength(JSON.stringify(result.warnings ?? [])) <=
          INLINE_STDOUT_BYTES,
        'inline warnings must respect the encoded output budget'
      );
      assert.deepEqual(result.warnings ?? [], prefix);
      assert.equal(result.warningsOversized.limitBytes, INLINE_STDOUT_BYTES);
      assert(result.warningsOversized.encodedBytes > INLINE_STDOUT_BYTES);
      const next = result.next.findings;
      assert.equal(
        next.query.cursor,
        prefix.length,
        'the first unread row must stay reachable'
      );
      const args = Object.entries(next.query).flatMap(([name, value]) => [
        `--${name}`,
        typeof value === 'object' ? JSON.stringify(value) : String(value),
      ]);
      let page = read(
        process.execPath,
        [join(engine, 'evidence-query.mjs'), ...args],
        work
      );
      const restored = [...(result.warnings ?? [])];
      while (true) {
        restored.push(...page.rows.map(row => valueOf(row, work)));
        if (!page.next?.continue) break;
        page = read(page.next.continue.command, page.next.continue.args, work);
      }
      assert.deepEqual(restored, findings);
      const manifest = JSON.parse(
        readFileSync(resolve(work, result.evidence), 'utf8')
      );
      assert.deepEqual(manifest.findings, findings);
    } finally {
      rmSync(work, { recursive: true, force: true });
    }
  });
