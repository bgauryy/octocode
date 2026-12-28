// Client for the isolated Chrome pipe host (PWA.* over --remote-debugging-pipe + persistent target state).
// Reads the host's 0600 state file from the workspace browser-state folder (readable inside the runner
// sandbox) and calls its loopback RPC with the bearer token.
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { stateDirFor } from './session-registry.mjs';

/** What the host records for one port: where its RPC listens and the token it requires. */
export type PipeHostInfo = {
  port: string;
  hostPid: number;
  chromePid: number;
  pipePort: number;
  pipeToken: string;
  startedAt?: number;
};

export const pipeHostFileIn = (stateDir: string, port: string | number) =>
  join(stateDir, `cdp-pipe-host-${port}.json`);

/** The host record of a port, or undefined when no isolated host serves it. */
export function readPipeHost(
  port: string | number,
  workspace = process.cwd()
): PipeHostInfo | undefined {
  try {
    const raw: unknown = JSON.parse(
      readFileSync(pipeHostFileIn(stateDirFor(workspace), port), 'utf8')
    );
    if (typeof raw !== 'object' || raw === null) return undefined;
    const { hostPid, chromePid, pipePort, pipeToken } = raw as Record<
      string,
      unknown
    >;
    if (
      typeof hostPid !== 'number' ||
      typeof pipePort !== 'number' ||
      typeof pipeToken !== 'string'
    )
      return undefined;
    return {
      ...(raw as PipeHostInfo),
      port: String(port),
      hostPid,
      chromePid: typeof chromePid === 'number' ? chromePid : 0,
      pipePort,
      pipeToken,
    };
  } catch {
    return undefined;
  }
}

/** Domains Chrome registers only on the pipe connection. */
export function isPipeOnlyMethod(method: string): boolean {
  return method.startsWith('PWA.');
}

/**
 * Standard CDP methods whose state the host keeps alive across calls. A step opts in with scope
 * "browser" (page-bound methods never run there otherwise); the params stay the standard ones.
 */
const PERSISTENT_ACTIONS: Record<string, string> = {
  'Debugger.setBreakpointByUrl': 'logpoint.set',
  'Debugger.removeBreakpoint': 'logpoint.clear',
  'Page.startScreencast': 'screencast.start',
  'Page.stopScreencast': 'screencast.stop',
  'Network.setBlockedURLs': 'blocked.set',
  'Network.setExtraHTTPHeaders': 'headers.set',
};

export function persistentAction(
  method: string,
  scope: string | undefined
): string | undefined {
  return scope === 'browser' ? PERSISTENT_ACTIONS[method] : undefined;
}

export async function sendChromeHostCommand(
  port: string,
  action: string,
  params: Record<string, unknown> = {},
  workspace = process.cwd()
): Promise<Record<string, unknown>> {
  const host = readPipeHost(port, workspace);
  if (!host)
    throw new Error(
      `${action} needs the pipe host of an isolated Chrome launched by open (--remote-debugging-pipe) on port ${port}; an attached, remote or default browser has none`
    );
  let response: Response;
  try {
    response = await fetch(`http://127.0.0.1:${host.pipePort}/rpc`, {
      method: 'POST',
      headers: {
        authorization: `Bearer ${host.pipeToken}`,
        'content-type': 'application/json',
      },
      body: JSON.stringify({ action, params }),
      signal: AbortSignal.timeout(60_000),
    });
  } catch (error) {
    throw new Error(
      `Chrome pipe host on port ${port} did not answer (${error instanceof Error ? error.message : String(error)}); reopen the browser with open`,
      { cause: error }
    );
  }
  const body = (await response.json().catch(() => ({}))) as {
    ok?: boolean;
    result?: Record<string, unknown>;
    error?: string;
  };
  if (!response.ok || body.ok === false)
    throw new Error(
      body.error ?? `Chrome pipe host answered ${response.status}`
    );
  return body.result ?? {};
}
