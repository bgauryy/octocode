#!/usr/bin/env node
import { attachRefusal } from './attach-consent.mjs';
import { connectCDP } from './cdp-connection.mjs';
/**
 * Opt-in cookie transfer into an isolated CDP session.
 * Never prints cookie values. Requires --i-understand-secrets.
 *
 * Sources (pick one):
 *   --from-port <n>              pull via Storage.getCookies
 *   --from-profile <name>        briefly launch real profile on --source-port
 *   --from-storage-state <path>  Playwright-style cookies JSON
 *
 * Target:
 *   --to-port <n>                inject via Storage.setCookies, then read back
 *
 * Optional:
 *   --confirm-domains a.com,b.com          REQUIRED with --from-port/--from-profile: only these domains (and subdomains) move
 *   --urls "https://a.com,https://b.com"   keep cookies that domain-match these hosts
 *   --export-storage-state <path>          write jar (0600) without logging values
 *   --source-port 9333                     profile launch port (default 9333)
 *   --chromePath <path>                    browser that owns --from-profile (Chromium, Chrome for Testing)
 *   --dry-run                              count/names only; no inject
 */
import { spawn } from 'child_process';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'fs';
import { platform } from 'os';
import { dirname, isAbsolute, join, relative, resolve } from 'path';
import {
  browserFamily,
  browserMajorVersion,
  dataDirInUse,
  realProfileDataDir,
  remoteDebuggingBlocked,
} from './real-profile.mjs';
import { findChrome } from './browser-process.mjs';
import {
  cookieAttributeDifferences,
  cookieKey,
  cookieMeta,
  filterCookies,
  filterStorageStateOrigins,
  readStorageStateCookies,
  readStorageStateOrigins,
  toSetCookie,
  toStorageStateCookie,
  type CookieRecord,
  type StorageStateOrigin,
} from './cookie-jar.mjs';
import { localStorageStateFile } from './emulation-state.mjs';
import {
  cookieDomainConfirmed,
  parseConfirmDomains,
} from './cookie-confirm.mjs';
import { errorMessage } from './error-message.mjs';
import { fileURLToPath } from 'url';
import { flagArgs, validateFlags } from './cli-flags.mjs';
import { cdpHttp, octocodeWorkspace } from './engine-io.mjs';

const __dir = dirname(fileURLToPath(import.meta.url));
const argv = process.argv.slice(2);
const { getArg, hasFlag } = flagArgs(argv);

if (hasFlag('--help') || hasFlag('-h') || argv.length === 0) {
  (argv.length === 0
    ? console.error
    : console.log)(`Usage: node cookie-bridge.mjs --i-understand-secrets --to-port 9222 \\
  (--from-default | --from-port 9333 | --from-profile Default | --from-storage-state state.json) \\
  [--confirm-domains example.com,auth.example.com  (required for --from-default/--from-port/--from-profile)] \\
  [--urls "https://example.com"] [--export-storage-state out.json] [--dry-run]
  [--source-port 9333] [--chromePath <browser for --from-profile>]

Gate: --i-understand-secrets is required; reading a live or default browser also needs --confirm-domains naming each domain (no wildcards). Values are never printed.
--from-default checks workspace .octocode/storage-state.json first, then Chrome's DevToolsActivePort (chrome://inspect/#remote-debugging), then an unlocked Default profile.`);
  process.exit(argv.length === 0 ? 1 : 0);
}

validateFlags(
  argv,
  [
    '--to-port',
    '--from-port',
    '--from-profile',
    '--from-storage-state',
    '--export-storage-state',
    '--source-port',
    '--chromePath',
    '--urls',
    '--confirm-domains',
  ],
  ['--help', '-h', '--i-understand-secrets', '--dry-run', '--from-default']
);
const ACK = hasFlag('--i-understand-secrets');
const TO_PORT = getArg('--to-port', '');
const FROM_DEFAULT = hasFlag('--from-default');
const FROM_PORT = getArg('--from-port', '');
const FROM_PROFILE = getArg('--from-profile', '');
const FROM_STATE = getArg('--from-storage-state', '');
const EXPORT_STATE = getArg('--export-storage-state', '');
const SOURCE_PORT = getArg('--source-port', '9333');
const CHROME_PATH = getArg('--chromePath', '');
const URLS = getArg('--urls', '')
  .split(',')
  .map(s => s.trim())
  .filter(Boolean);
const CONFIRM_RAW = getArg('--confirm-domains', '');
const DRY_RUN = hasFlag('--dry-run');
const WORKSPACE_OUTPUT_BASE = octocodeWorkspace();

