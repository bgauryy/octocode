import test from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { run } from '../../dist/engine/cdp-checks/live-har-monitor.mjs';

async function capture(emit, check) {
  const outputDir = mkdtempSync(join(tmpdir(), 'har-extra-info-'));
  const cdp = new EventEmitter();
  cdp.outputDir = outputDir;
  cdp.targetInfo = { url: 'https://page.test/', title: 'fixture' };
  cdp.send = async () => ({});
  try {
    await run(cdp, { monitorMs: 0, onReady: async () => emit(cdp) });
    check(
      JSON.parse(readFileSync(join(outputDir, 'live-network.har'), 'utf8')).log
        .entries,
      readFileSync(join(outputDir, 'events.ndjson'), 'utf8')
        .trim()
        .split('\n')
        .filter(Boolean)
        .map(JSON.parse)
    );
  } finally {
    rmSync(outputDir, { recursive: true, force: true });
  }
}

test('HAR extra-info ordinals skip redirects without extras and retain wire 304 headers', async () => {
  await capture(
    cdp => {
      const requestId = 'redirect';
      for (const hop of [1, 2]) {
        cdp.emit('Network.requestWillBeSentExtraInfo', {
          requestId,
          headers: { 'X-Request-Hop': String(hop) },
        });
        cdp.emit('Network.responseReceivedExtraInfo', {
          requestId,
          statusCode: hop === 1 ? 302 : 304,
          headers: { 'X-Response-Hop': String(hop) },
        });
      }
      const request = n => ({
        requestId,
        request: { url: `https://page.test/${n}`, method: 'GET' },
      });
      cdp.emit('Network.requestWillBeSent', request(0));
      cdp.emit('Network.requestWillBeSent', {
        ...request(1),
        redirectResponse: { status: 302 },
        redirectHasExtraInfo: false,
      });
      cdp.emit('Network.requestWillBeSent', {
        ...request(2),
        redirectResponse: { status: 302 },
        redirectHasExtraInfo: true,
      });
      cdp.emit('Network.responseReceived', {
        requestId,
        response: { url: 'https://page.test/2', status: 200 },
        hasExtraInfo: true,
      });
      cdp.emit('Network.loadingFinished', { requestId });
    },
    entries => {
      const byUrl = new Map(entries.map(entry => [entry.request.url, entry]));
      for (const hop of [0, 1, 2]) {
        const entry = byUrl.get(`https://page.test/${hop}`);
        const header = (part, name) =>
          entry[part].headers.find(row => row.name === name)?.value;
        assert.equal(
          header('request', 'X-Request-Hop'),
          hop === 0 ? undefined : String(hop)
        );
        assert.equal(
          header('response', 'X-Response-Hop'),
          hop === 0 ? undefined : String(hop)
        );
      }
      assert.equal(
        byUrl.get('https://page.test/2')['_extraInfo'].responseStatus,
        304
      );
    }
  );
});

test('HAR never assigns extra-info across an unknown redirect availability boundary', async () => {
  await capture(
    cdp => {
      const requestId = 'unknown';
      cdp.emit('Network.requestWillBeSent', {
        requestId,
        request: { url: 'https://page.test/old', method: 'GET' },
      });
      cdp.emit('Network.requestWillBeSent', {
        requestId,
        request: { url: 'https://page.test/new', method: 'GET' },
        redirectResponse: { status: 302 },
      });
      cdp.emit('Network.requestWillBeSentExtraInfo', {
        requestId,
        headers: { 'X-Unassociated': 'preserved' },
      });
      cdp.emit('Network.responseReceived', {
        requestId,
        response: { status: 200 },
        hasExtraInfo: true,
      });
      cdp.emit('Network.loadingFinished', { requestId });
    },
    (entries, events) => {
      assert.ok(
        entries.every(
          entry =>
            !entry.request.headers.some(row => row.name === 'X-Unassociated')
        )
      );
      const unavailable = entries.filter(
        entry => entry['_extraInfo']?.association === 'unavailable'
      );
      assert.equal(unavailable.length, 2);
      const extras = events.filter(event => event.kind === 'request-extra');
      assert.equal(extras.length, 1);
      assert.equal(extras[0].headers['X-Unassociated'], 'preserved');
      assert.equal(extras[0].ordinal, 0);
    }
  );
});

test('HAR captures small 4xx/5xx JSON error bodies while redacting credential fields', async () => {
  const outputDir = mkdtempSync(join(tmpdir(), 'har-error-body-'));
  const cdp = new EventEmitter();
  cdp.outputDir = outputDir;
  cdp.targetInfo = { url: 'https://page.test/', title: 'fixture' };
  cdp.send = async method => {
    if (method === 'Network.getResponseBody') {
      return {
        body: JSON.stringify({
          error: 'UPSTREAM_RATE_LIMIT',
          retryAfterSec: 30,
          api_key: 'sk_secret_do_not_expose',
        }),
        base64Encoded: false,
      };
    }
    return {};
  };
  try {
    await run(cdp, {
      monitorMs: 0,
      onReady: async () => {
        cdp.emit('Network.requestWillBeSent', {
          requestId: 'err1',
          request: { url: 'https://page.test/api/verify', method: 'POST' },
        });
        cdp.emit('Network.responseReceived', {
          requestId: 'err1',
          response: {
            url: 'https://page.test/api/verify',
            status: 503,
            mimeType: 'application/json',
          },
        });
        cdp.emit('Network.loadingFinished', {
          requestId: 'err1',
          encodedDataLength: 96,
        });
      },
    });
    const entries = JSON.parse(
      readFileSync(join(outputDir, 'live-network.har'), 'utf8')
    ).log.entries;
    const summary = JSON.parse(
      readFileSync(join(outputDir, 'network-summary.json'), 'utf8')
    );
    assert.equal(entries[0].response.status, 503);
    assert.deepEqual(JSON.parse(entries[0].response.content.text), {
      error: 'UPSTREAM_RATE_LIMIT',
      retryAfterSec: 30,
      api_key: '[REDACTED]',
    });
    assert.ok(!entries[0].response.content.text.includes('sk_secret'));
    assert.equal(
      JSON.parse(summary.failures[0].responseBody).error,
      'UPSTREAM_RATE_LIMIT'
    );
  } finally {
    rmSync(outputDir, { recursive: true, force: true });
  }
});
