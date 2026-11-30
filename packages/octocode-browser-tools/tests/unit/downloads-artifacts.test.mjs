import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { join, resolve } from 'node:path';

const scratch = resolve(
  import.meta.dirname,
  '../../../../.octocode/tmp/chrome-audit'
);
const recipe = resolve(
  import.meta.dirname,
  '../../dist/engine/cdp-checks/downloads-check.mjs'
);

test('completed downloads retain their bytes and modification time without a whole-file rewrite', () => {
  mkdirSync(scratch, { recursive: true });
  const dir = mkdtempSync(join(scratch, 'downloads-'));
  try {
    const result = spawnSync(
      process.execPath,
      [
        '--input-type=module',
        '-e',
        `
      import assert from 'node:assert/strict';
      import { EventEmitter } from 'node:events';
      import { createHash } from 'node:crypto';
      import { writeFileSync, readFileSync, statSync, utimesSync } from 'node:fs';
      import { join } from 'node:path';
      import { run } from ${JSON.stringify(recipe)};
      const cdp = new EventEmitter();
      cdp.outputDir = process.env.OUT;
      const bytes = Buffer.alloc(2 ** 20, 0x61);
      let staging, originalMtime;
      cdp.send = async (method, params) => {
        if (method === 'Browser.setDownloadBehavior' && params.downloadPath)
          staging = params.downloadPath;
        if (method === 'Page.navigate') {
          const file = join(staging, 'download-guid');
          writeFileSync(file, bytes);
          utimesSync(file, new Date(100000), new Date(100000));
          originalMtime = statSync(file).mtimeMs;
          cdp.emit('Browser.downloadWillBegin', { guid: 'download-guid', url: params.url, suggestedFilename: 'large.bin' });
          cdp.emit('Browser.downloadProgress', { guid: 'download-guid', state: 'completed', receivedBytes: bytes.length, totalBytes: bytes.length });
          return { errorText: 'net::ERR_ABORTED' };
        }
        return {};
      };
      await run(cdp);
      const [row] = JSON.parse(readFileSync(join(cdp.outputDir, 'downloads-index.json'), 'utf8'));
      assert.equal(row.error, undefined);
      assert.equal(row.state, 'completed');
      assert.equal(row.bytes, bytes.length);
      assert.equal(row.sha256, createHash('sha256').update(bytes).digest('hex'));
      const file = join(cdp.outputDir, row.file);
      assert.equal(statSync(file).mode & 0o777, 0o600);
      assert.equal(statSync(file).mtimeMs, originalMtime, 'hashing must not rewrite a browser-completed download');
    `,
      ],
      {
        encoding: 'utf8',
        env: {
          ...process.env,
          OUT: dir,
          DL_URL: 'https://fixture.test/file',
          DL_MS: '3000',
          DL_ACKNOWLEDGE: '1',
        },
        timeout: 10000,
      }
    );
    assert.equal(result.status, 0, result.stdout + result.stderr);
    assert.equal(
      JSON.parse(readFileSync(join(dir, 'downloads-index.json'), 'utf8'))
        .length,
      1
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

function downloadScenario(scenario, check) {
  mkdirSync(scratch, { recursive: true });
  const dir = mkdtempSync(join(scratch, 'downloads-'));
  try {
    const child = spawnSync(
      process.execPath,
      [
        join(import.meta.dirname, 'downloads-fixture.mjs'),
        recipe,
        scenario,
        dir,
      ],
      { encoding: 'utf8', timeout: 10000 }
    );
    assert.equal(child.status, 0, child.stdout + child.stderr);
    const line = child.stdout
      .split('\n')
      .find(value => value.startsWith('DOWNLOAD_RESULT '));
    assert.ok(line, child.stdout);
    check(JSON.parse(line.slice('DOWNLOAD_RESULT '.length)), dir);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

test('download observation retains a delayed second download for the entire declared window', () => {
  downloadScenario('window', result => {
    assert.equal(result.restoredAt, result.duration);
    assert.deepEqual(result.payloads, ['FIRST', 'SECOND']);
    assert.equal(result.exitCode, 0);
    assert.deepEqual(result.listeners, []);
  });
});

test('Page fallback associates colliding suggested filenames using their reported file paths', () => {
  downloadScenario('paths', result => {
    assert.deepEqual(result.payloads, ['FIRST', 'SECOND']);
    assert.equal(new Set(result.rows.map(row => row.file)).size, 2);
    assert.ok(
      result.rows.every(row => row.state === 'completed' && !row.error)
    );
    assert.equal(result.exitCode, 0);
  });
});

test('Page fallback preserves files whose duplicate names cannot be associated with a download', () => {
  downloadScenario('ambiguous', (result, dir) => {
    assert.ok(result.rows.every(row => row.error && !row.file));
    assert.equal(result.exitCode, 1);
    assert.ok(Array.isArray(result.unassigned));
    assert.deepEqual(
      result.unassigned
        .map(row => readFileSync(join(dir, row.file), 'utf8'))
        .sort(),
      ['FIRST', 'SECOND']
    );
  });
});
