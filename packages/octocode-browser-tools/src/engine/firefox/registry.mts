// Which browser a port holds. open writes the per-port session file with browser: 'firefox'; every later call reads it.
import { existsSync, readFileSync } from 'node:fs';
import { getProcessCommand } from '../browser-process.mjs';
import {
  activeFileIn,
  sessionFileIn,
  stateDirFor,
} from '../session-registry.mjs';

/** The session file a Firefox open writes (the Chrome session file name, with browser: 'firefox'). */
export type FirefoxSession = {
  browser: 'firefox';
  /** The host process that owns Firefox and the BiDi session. */
  pid: number;
  firefoxPid?: number;
  port: string;
  profileDir: string;
  headless: boolean;
  isolated: true;
  startedAt: number;
  firefoxPath: string;
  version?: string;
  /** Loopback relay to the single BiDi session; the path carries a random token. */
  relayUrl: string;
  sessionId: string;
};

function readJson(file: string): unknown {
  try {
    return JSON.parse(readFileSync(file, 'utf8'));
  } catch {
    return null;
  }
}

const isFirefox = (value: unknown): value is FirefoxSession =>
  typeof value === 'object' &&
  value !== null &&
  (value as { browser?: unknown }).browser === 'firefox' &&
  typeof (value as { relayUrl?: unknown }).relayUrl === 'string';

export const firefoxProfileDir = (stateDir: string, port: string) =>
  `${stateDir}/firefox-profile-${port}`;

/** The Firefox session recorded for this port, else undefined. */
export function firefoxSessionOn(
  workspace: string,
  port: string
): FirefoxSession | undefined {
  const value = readJson(sessionFileIn(stateDirFor(workspace), port));
  return isFirefox(value) ? value : undefined;
}

/** Whether an OS process answers signal 0. */
export function pidAlive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return (error as NodeJS.ErrnoException).code === 'EPERM';
  }
}

/** Whether a process command line is this session's Firefox host (host.mjs, started for this profile). */
export function hostCommandMatches(
  command: string,
  session: Pick<FirefoxSession, 'profileDir'>
) {
  return (
    /(^|[\\/])host\.mjs(\s|$)/.test(command) &&
    command.includes(session.profileDir)
  );
}

/** Whether a process command line is this session's Firefox (its port flag and its profile). */
export function firefoxCommandMatches(
  command: string,
  session: Pick<FirefoxSession, 'profileDir' | 'port'>
) {
  return (
    /firefox/i.test(command) &&
    command.includes(`--remote-debugging-port=${session.port}`) &&
    command.includes(session.profileDir)
  );
}

/** The recorded host pid, only while that pid still runs this session's host (a reused pid is not). */
export function liveHostPid(
  session: Pick<FirefoxSession, 'pid' | 'profileDir'>
): boolean {
  return (
    pidAlive(session.pid) &&
    hostCommandMatches(getProcessCommand(session.pid), session)
  );
}

/** The recorded Firefox pid, only while it still runs this session's Firefox. */
export function liveFirefoxPid(
  session: Pick<FirefoxSession, 'firefoxPid' | 'profileDir' | 'port'>
): boolean {
  return (
    session.firefoxPid !== undefined &&
    pidAlive(session.firefoxPid) &&
    firefoxCommandMatches(getProcessCommand(session.firefoxPid), session)
  );
}

/** The explicit port of an engine argv (`--port N`), else the newest open's active port. */
export function portOfArgs(
  args: readonly string[],
  workspace: string
): string | undefined {
  const at = args.indexOf('--port');
  if (at >= 0 && args[at + 1]) return args[at + 1];
  const active = readJson(activeFileIn(stateDirFor(workspace)));
  return typeof active === 'object' && active !== null && 'port' in active
    ? String(active.port)
    : undefined;
}

/** The live Firefox session a call without or with `--port` addresses, else undefined. */
export function firefoxSessionForArgs(
  args: readonly string[],
  workspace: string
): FirefoxSession | undefined {
  const port = portOfArgs(args, workspace);
  if (!port || !existsSync(stateDirFor(workspace))) return undefined;
  const session = firefoxSessionOn(workspace, port);
  return session && liveHostPid(session) ? session : undefined;
}
