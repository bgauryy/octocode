// Apply stealth overrides before navigation, then self-test the result on a detector page.
//
// Usage:
//   octocode-browser-tools /raw check stealth-check \
//     --port 9222 --stealth --new-tab "about:blank" --timeout 30000
//
// Configure the target with STEALTH_CHECK_URL (default: bot.sannysoft.com, a public
// bot-detection self-test page — see docs/launch-stealth.md for more test sites).
//
import { writeFileSync } from 'fs';
import { join } from 'path';
import { verifyStealth } from '../undercover.mjs';
import type { StealthSession } from '../stealth-session.mjs';
import { requireDocumentLoad } from './evidence-io.mjs';

export async function run(cdp: StealthSession) {
  const targetUrl =
    process.env.STEALTH_CHECK_URL ?? 'https://bot.sannysoft.com/';
  await cdp.send('Page.enable', {});
  await cdp.send('Runtime.enable', {});

  if (!cdp.stealthApplied)
    throw new Error('Use --stealth for this dedicated emulation check');

  console.log(`[STATUS] Navigating to ${targetUrl}`);
  await requireDocumentLoad(cdp, targetUrl);

  const result = await verifyStealth(cdp);
  console.log(
    `[METRIC] stealth self-test: ${result.passed}/${result.total} passed`
  );

  // Detector pages such as bot.sannysoft.com mark each probe cell passed/warn/failed.
  type DetectorSummary = {
    passed: number;
    warn: number;
    failed: number;
    failedNames: string[];
    warnNames: string[];
  };
  const page =
    (
      await cdp.send<DetectorSummary>('Runtime.evaluate', {
        returnByValue: true,
        expression: `(() => {
      const name = (td) => (td.closest('tr')?.querySelector('td')?.textContent || td.id || '').trim();
      const cells = (c) => [...document.querySelectorAll('td.' + c)];
      return { passed: cells('passed').length, warn: cells('warn').length, failed: cells('failed').length,
        failedNames: cells('failed').map(name), warnNames: cells('warn').map(name) };
    })()`,
      })
    ).result?.value ?? null;
  if (page && page.passed + page.warn + page.failed > 0) {
    console.log(
      `[METRIC] detector page: passed=${page.passed} warn=${page.warn} failed=${page.failed}`
    );
    if (page.failed)
      console.log(`[FINDING] DETECTOR_FAILED ${page.failedNames.join(' | ')}`);
    if (page.warn)
      console.log(`[FINDING] DETECTOR_WARN ${page.warnNames.join(' | ')}`);
  }

  if (cdp.outputDir) {
    const outPath = join(cdp.outputDir, 'stealth-check.json');
    writeFileSync(
      outPath,
      JSON.stringify({ targetUrl, ...result, detectorPage: page }, null, 2)
    );
    console.log(`[ARTIFACT] STEALTH_CHECK ${outPath}`);
  }

  const detectorFailed = (page?.failed ?? 0) > 0;
  if (detectorFailed || result.failed > 0) process.exitCode = 1;
  if (detectorFailed) {
    console.log(
      '[FINDING] Detector page flags leaks the self-test missed; see DETECTOR_FAILED above.'
    );
  } else if (result.failed > 0) {
    console.log(
      '[FINDING] Stealth self-test has failures — inspect [FINDING] STEALTH_FAIL lines above for which signals leaked.'
    );
  } else {
    console.log(
      '[FINDING] Override self-checks passed; website acceptance is not established.'
    );
  }
}