function fail(msg: string) {
  console.error(`[COOKIE_BRIDGE] ${msg}`);
  process.exit(1);
}

if (!ACK)
  fail(
    'Refusing: pass --i-understand-secrets after user approval (CDP can read session secrets).'
  );
if (!TO_PORT && !EXPORT_STATE)
  fail('Need --to-port and/or --export-storage-state.');
const sources = [
  FROM_DEFAULT && 'default',
  FROM_PORT,
  FROM_PROFILE,
  FROM_STATE,
].filter(Boolean);
if (sources.length !== 1)
  fail(
    'Pick exactly one of --from-default, --from-port, --from-profile, --from-storage-state.'
  );
let CONFIRMED: string[] = [];
if (FROM_DEFAULT || FROM_PORT || FROM_PROFILE || CONFIRM_RAW) {
  const parsed = parseConfirmDomains(CONFIRM_RAW);
  if ('error' in parsed) fail(parsed.error);
  else CONFIRMED = parsed.domains;
}
if (FROM_PROFILE && TO_PORT === SOURCE_PORT)
  fail('--source-port must differ from --to-port.');
if (EXPORT_STATE) {
  const exportPath = resolve(EXPORT_STATE);
  const exportRelative = relative(WORKSPACE_OUTPUT_BASE, exportPath);
  if (exportRelative.startsWith('..') || isAbsolute(exportRelative)) {
    fail(`--export-storage-state must stay under ${WORKSPACE_OUTPUT_BASE}`);
  }
}

const WS = globalThis.WebSocket;
const [nodeMajor] = process.versions.node.split('.').map(Number);
if (!Number.isFinite(nodeMajor) || nodeMajor < 24 || !WS) {
  fail(
    `Node.js 24+ required (you have ${process.versions.node}). Native WebSocket is unavailable.`
  );
}

/** Browser-level session: Storage cookies cover every context and partition. */
async function connectBrowser(port: string) {
  const version = await cdpHttp(port, '/json/version');
  if (!version.webSocketDebuggerUrl)
    throw new Error(`No browser WS on port ${port}`);
  return connectCDP(version.webSocketDebuggerUrl);
}

async function readCookiesFromPort(port: string): Promise<CookieRecord[]> {
  const browser = await connectBrowser(port);
  try {
    return (await browser.send('Storage.getCookies', {})).cookies || [];
  } finally {
    browser.close();
  }
}

async function readCookiesFromWsUrl(wsUrl: string): Promise<CookieRecord[]> {
  const browser = await connectCDP(wsUrl, { timeoutMs: 4000 });
  try {
    return (await browser.send('Storage.getCookies', {})).cookies || [];
  } finally {
    browser.close();
  }
}

async function readDefaultCookieSource(): Promise<{
  cookies: CookieRecord[];
  origins?: StorageStateOrigin[];
  source: string;
  launchedProfile: boolean;
}> {
  const stateCandidates = [
    join(WORKSPACE_OUTPUT_BASE, 'storage-state.json'),
    join(WORKSPACE_OUTPUT_BASE, 'octocode-browser-tools', 'storage-state.json'),
  ];
  for (const stateFile of stateCandidates) {
    if (existsSync(stateFile)) {
      const parsed = JSON.parse(readFileSync(stateFile, 'utf8'));
      return {
        cookies: readStorageStateCookies(parsed),
        origins: readStorageStateOrigins(parsed),
        source: `storage-state:${stateFile}`,
        launchedProfile: false,
      };
    }
  }

  const os = platform();
  const families = [
    'chrome',
    'chrome-canary',
    'brave',
    'chromium',
    'chrome-for-testing',
  ] as const;
  const dataDirs = [
    ...(process.env.OCTO_DEFAULT_COOKIE_DIR
      ? [process.env.OCTO_DEFAULT_COOKIE_DIR]
      : []),
    ...families
      .map(family => realProfileDataDir(family, os, process.env))
      .filter((dir): dir is string => Boolean(dir)),
  ];

  for (const dir of dataDirs) {
    const activePortFile = join(dir, 'DevToolsActivePort');
    if (!existsSync(activePortFile)) continue;
    try {
      const [rawPort = '', rawPath = ''] = readFileSync(activePortFile, 'utf8')
        .split(/\r?\n/)
        .map(line => line.trim());
      if (
        !/^\d+$/.test(rawPort) ||
        Number(rawPort) < 1 ||
        Number(rawPort) > 65535 ||
        rawPort === TO_PORT
      )
        continue;
      const wsUrl = rawPath.startsWith('/')
        ? `ws://127.0.0.1:${rawPort}${rawPath}`
        : (await cdpHttp(rawPort, '/json/version')).webSocketDebuggerUrl;
      if (!wsUrl) continue;
      const cookies = await readCookiesFromWsUrl(wsUrl);
      const origins = await readOriginsFromPort(rawPort).catch(() => []);
      return {
        cookies,
        origins,
        source: `default-browser-port:${rawPort}`,
        launchedProfile: false,
      };
    } catch {
      // Stale DevToolsActivePort file or closed socket; try next candidate.
    }
  }

  const chromeBin = CHROME_PATH || findChrome();
  if (chromeBin && TO_PORT !== SOURCE_PORT) {
    const family = browserFamily(chromeBin);
    const dir = family ? realProfileDataDir(family, os, process.env) : null;
    if (
      family &&
      dir &&
      existsSync(join(dir, 'Default', 'Preferences')) &&
      !dataDirInUse(dir, os) &&
      !remoteDebuggingBlocked(family, browserMajorVersion(chromeBin, os))
    ) {
      await launchProfileSource('Default', SOURCE_PORT);
      return {
        cookies: await readCookiesFromPort(SOURCE_PORT),
        source: 'default-profile:Default',
        launchedProfile: true,
      };
    }
  }

  throw new Error(
    'No accessible default cookie source found. Enable remote debugging in Chrome (chrome://inspect/#remote-debugging), save .octocode/storage-state.json, or pass from.port / from.storageState.'
  );
}

