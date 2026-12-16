// The Firefox host: a detached process per port that owns Firefox and its one WebDriver BiDi session.
// Firefox allows a single BiDi session and keeps it for the browser's life, so every tool call reaches it
// through this loopback relay (random-token path) instead of opening its own session.
// Usage: host.mjs <config.json>; the readiness file named in the config tells the opener the outcome.
import { spawn } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { timingSafeEqual } from 'node:crypto';
import type { ChildProcess } from 'node:child_process';
import { join } from 'node:path';
import { acceptWebSocket, type Peer } from '../cdp-proxy-ws.mjs';
import { connectBidi } from './bidi.mjs';

export type HostConfig = {
  firefoxPath: string;
  profileDir: string;
  port: string;
  headless: boolean;
  url?: string;
  readyFile: string;
  /** Written as soon as Firefox spawns, so the opener can stop it when startup fails. */
  pidFile: string;
  /** Extra profile prefs (emulation of color scheme and motion). */
  prefs?: Record<string, string | boolean | number>;
};
export type HostReady =
  | {
      ok: true;
      relayUrl: string;
      sessionId: string;
      firefoxPid?: number;
      version?: string;
    }
  | { ok: false; error: string };

/** Profile prefs that keep an automated Firefox quiet: no first-run pages, updates, telemetry or default-browser prompt. */
export const PROFILE_PREFS: Record<string, string | boolean | number> = {
  'browser.shell.checkDefaultBrowser': false,
  'browser.startup.homepage_override.mstone': 'ignore',
  'startup.homepage_welcome_url': '',
  'startup.homepage_welcome_url.additional': '',
  'browser.aboutwelcome.enabled': false,
  'browser.tabs.warnOnClose': false,
  'browser.warnOnQuit': false,
  'datareporting.policy.dataSubmissionEnabled': false,
  'datareporting.healthreport.uploadEnabled': false,
  'toolkit.telemetry.reportingpolicy.firstRun': false,
  'app.update.auto': false,
  'app.update.enabled': false,
  'browser.newtabpage.enabled': false,
  'browser.sessionstore.resume_from_crash': false,
  'browser.discovery.enabled': false,
  'extensions.autoDisableScopes': 0,
};

export const userJs = (prefs = PROFILE_PREFS) =>
  Object.entries(prefs)
    .map(
      ([key, value]) =>
        `user_pref(${JSON.stringify(key)}, ${JSON.stringify(value)});`
    )
    .join('\n');

const LISTENING = /WebDriver BiDi listening on (ws:\/\/\S+)/;
const START_TIMEOUT_MS = 120000;

/** Firefox, once spawned: every exit path of the host stops it. */
let firefox: ChildProcess | undefined;
/** The orderly stop, set once the session is up; before that a signal kills Firefox at once. */
let gracefulStop: (() => void) | undefined;
let readyFile: string | undefined;

function killFirefox() {
  try {
    firefox?.kill('SIGKILL');
  } catch {
    // Already gone.
  }
}

function fail(error: string): never {
  killFirefox();
  if (readyFile) {
    try {
      writeFileSync(
        readyFile,
        JSON.stringify({ ok: false, error } satisfies HostReady)
      );
    } catch {
      // The opener notices the host exit instead.
    }
  }
  process.exit(1);
}

const messageOf = (error: unknown) =>
  error instanceof Error ? error.message : String(error);

function onSignal() {
  if (gracefulStop) gracefulStop();
  else {
    killFirefox();
    process.exit(1);
  }
}

/** True when the presented path is exactly `/<token>`; constant time over equal-length digests. */
export function tokenPathMatches(url: string | undefined, token: string) {
  const want = Buffer.from(`/${token}`);
  const got = Buffer.from(url ?? '');
  return got.length === want.length && timingSafeEqual(got, want);
}

