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
  '../../dist/engine/cdp-checks/network-body-har-fetch-check.mjs'
);

test('response bodies belong to the final redirect hop and their originating CDP session', () => {
  mkdirSync(scratch, { recursive: true });
  const dir = mkdtempSync(join(scratch, 'body-har-'));
  try {
    const result = spawnSync(
      process.execPath,
      [
        '--input-type=module',
        '-e',
        `
      import { EventEmitter } from 'node:events';
      import { run } from ${JSON.stringify(recipe)};
      const cdp = new EventEmitter();
      cdp.outputDir = process.env.OUT;
      cdp.send = async (method, params, sessionId) => {
        if (method === 'Page.navigate') {
          const request = { url: 'https://fixture.test/api', method: 'GET' };
          cdp.emit('Network.requestWillBeSent', { requestId: 'reused', request, type: 'Fetch' });
          cdp.emit('Network.requestWillBeSent', { requestId: 'reused', request, type: 'Fetch', redirectResponse: { status: 302 } });
          cdp.emit('Network.responseReceived', { requestId: 'reused', response: { status: 200, mimeType: 'application/json' } });
          cdp.emit('Network.loadingFinished', { requestId: 'reused' });
          const meta = { sessionId: 'iframe' };
          cdp.emit('Network.requestWillBeSent', { requestId: 'reused', request, type: 'Fetch' }, meta);
          cdp.emit('Network.responseReceived', { requestId: 'reused', response: { status: 200, mimeType: 'application/json' } }, meta);
          cdp.emit('Network.loadingFinished', { requestId: 'reused' }, meta);
        }
        if (method === 'Network.getResponseBody')
          return { body: sessionId ? 'frame-body' : 'final-body', base64Encoded: false };
        return {};
      };
      await run(cdp);
    `,
      ],
      {
        encoding: 'utf8',
        env: {
          ...process.env,
          OUT: dir,
          BODY_URL: 'https://fixture.test/',
          BODY_WAIT_MS: '500',
        },
        timeout: 10000,
      }
    );
    assert.equal(result.status, 0, result.stdout + result.stderr);
    const entries = JSON.parse(
      readFileSync(join(dir, 'network-body.har'), 'utf8')
    ).log.entries;
    assert.equal(entries.length, 3);
    assert.equal(entries[0].response.status, 302);
    assert.equal(
      entries[0].response.content.text,
      '',
      'a redirect must not inherit the final response body'
    );
    assert.equal(entries[1].response.content.text, 'final-body');
    assert.equal(entries[2].response.content.text, 'frame-body');
    const bodies = JSON.parse(
      readFileSync(join(dir, 'network-bodies.json'), 'utf8')
    );
    assert.deepEqual(
      bodies.map(row => row.body),
      ['final-body', 'frame-body']
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