/**
 * Sets every cookie, falling back to one call per cookie when the batch is rejected,
 * then reads the jar back so a cookie Chrome dropped is reported instead of assumed.
 */
async function writeCookiesToPort(port: string, cookies: CookieRecord[]) {
  const browser = await connectBrowser(port);
  try {
    const payload = cookies.map(c => toSetCookie(c, URLS));
    const rejected: { name: string; key: string; reason: string }[] = [];
    try {
      await browser.send('Storage.setCookies', { cookies: payload });
    } catch {
      for (const cookie of payload) {
        try {
          await browser.send('Storage.setCookies', { cookies: [cookie] });
        } catch (error) {
          rejected.push({
            name: cookie.name,
            key: cookieKey(cookie),
            reason: errorMessage(error),
          });
        }
      }
    }
    const stored = new Map<string, CookieRecord>(
      ((await browser.send('Storage.getCookies', {})).cookies || []).map(
        (cookie: CookieRecord) => [cookieKey(cookie), cookie]
      )
    );
    const accepted = payload.filter(
      c => !rejected.some(r => r.key === cookieKey(c))
    );
    const missing = accepted
      .filter(c => !stored.has(cookieKey(c)))
      .map(c => c.name);
    const mismatched = accepted.flatMap(cookie => {
      const observed = stored.get(cookieKey(cookie));
      if (!observed) return [];
      const fields = cookieAttributeDifferences(cookie, observed);
      return fields.length ? [{ name: cookie.name, fields }] : [];
    });
    return { attempted: payload.length, rejected, missing, mismatched };
  } finally {
    browser.close();
  }
}

async function readOriginsFromPort(
  port: string
): Promise<StorageStateOrigin[]> {
  let targets: {
    type?: string;
    url?: string;
    webSocketDebuggerUrl?: string;
  }[] = [];
  try {
    const list = await cdpHttp(port, '/json/list');
    targets = Array.isArray(list) ? list : [];
  } catch {
    return [];
  }
  const seenOrigins = new Set<string>();
  const out: StorageStateOrigin[] = [];
  for (const t of targets) {
    if (t.type !== 'page' || !t.url || !t.webSocketDebuggerUrl) continue;
    let origin = '';
    try {
      const u = new URL(t.url);
      if (u.protocol !== 'http:' && u.protocol !== 'https:') continue;
      origin = u.origin;
    } catch {
      continue;
    }
    if (seenOrigins.has(origin)) continue;
    seenOrigins.add(origin);
    let pageCdp: Awaited<ReturnType<typeof connectCDP>> | undefined;
    try {
      pageCdp = await connectCDP(t.webSocketDebuggerUrl, { timeoutMs: 2500 });
      await pageCdp.send('DOMStorage.enable');
      const { entries } = (await pageCdp.send('DOMStorage.getDOMStorageItems', {
        storageId: { securityOrigin: origin, isLocalStorage: true },
      })) as { entries?: [string, string][] };
      if (Array.isArray(entries) && entries.length) {
        out.push({
          origin,
          localStorage: entries.map(([name, value]) => ({
            name,
            value,
          })),
        });
      }
    } catch {
      // Page may have closed or lacked DOMStorage access.
    } finally {
      pageCdp?.close();
    }
  }
  return out;
}

