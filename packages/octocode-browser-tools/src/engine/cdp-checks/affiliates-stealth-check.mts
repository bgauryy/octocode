// Stealth-mandatory check: Walmart Affiliate Program landing (or configured AFFILIATES_CHECK_URL).
// CDP runner applies stealth before navigation when using --stealth --new-tab <https url>.
//
//   octocode-browser-tools /raw open --headless --port 9222 --url about:blank
//   octocode-browser-tools /raw check affiliates-stealth-check \
//     --port 9222 --stealth --new-tab "https://affiliates.walmart.com/" --timeout 60000 --keep-tab
//
import { writeFileSync } from 'fs';
import { join } from 'path';
import type { StealthSession } from '../stealth-session.mjs';
import { captureSubscriptions } from './capture-subscriptions.mjs';
import { requireDocumentLoad } from './evidence-io.mjs';

const AFFILIATE_HOST = 'affiliates.walmart.com';

/** Whether the tab ended on the expected site: its parsed host, not text anywhere in the URL. */
export const onAffiliateSite = (
  href: string | undefined,
  expectedHost = AFFILIATE_HOST
) =>
  !!href &&
  URL.canParse(href) &&
  new URL(href).hostname.toLowerCase() === expectedHost.toLowerCase();

export async function run(cdp: StealthSession) {
  if (!cdp.stealthApplied) {
    throw new Error(
      '[STEALTH_GATE] emulation was not enabled; use --stealth for this dedicated check'
    );
  }
  const configuredUrl = process.env.AFFILIATES_CHECK_URL;
  const target = configuredUrl ?? 'https://affiliates.walmart.com/';
  if (!URL.canParse(target))
    throw new Error(`Invalid AFFILIATES_CHECK_URL: ${target}`);
  const expectedHost = new URL(target).hostname.toLowerCase();

  await cdp.send('Page.enable', {});
  await cdp.send('Network.enable', {});

  let reqCount = 0;
  const subscriptions = captureSubscriptions(cdp);
  subscriptions.on('Network.requestWillBeSent', () => {
    reqCount += 1;
  });

  let info: {
    title?: string;
    h1?: string;
    href?: string;
    signupLinks?: unknown[];
  } = {};
  let cookies: { name: string; domain: string; secure: boolean }[] = [];
  let storageValue: { localStorageKeys?: string[] } | undefined;
  try {
    const initialHref = cdp.targetInfo?.url;
    if (
      configuredUrl ||
      !initialHref ||
      initialHref === 'about:blank' ||
      !onAffiliateSite(initialHref, expectedHost)
    ) {
      await requireDocumentLoad(cdp, target);
    }

    const page = await cdp.send('Runtime.evaluate', {
      returnByValue: true,
      expression: `({
        title: document.title,
        h1: document.querySelector('h1')?.innerText?.trim() || '',
        href: location.href,
        signupLinks: [...document.querySelectorAll('a')].filter(a => /sign up|apply|join/i.test(a.innerText||'')).map(a => ({ text: (a.innerText||'').trim(), href: a.href }))
      })`,
    });
    info = page.result?.value || {};
    console.log(`[METRIC] PAGE title="${info.title}"`);
    console.log(`[METRIC] PAGE h1="${info.h1}"`);
    console.log(`[METRIC] NETWORK requestsDuringSession=${reqCount}`);
    console.log(`[FINDING] signup CTAs=${JSON.stringify(info.signupLinks)}`);

    const rawCookies = (await cdp.send('Network.getAllCookies')).cookies;
    if (!Array.isArray(rawCookies))
      throw new Error('Cookie inventory unavailable');
    cookies = rawCookies;
    const storage = await cdp.send<{
      url?: string;
      localStorageKeys?: string[];
      sessionStorageKeys?: string[];
    }>('Runtime.evaluate', {
      awaitPromise: true,
      returnByValue: true,
      expression: `(async () => {
        const safeKeys = obj => { try { return Object.keys(obj); } catch { return []; } };
        return { url: location.href, localStorageKeys: safeKeys(localStorage), sessionStorageKeys: safeKeys(sessionStorage) };
      })()`,
    });
    storageValue = storage.result?.value;
  } finally {
    subscriptions.dispose();
  }

  const cookieRows = cookies.map(c => ({
    name: c.name,
    domain: c.domain,
    secure: c.secure,
  }));
  const payload = {
    target,
    stealthVerify: cdp.stealthVerify ?? null,
    page: info,
    requestsDuringSession: reqCount,
    cookies: { count: cookieRows.length, rows: cookieRows },
    storage: storageValue,
  };
  const out = join(cdp.outputDir, 'affiliates-stealth-check.json');
  writeFileSync(out, JSON.stringify(payload, null, 2));
  console.log(`[ARTIFACT] AFFILIATES_STEALTH ${out}`);
  console.log(`[METRIC] COOKIES count=${cookieRows.length}`);
  console.log(
    `[METRIC] STORAGE localStorageKeys=${payload.storage?.localStorageKeys?.length ?? 0}`
  );

  if (
    expectedHost === AFFILIATE_HOST &&
    !/Walmart Affiliate/i.test(info.title || '') &&
    !/Become a Walmart Affiliate/i.test(info.h1 || '')
  ) {
    throw new Error(
      'affiliate landing check: title/h1 mismatch (bot wall or redirect)'
    );
  }
  if (!onAffiliateSite(info.href, expectedHost)) {
    throw new Error(`affiliate landing check: unexpected href ${info.href}`);
  }
}
