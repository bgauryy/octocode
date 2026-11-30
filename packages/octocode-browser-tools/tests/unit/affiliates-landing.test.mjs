// The affiliate check passes only when the tab's own host is the affiliate site, not when the
// name merely appears somewhere in another site's URL.
import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import {
  onAffiliateSite,
  run as runAffiliatesCheck,
} from '../../dist/engine/cdp-checks/affiliates-stealth-check.mjs';

test('the affiliate landing is decided by the parsed host', () => {
  for (const href of [
    'https://affiliates.walmart.com/',
    'https://affiliates.walmart.com/program?ref=1#join',
    'https://AFFILIATES.walmart.com:443/',
  ])
    assert.equal(onAffiliateSite(href), true, href);
  for (const href of [
    'https://evil.test/?next=affiliates.walmart.com',
    'https://evil.test/affiliates.walmart.com/',
    'https://affiliates.walmart.com.evil.test/',
    'https://evil.test/#affiliates.walmart.com',
    'https://user:affiliates.walmart.com@evil.test/',
    'affiliates.walmart.com',
    'about:blank',
    '',
    undefined,
  ])
    assert.equal(onAffiliateSite(href), false, String(href));
});

test('affiliates-stealth-check navigates to AFFILIATES_CHECK_URL, labels its artifact and cleans up listeners', async () => {
  const outputDir = mkdtempSync(join(tmpdir(), 'octo-affiliates-'));
  const previous = process.env.AFFILIATES_CHECK_URL;
  process.env.AFFILIATES_CHECK_URL = 'https://detector.example.test/landing';
  const listeners = new Map();
  const navigated = [];
  const logs = [];
  const originalLog = console.log;
  console.log = (...args) => logs.push(args.join(' '));
  try {
    await runAffiliatesCheck({
      stealthApplied: true,
      outputDir,
      targetInfo: { url: 'about:blank' },
      on(event, handler) {
        if (!listeners.has(event)) listeners.set(event, new Set());
        listeners.get(event).add(handler);
      },
      off(event, handler) {
        listeners.get(event)?.delete(handler);
      },
      async send(method, params) {
        if (method === 'Page.navigate') {
          navigated.push(params.url);
          for (const fn of listeners.get('Page.loadEventFired') ?? []) fn({});
          return { frameId: 'f1' };
        }
        if (method === 'Network.getAllCookies')
          return {
            cookies: [
              { name: 'sid', domain: 'detector.example.test', secure: true },
            ],
          };
        if (method === 'Runtime.evaluate') {
          if (String(params.expression).includes('readyState'))
            return { result: { value: 'complete' } };
          if (String(params.expression).includes('signupLinks'))
            return {
              result: {
                value: {
                  title: 'Detector',
                  h1: 'Landing',
                  href: 'https://detector.example.test/landing',
                  signupLinks: [],
                },
              },
            };
          return {
            result: {
              value: {
                url: 'https://detector.example.test/landing',
                localStorageKeys: ['k'],
                sessionStorageKeys: [],
              },
            },
          };
        }
        return {};
      },
    });
    assert.deepEqual(navigated, ['https://detector.example.test/landing']);
    assert.equal(listeners.get('Network.requestWillBeSent')?.size ?? 0, 0);
    assert.ok(
      logs.some(line =>
        /^\[ARTIFACT\] AFFILIATES_STEALTH .+affiliates-stealth-check\.json$/.test(
          line
        )
      ),
      logs.join('\n')
    );
  } finally {
    console.log = originalLog;
    if (previous === undefined) delete process.env.AFFILIATES_CHECK_URL;
    else process.env.AFFILIATES_CHECK_URL = previous;
    rmSync(outputDir, { recursive: true, force: true });
  }
});
