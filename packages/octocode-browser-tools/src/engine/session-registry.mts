// Where this workspace's browser sessions are recorded, and which one a command without an explicit
// port should use. Reads files and probes localhost only, so the sandboxed runner can import it.
import { randomBytes } from 'crypto';
import {
  mkdirSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'fs';
import { homedir } from 'os';
import { basename, dirname, join, resolve } from 'path';
import {
  OCTOCODE_DIR,
  PACKAGE_TMP,
  cdpHttp,
  packageTmpDir,
} from './engine-io.mjs';

type OctocodeConfigMod = {
  getOctocodeHome?: (env?: Record<string, string | undefined>) => string;
  propagateOctocodeEnv?: (opts?: { cwd?: string; trusted?: boolean }) => void;
};

async function loadOctocodeConfig(): Promise<OctocodeConfigMod | undefined> {
  for (const rel of ['./octocode-config.mjs', './engine/octocode-config.mjs']) {
    try {
      const url = new URL(rel, import.meta.url);
      return (await import(url.href)) as OctocodeConfigMod;
    } catch {
      // Running directly from src/ (unbuilt) or a stubbed fixture without octocode-config.mjs.
    }
  }
  return undefined;
}

const octocodeConfig = await loadOctocodeConfig();

/** Resolves the Octocode home directory via `@octocodeai/config` (`OCTOCODE_HOME` -> `~/.octocode`). */
export function resolveOctocodeHome(
  env: Record<string, string | undefined> = process.env
): string {
  if (octocodeConfig?.getOctocodeHome) {
    return octocodeConfig.getOctocodeHome(env);
  }
  const base = env.HOME?.trim() || env.USERPROFILE?.trim() || homedir();
  const override = env.OCTOCODE_HOME?.trim();
  if (override) {
    if (override === '~') return resolve(base);
    if (override.startsWith('~/') || override.startsWith('~\\')) {
      return resolve(join(base, override.slice(2)));
    }
    return resolve(override);
  }
  return join(base, OCTOCODE_DIR);
}

/** Propagates Octocode `.env` / `OCTOCODE_HOME` into `process.env` when `octocode-config.mjs` is present. */
export function propagateOctocodeEnvIfAvailable(cwd = process.cwd()): void {
  octocodeConfig?.propagateOctocodeEnv?.({ cwd, trusted: true });
}

export const STATE_SUBPATH = [OCTOCODE_DIR, ...PACKAGE_TMP, 'browser-state'];
export const DEFAULT_PORT = '9222';
export const stateDirFor = (workspace: string) =>
  join(workspace, ...STATE_SUBPATH);
export const sessionFileIn = (stateDir: string, port: string) =>
  join(stateDir, `cdp-session-${port}.json`);
export const profileDirIn = (stateDir: string, port: string) =>
  join(stateDir, `cdp-chrome-profile-${port}`);
export const activeFileIn = (stateDir: string) =>
  join(stateDir, 'active-session.json');
export const SESSION_TMP_KEY_RE = /^(?:s-\d+-[0-9a-f]{8}|port-\d+)$/;
const MINTED_SESSION_TMP_KEY_RE = /^s-\d+-[0-9a-f]{8}$/;
export const sessionTmpStateFileIn = (stateDir: string, port: string) =>
  join(stateDir, `session-tmp-${port}.json`);

/** Mints (when `fresh` or missing) or reuses the per-session tmp folder under `.octocode/octocode-browser-tools/tmp/sessions/<key>`. */
export function ensureSessionTmpDir(
  workspace: string,
  port: string,
  { fresh = false }: { fresh?: boolean } = {}
): { sessionKey: string; dir: string; relDir: string } {
  const stateDir = stateDirFor(workspace);
  mkdirSync(stateDir, { recursive: true, mode: 0o700 });
  const stateFile = sessionTmpStateFileIn(stateDir, port);
  const existing = !fresh
    ? (readJson(stateFile) as { sessionKey?: unknown } | null)?.sessionKey
    : undefined;
  const sessionKey =
    typeof existing === 'string' && MINTED_SESSION_TMP_KEY_RE.test(existing)
      ? existing
      : `s-${port}-${randomBytes(4).toString('hex')}`;
  if (sessionKey !== existing) {
    writeFileSync(
      stateFile,
      JSON.stringify({ sessionKey, port, createdAt: Date.now() }),
      { mode: 0o600 }
    );
  }
  const dir = join(
    packageTmpDir(join(workspace, OCTOCODE_DIR)),
    'sessions',
    sessionKey
  );
  mkdirSync(dir, { recursive: true, mode: 0o700 });
  const relDir = [OCTOCODE_DIR, ...PACKAGE_TMP, 'sessions', sessionKey].join(
    '/'
  );
  return { sessionKey, dir, relDir };
}

/** The workspace-relative tmp folder commands from `workspace` use for `port`, read without writing any state. */
export function sessionTmpRelDir(workspace: string, port: string): string {
  const dir = sessionTmpDir(join(workspace, OCTOCODE_DIR), port);
  return [OCTOCODE_DIR, ...PACKAGE_TMP, 'sessions', basename(dir)].join('/');
}

/** Clears the active session-tmp pointer on cleanup while leaving captured artifacts readable until pruned. */
export function clearSessionTmpState(stateDir: string, port: string) {
  try {
    rmSync(sessionTmpStateFileIn(stateDir, port), { force: true });
  } catch {
    // Best effort.
  }
}

/** Resolves the dedicated tmp folder of the browser session on `port` (or the active session when `port` is omitted). */
export function sessionTmpDir(octocodeDir: string, port?: string): string {
  const stateDir = join(octocodeDir, ...PACKAGE_TMP, 'browser-state');
  let effectivePort = port && /^\d+$/.test(port) ? port : undefined;
  if (!effectivePort) {
    const active = readJson(activeFileIn(stateDir));
    if (
      isActive(active) &&
      typeof active.port === 'string' &&
      /^\d+$/.test(active.port)
    ) {
      effectivePort = active.port;
    }
  }
  if (!effectivePort) return packageTmpDir(octocodeDir);
  const stored = (
    readJson(sessionTmpStateFileIn(stateDir, effectivePort)) as {
      sessionKey?: unknown;
    } | null
  )?.sessionKey;
  const key =
    typeof stored === 'string' && SESSION_TMP_KEY_RE.test(stored)
      ? stored
      : `port-${effectivePort}`;
  return join(packageTmpDir(octocodeDir), 'sessions', key);
}

/** The /json/version fields this package reads. */
export type ChromeVersion = { Browser: string; webSocketDebuggerUrl: string };

/** The session file open-browser writes for an isolated browser it launched. */
export type TrackedSession = {
  pid: number;
  // open-browser writes the port as a string; readers compare String(port) all the same.
  port: string | number;
  profileDir?: string;
  headless?: boolean;
  isolated?: boolean;
  startedAt?: number;
  chromePath?: string;
  wsUrl?: string;
};

/** The browser the last `open` made ready, whether launched or reused. */
export type ActiveSession = {
  port: string;
  pid?: number;
  wsUrl: string;
  openedAt: number;
  reused: boolean;
  /** The tab `open --url` made on a reused browser: commands without a target use it while it exists. */
  targetId?: string;
};

/** Chrome's /json/version on port, or null when nothing answers within 2s. */
export async function checkRunning(
  port: string
): Promise<ChromeVersion | null> {
  try {
    return await cdpHttp(port, '/json/version', { timeoutMs: 2000 });
  } catch {
    return null;
  }
}

function readJson(file: string): unknown {
  try {
    return JSON.parse(readFileSync(file, 'utf8'));
  } catch {
    return null;
  }
}

const isSession = (value: unknown): value is TrackedSession =>
  typeof value === 'object' &&
  value !== null &&
  'pid' in value &&
  'port' in value;

/** The session file open-browser wrote; a damaged or foreign file reads as no session. */
export function readSession(sessionFile: string): TrackedSession | null {
  const value = readJson(sessionFile);
  return isSession(value) ? value : null;
}

const isActive = (value: unknown): value is ActiveSession =>
  typeof value === 'object' &&
  value !== null &&
  'port' in value &&
  'openedAt' in value;

/** `isolated` means not the real profile; a visible launch keeps its profile per port too. */
export const isolatedProfileNote = (headless: boolean, port: string) =>
  `${headless ? 'Headless' : 'Visible'} isolated profile, persistent for port ${port} until cleanup; not your real browser profile.`;

/** Records the browser `open` made ready, so later commands without a port find it. */
export function recordActiveSession(
  stateDir: string,
  active: Omit<ActiveSession, 'openedAt'>
) {
  mkdirSync(stateDir, { recursive: true, mode: 0o700 });
  const file = activeFileIn(stateDir);
  const prev = readJson(file);
  const preservedTargetId =
    active.targetId === undefined &&
    active.reused &&
    isActive(prev) &&
    prev.port === active.port
      ? prev.targetId
      : active.targetId;
  writeFileSync(
    file,
    JSON.stringify({
      ...active,
      ...(preservedTargetId ? { targetId: preservedTargetId } : {}),
      openedAt: Date.now(),
    }),
    { mode: 0o600 }
  );
}

/** Clears `active-session.json` when it points at `port` so subsequent calls do not probe a cleaned-up port. */
export function clearMatchingActiveSession(stateDir: string, port: string) {
  const file = activeFileIn(stateDir);
  const active = readJson(file);
  if (isActive(active) && active.port === port) {
    try {
      rmSync(file, { force: true });
    } catch {
      // Best effort.
    }
  }
}

/** Machine-level session backup path so orphaned browsers survive deletion of a scratch workspace directory. */
export function machineSessionFile(port: string): string | null {
  const override = process.env.OCTO_MACHINE_SESSION_DIR?.trim();
  const octocodeHome = resolveOctocodeHome();
  const dir =
    override ||
    (octocodeHome ? join(octocodeHome, 'chrome-devtools', 'sessions') : '');
  return dir ? join(dir, `cdp-session-${port}.json`) : null;
}

export function writeMachineSession(port: string, session: TrackedSession) {
  const file = machineSessionFile(port);
  if (!file) return;
  try {
    mkdirSync(dirname(file), { recursive: true, mode: 0o700 });
    writeFileSync(file, JSON.stringify(session), { mode: 0o600 });
  } catch {
    // Best effort inside read-only-home sandboxes.
  }
}

export function removeMachineSession(port: string) {
  const file = machineSessionFile(port);
  if (!file) return;
  try {
    rmSync(file, { force: true });
  } catch {
    // Best effort.
  }
}

/** The tab the last `open --url` selected on this port, if the active session record names one. */
export function selectedTargetId(
  stateDir: string,
  port: string
): string | undefined {
  const active = readJson(activeFileIn(stateDir));
  return isActive(active) &&
    active.port === port &&
    typeof active.targetId === 'string'
    ? active.targetId
    : undefined;
}

export type RecordedSession = {
  port: string;
  pid?: number;
  wsUrl?: string;
  openedAt: number;
};

/** Every session this workspace recorded (the active file and each per-port session file), newest first. */
export function recordedSessions(stateDir: string): RecordedSession[] {
  const byPort = new Map<string, RecordedSession>();
  let names: string[] = [];
  try {
    names = readdirSync(stateDir);
  } catch {
    return [];
  }
  for (const name of names) {
    const port = /^cdp-session-(\d+)\.json$/.exec(name)?.[1];
    const session = port && readSession(join(stateDir, name));
    if (port && session)
      byPort.set(port, {
        port,
        pid: session.pid,
        wsUrl: session.wsUrl,
        openedAt: session.startedAt ?? 0,
      });
  }
  const active = readJson(activeFileIn(stateDir));
  if (isActive(active))
    byPort.set(active.port, {
      port: active.port,
      pid: active.pid,
      wsUrl: active.wsUrl,
      openedAt: active.openedAt,
    });
  return [...byPort.values()].toSorted((a, b) => b.openedAt - a.openedAt);
}

/** Recorded sessions whose browser answers now, newest first. */
export async function liveSessions(stateDir: string, probe = checkRunning) {
  const recorded = recordedSessions(stateDir);
  const answers = await Promise.all(recorded.map(s => probe(s.port)));
  return recorded.filter((_, index) => answers[index]);
}

/** Why a probe of Chrome's DevTools endpoint failed, in words an agent can act on. */
export function probeFailure(error: unknown): string {
  if (!(error instanceof Error)) return String(error);
  if (error.name === 'TimeoutError' || error.name === 'AbortError')
    return 'timed out';
  const status = /CDP HTTP (\d+)/.exec(error.message)?.[1];
  if (status) return `HTTP status ${status}`;
  const cause = error.cause instanceof Error ? error.cause : undefined;
  const code = cause && 'code' in cause ? String(cause.code) : undefined;
  if (code === 'ECONNREFUSED') return 'connection refused';
  return code ?? cause?.message ?? error.message;
}

/** The message for a command whose port has no Chrome, naming live sessions this workspace recorded. */
export function noChromeMessage(
  port: string,
  cause: string,
  live: readonly { port: string }[]
) {
  const others = live.filter(s => s.port !== port).map(s => s.port);
  const hint = others.length
    ? `A browser opened by this workspace runs on ${others.join(', ')}: pass connection.port ${others[0]}, or call open.`
    : 'Call open to launch one; for a Chrome this package did not launch, ask the user, then call open with its port, attach: true and acknowledge: true.';
  return `No Chrome on port ${port} (${cause}). ${hint}`;
}

export type ResolvedPort = {
  port: string;
  source: 'explicit' | 'recorded' | 'default';
};

/** The explicit port, else the newest live recorded session's, else 9222. */
export async function resolvePort(
  explicit: string | undefined,
  stateDir: string,
  probe = checkRunning
): Promise<ResolvedPort> {
  if (explicit !== undefined) return { port: explicit, source: 'explicit' };
  const [latest] = await liveSessions(stateDir, probe);
  return latest
    ? { port: latest.port, source: 'recorded' }
    : { port: DEFAULT_PORT, source: 'default' };
}