async function main() {
  const config = JSON.parse(
    readFileSync(process.argv[2], 'utf8')
  ) as HostConfig;
  readyFile = config.readyFile;
  mkdirSync(config.profileDir, { recursive: true, mode: 0o700 });
  writeFileSync(
    join(config.profileDir, 'user.js'),
    userJs({ ...PROFILE_PREFS, ...config.prefs })
  );
  const child = spawn(
    config.firefoxPath,
    [
      '--no-remote',
      '--profile',
      config.profileDir,
      `--remote-debugging-port=${config.port}`,
      ...(config.headless ? ['--headless'] : []),
      config.url || 'about:blank',
    ],
    { stdio: ['ignore', 'ignore', 'pipe'] }
  );
  firefox = child;
  if (child.pid) writeFileSync(config.pidFile, String(child.pid));
  let stderrTail = '';
  const listening = new Promise<string>((resolve, reject) => {
    const timer = setTimeout(
      () =>
        reject(
          new Error(
            `Firefox did not start WebDriver BiDi within ${START_TIMEOUT_MS / 1000}s`
          )
        ),
      START_TIMEOUT_MS
    );
    child.stderr.on('data', (chunk: Buffer) => {
      stderrTail = (stderrTail + chunk.toString()).slice(-2000);
      const match = LISTENING.exec(stderrTail);
      if (match) {
        clearTimeout(timer);
        resolve(match[1]);
      }
    });
    child.once('error', error => {
      clearTimeout(timer);
      reject(new Error(`Firefox did not launch: ${error.message}`));
    });
    child.once('exit', code => {
      clearTimeout(timer);
      reject(
        new Error(
          `Firefox exited with code ${code} before it was ready: ${stderrTail.trim().slice(-300)}`
        )
      );
    });
  });
  let bidiUrl: string;
  try {
    bidiUrl = await listening;
  } catch (error) {
    fail(messageOf(error));
  }
  const upstream = await connectBidi(`${bidiUrl}/session`).catch(error =>
    fail(messageOf(error))
  );
  let created: Record<string, unknown>;
  try {
    // Prompts stay open until a plan answers them (dialog setting); a plan dismisses by default.
    created = await upstream.send('session.new', {
      capabilities: {
        alwaysMatch: { unhandledPromptBehavior: { default: 'ignore' } },
      },
    });
  } catch (error) {
    fail(messageOf(error));
  }
  const capabilities = (created.capabilities ?? {}) as Record<string, unknown>;

  // Relay: clients speak BiDi without session.new; ids are remapped so concurrent clients cannot collide.
  const clients = new Set<Peer>();
  const routes = new Map<number, { peer: Peer; id: unknown }>();
  let nextUpstream = 1000;
  const socket = upstream.socket;
  socket.addEventListener('message', event => {
    const text = String(event.data);
    let message: { id?: unknown; type?: unknown };
    try {
      message = JSON.parse(text);
    } catch {
      return;
    }
    if (message.type === 'event') {
      for (const peer of clients) peer.send(text);
      return;
    }
    const route =
      typeof message.id === 'number' ? routes.get(message.id) : undefined;
    if (!route) return;
    routes.delete(message.id as number);
    if (!route.peer.closed)
      route.peer.send(JSON.stringify({ ...message, id: route.id }));
  });
  const token = randomBytes(24).toString('hex');
  const server = createServer((_req, res) => {
    res.writeHead(404).end();
  });
  server.on('upgrade', (req, sock, head) => {
    if (!tokenPathMatches(req.url, token)) {
      sock.destroy();
      return;
    }
    const peer: Peer | null = acceptWebSocket(req, sock, head, {
      message(text) {
        let message: { id?: unknown };
        try {
          message = JSON.parse(text);
        } catch {
          return;
        }
        if (!peer) return;
        const id = nextUpstream++;
        routes.set(id, { peer, id: message.id });
        socket.send(JSON.stringify({ ...message, id }));
      },
      close() {
        if (!peer) return;
        clients.delete(peer);
        for (const [id, route] of routes)
          if (route.peer === peer) routes.delete(id);
      },
    });
    if (peer) clients.add(peer);
  });
  await new Promise<void>(resolve => server.listen(0, '127.0.0.1', resolve));
  const address = server.address();
  const relayPort = typeof address === 'object' && address ? address.port : 0;

  let stopping = false;
  const stop = () => {
    if (stopping) return;
    stopping = true;
    upstream.send('browser.close', {}, 3000).catch(() => {});
    setTimeout(() => {
      child.kill('SIGKILL');
      process.exit(0);
    }, 4000).unref();
  };
  child.once('exit', () => process.exit(0));
  socket.addEventListener('close', () => {
    if (!stopping) stop();
  });
  gracefulStop = stop;
  writeFileSync(
    config.readyFile,
    JSON.stringify({
      ok: true,
      relayUrl: `ws://127.0.0.1:${relayPort}/${token}`,
      sessionId: String(created.sessionId),
      firefoxPid: child.pid,
      version:
        typeof capabilities.browserVersion === 'string'
          ? capabilities.browserVersion
          : undefined,
    } satisfies HostReady)
  );
}

if (process.argv[2]) {
  // Registered before Firefox spawns: no failure or signal leaves it running.
  process.on('SIGTERM', onSignal);
  process.on('SIGINT', onSignal);
  process.on('uncaughtException', error => fail(messageOf(error)));
  process.on('unhandledRejection', reason => fail(messageOf(reason)));
  await main().catch(error => fail(messageOf(error)));
}