function writeStorageState(
  path: string,
  cookies: CookieRecord[],
  origins: StorageStateOrigin[] = []
) {
  mkdirSync(dirname(resolve(path)), { recursive: true, mode: 0o700 });
  writeFileSync(
    path,
    `${JSON.stringify(
      {
        cookies: cookies.map(toStorageStateCookie),
        ...(origins.length ? { origins } : {}),
      },
      null,
      2
    )}\n`,
    { mode: 0o600 }
  );
}

async function writeOriginsToPort(port: string, origins: StorageStateOrigin[]) {
  if (!origins.length) return;
  const file = localStorageStateFile(port, process.cwd());
  mkdirSync(dirname(file), { recursive: true, mode: 0o700 });
  writeFileSync(file, JSON.stringify(origins), { mode: 0o600 });
  // Also seed any already-open page matching one of the origins immediately.
  let targets: {
    type?: string;
    url?: string;
    webSocketDebuggerUrl?: string;
  }[] = [];
  try {
    const list = await cdpHttp(port, '/json/list');
    targets = Array.isArray(list) ? list : [];
  } catch {
    return;
  }
  for (const t of targets) {
    if (t.type !== 'page' || !t.webSocketDebuggerUrl) continue;
    let pageCdp: Awaited<ReturnType<typeof connectCDP>> | undefined;
    try {
      pageCdp = await connectCDP(t.webSocketDebuggerUrl, { timeoutMs: 2500 });
      const source = `(() => {
        try {
          for (const o of ${JSON.stringify(origins)}) {
            if (location.origin === o.origin) {
              for (const item of o.localStorage) localStorage.setItem(item.name, item.value);
            }
          }
        } catch {}
      })();`;
      await pageCdp.send('Page.enable').catch(() => {});
      await pageCdp
        .send('Page.addScriptToEvaluateOnNewDocument', { source })
        .catch(() => {});
      await pageCdp
        .send('Runtime.evaluate', { expression: source, returnByValue: true })
        .catch(() => {});
    } catch {
      // Ignore closed target.
    } finally {
      pageCdp?.close();
    }
  }
}

