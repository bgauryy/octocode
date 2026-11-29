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
