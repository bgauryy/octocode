// Which browser a port holds. open writes safari-session-<port>.json; every later call reads it.
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { getProcessCommand } from '../browser-process.mjs';
import { activeFileIn, stateDirFor } from '../session-registry.mjs';

/** The session file a Safari open writes. */
export type SafariSession = {
  browser: 'safari';
  port: string;
  /** The host process that owns safaridriver and the WebDriver session. */
  hostPid: number;
  /** The safaridriver process the host spawned. */
  driverPid: number;
  driverPort: number;
  driverPath: string;
  sessionId: string;
  version?: string;
  startedAt: number;
};

export const safariSessionFile = (stateDir: string, port: string) =>
  join(stateDir, `safari-session-${port}.json`);
export const safariRefsFile = (stateDir: string, port: string) =>
  join(stateDir, `safari-refs-${port}.json`);

function readJson(file: string): unknown {
  try {
    return JSON.parse(readFileSync(file, 'utf8'));
  } catch {
    return null;
  }
}

const isSafari = (value: unknown): value is SafariSession =>
  typeof value === 'object' &&
  value !== null &&
  (value as { browser?: unknown }).browser === 'safari' &&
  typeof (value as { driverPort?: unknown }).driverPort === 'number' &&
  typeof (value as { sessionId?: unknown }).sessionId === 'string';

/** The Safari session recorded for this port, else undefined. */
export function safariSessionOn(
  workspace: string,
  port: string
): SafariSession | undefined {
  const value = readJson(safariSessionFile(stateDirFor(workspace), port));
  return isSafari(value) ? value : undefined;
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

/** Whether a command line is this session's Safari host (host.mjs started for this port and state folder). */
export function hostCommandMatches(
  command: string,
  session: Pick<SafariSession, 'port'>,
  stateDir: string
) {
  return (
    /(^|[\\/])host\.mjs(\s|$)/.test(command) &&
    command.includes(`--safari-port=${session.port}`) &&
    command.includes(stateDir)
  );
}

/** Whether a command line is this session's driver: the recorded executable listening on the recorded port. */
export function driverCommandMatches(
  command: string,
  session: Pick<SafariSession, 'driverPath' | 'driverPort'>
) {
  return (
    command.includes(session.driverPath) &&
    new RegExp(`(^|\\s)(-p|--port)[ =]${session.driverPort}(\\s|$)`).test(
      command
    )
  );
}

/** The recorded host pid, only while that pid still runs this session's host (a reused pid is not). */
export function liveHostPid(session: SafariSession, workspace: string) {
  return (
    pidAlive(session.hostPid) &&
    hostCommandMatches(
      getProcessCommand(session.hostPid),
      session,
      stateDirFor(workspace)
    )
  );
}

/** The recorded driver pid, only while it still runs this session's driver. */
export function liveDriverPid(session: SafariSession) {
  return (
    pidAlive(session.driverPid) &&
    driverCommandMatches(getProcessCommand(session.driverPid), session)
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

/** The live Safari session a call without or with `--port` addresses, else undefined. */
export function safariSessionForArgs(
  args: readonly string[],
  workspace = process.cwd()
): SafariSession | undefined {
  const port = portOfArgs(args, workspace);
  if (!port || !existsSync(stateDirFor(workspace))) return undefined;
  const session = safariSessionOn(workspace, port);
  return session && liveHostPid(session, workspace) ? session : undefined;
}