/** Launches the real profile; refuses a reused or isolated browser on the source port. */
function launchProfileSource(profile: string, port: string) {
  return new Promise<void>((resolveLaunch, rejectLaunch) => {
    const openBrowser = join(__dir, 'open-browser.mjs');
    const args = [
      openBrowser,
      '--profile',
      profile,
      '--port',
      port,
      '--url',
      'about:blank',
      ...(CHROME_PATH ? ['--chromePath', CHROME_PATH] : []),
    ];
    console.error(
      `[COOKIE_BRIDGE] Launching profile=${profile} on port=${port} (the browser must not hold this profile)`
    );
    const child = spawn(process.execPath, args, {
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    let stdout = '';
    let stderr = '';
    child.stdout.on('data', d => {
      stdout += d;
    });
    child.stderr.on('data', d => {
      stderr += d;
    });
    child.on('exit', code => {
      const status = stdout
        .split('\n')
        .filter(line => line.startsWith('{'))
        .map(line => {
          try {
            return JSON.parse(line);
          } catch {
            return null;
          }
        })
        .filter(Boolean)
        .pop();
      if (code !== 0 || status?.status !== 'BROWSER_READY') {
        rejectLaunch(
          new Error(
            `open-browser failed (exit ${code}): ${status?.message ?? (stdout + stderr).slice(-500)}`
          )
        );
      } else if (status.reused) {
        rejectLaunch(
          new Error(
            `--source-port ${port} already has a browser; it is not the requested profile. Pick a free --source-port or use --from-port ${port}.`
          )
        );
      } else if (status.isolated) {
        rejectLaunch(
          new Error(
            'open-browser started an isolated profile, not the real one'
          )
        );
      } else resolveLaunch();
    });
  });
}

/** Closes the real-profile browser this run launched so its CDP port stops serving. */
async function closeSourceBrowser(port: string) {
  try {
    const browser = await connectBrowser(port);
    await browser.send('Browser.close').catch(() => {});
    browser.close();
  } catch {}
  for (let i = 0; i < 50; i++) {
    try {
      await cdpHttp(port, '/json/version');
    } catch {
      return true;
    }
    await new Promise(r => setTimeout(r, 200));
  }
  return false;
}

async function main() {
  // Reading or writing a browser's cookies acts on that browser: one this package did not launch
  // needs the user's consent through open first. The cookie acknowledge is a separate, second gate.
  for (const port of [FROM_PORT, TO_PORT].filter(Boolean)) {
    const refusal = await attachRefusal(port);
    if (refusal) fail(refusal);
  }
  console.log('[ACTION] cookie-bridge start (values redacted)');

  let launchedSource = false;
  let cookies: CookieRecord[] = [];
  let origins: StorageStateOrigin[] = [];

  try {
    if (FROM_DEFAULT) {
      const resolved = await readDefaultCookieSource();
      cookies = resolved.cookies;
      origins = resolved.origins ?? [];
      launchedSource = resolved.launchedProfile;
      console.log(`[METRIC] loaded from-default source=${resolved.source}`);
    } else if (FROM_STATE) {
      if (!existsSync(FROM_STATE))
        throw new Error(`storage state not found: ${FROM_STATE}`);
      const parsedState = JSON.parse(readFileSync(FROM_STATE, 'utf8'));
      cookies = readStorageStateCookies(parsedState);
      origins = readStorageStateOrigins(parsedState);
      console.log(`[METRIC] loaded storage-state path=${FROM_STATE}`);
    } else if (FROM_PORT) {
      cookies = await readCookiesFromPort(FROM_PORT);
      origins = await readOriginsFromPort(FROM_PORT);
      console.log(`[METRIC] loaded from-port=${FROM_PORT}`);
    } else if (FROM_PROFILE) {
      await launchProfileSource(FROM_PROFILE, SOURCE_PORT);
      launchedSource = true;
      cookies = await readCookiesFromPort(SOURCE_PORT);
      origins = await readOriginsFromPort(SOURCE_PORT);
      console.log(
        `[METRIC] loaded from-profile=${FROM_PROFILE} source-port=${SOURCE_PORT}`
      );
    }

    cookies = filterCookies(cookies, URLS);
    origins = filterStorageStateOrigins(origins, URLS);
    if (CONFIRMED.length) {
      cookies = cookies.filter(c => cookieDomainConfirmed(c, CONFIRMED));
      origins = origins.filter(o => {
        try {
          const host = new URL(o.origin).hostname;
          return cookieDomainConfirmed({ domain: host }, CONFIRMED);
        } catch {
          return false;
        }
      });
      console.log(`[ACTION] confirmed-domains=${CONFIRMED.join(',')}`);
    }
    const metas = cookies.map(cookieMeta);
    console.log(
      `[METRIC] cookies=${metas.length} domains=${new Set(metas.map(m => m.domain)).size} partitioned=${metas.filter(m => m.partitioned).length} localStorageOrigins=${origins.length}`
    );
    console.log(`[FINDING] cookie-names=${metas.map(m => m.name).join(',')}`);

    if (EXPORT_STATE) {
      writeStorageState(EXPORT_STATE, cookies, origins);
      console.log(
        `[ARTIFACT] storage-state ${resolve(EXPORT_STATE)} (mode=0600)`
      );
    }

    if (DRY_RUN) {
      console.log('[REASON] dry-run: no inject');
      return;
    }

    if (TO_PORT) {
      await writeOriginsToPort(TO_PORT, origins);
      const { attempted, rejected, missing, mismatched } =
        await writeCookiesToPort(TO_PORT, cookies);
      const stored =
        attempted - rejected.length - missing.length - mismatched.length;
      for (const r of rejected)
        console.log(`[FINDING] COOKIE_REJECTED name=${r.name} ${r.reason}`);
      if (missing.length)
        console.log(
          `[FINDING] COOKIE_NOT_STORED names=${missing.join(',')} (expired or refused by the target browser)`
        );
      for (const mismatch of mismatched)
        console.log(
          `[FINDING] COOKIE_STATE_MISMATCH name=${mismatch.name} fields=${mismatch.fields.join(',')}`
        );
      console.log(
        `[AUTH_COMPLETE] injected=${stored}/${attempted} to-port=${TO_PORT}`
      );
      console.log(
        '[REASON] navigate/target app on to-port; do not print cookie values'
      );
      if (stored < attempted) process.exitCode = 1;
    }
  } finally {
    if (launchedSource) {
      const closed = await closeSourceBrowser(SOURCE_PORT);
      console.log(
        closed
          ? `[ACTION] closed source browser on port=${SOURCE_PORT}`
          : `[FINDING] SOURCE_STILL_RUNNING port=${SOURCE_PORT}: quit that browser; its CDP port exposes the real profile`
      );
    }
  }
}

main().catch(err => {
  console.error(`[EXCEPTION] ${err.message}`);
  process.exit(1);
});
