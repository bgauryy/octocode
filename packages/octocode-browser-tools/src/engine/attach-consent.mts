// Consent to act on a browser this package did not launch. `open` asks for it once (attach,
// defaultBrowser or remote with acknowledge) and every BROWSER_READY records the browser it reported
// for the port; every other route that reaches the port's pages (runner commands with or without a tab
// selector, tabs, proxy, cookie import and export, cleanup of tracked contexts) passes only for that
// browser or one this package launched. The approval names one browser launch: the runner and the
// proxy check that the browser they connect to is still that launch. A call on an approved browser
// that names another browser's DevTools endpoint (a page there can drive that browser) needs that
// browser's consent too.
//
// The consent record is the workspace's session meta file. It is not tamper-proof: a process that
// can write the workspace can also reach the DevTools port directly, so this gate is an agent policy,
// not an OS boundary.
import { discoverListenerSession } from './browser-session.mjs';
import {
  BROWSER_ENDPOINT_FLAG,
  DEVTOOLS_PROBE_MS,
  NO_BROWSER,
  browserEndpoint,
  loopbackProbeHost,
} from './cdp-runner-guard.mjs';
import {
  originAndPath,
  readSessionMeta,
  updateSessionMeta,
} from './session-meta.mjs';
import {
  type ChromeVersion,
  checkRunning,
  resolvePort,
  stateDirFor,
} from './session-registry.mjs';

export const attachConsentMessage = (port: string) =>
  `A browser this package did not launch is listening on port ${port}. Acting on its tabs exposes its logged-in pages and cookies: ask the user, then call open with port: ${port}, attach: true and acknowledge: true; later calls on this port use that consent until the browser restarts.`;

/** What the consent check decided for one port. */
export type AttachDecision = {
  /** The port checked: the explicit one, else the one the runner resolves. */
  port: string;
  /** Why the call must not reach that browser; unset when it may. */
  refusal?: string;
  /** The approved browser launch (`/devtools/browser/<id>`); unset when no browser answered. */
  endpoint?: string;
};

/** Refusal for the browser `version` describes on `port`, or undefined when this workspace may act on it. */
async function browserRefusal(
  port: string,
  version: ChromeVersion,
  endpoint: string,
  workspace: string
): Promise<string | undefined> {
  if (readSessionMeta(port, workspace).browserEndpoint === endpoint)
    return undefined;
  const owner = await discoverListenerSession(version, port);
  if (!owner.session) return attachConsentMessage(port);
  // A launch this workspace made stays its own: later calls skip the process lookup. Another
  // workspace's browser gets no state here.
  if (owner.workspace === workspace)
    updateSessionMeta(port, { browserEndpoint: endpoint }, workspace);
  return undefined;
}

/**
 * The consent decision for the browser on `port` (the explicit port, else the one the runner
 * resolves). It passes when nothing answers there (the runner reports that itself), when `open`
 * reported this very browser for the port in this workspace, or when this package launched it.
 */
export async function attachDecision(
  explicitPort: string | undefined,
  workspace = process.cwd()
): Promise<AttachDecision> {
  const { port } = await resolvePort(explicitPort, stateDirFor(workspace));
  const version = await checkRunning(port);
  const endpoint = browserEndpoint(version?.webSocketDebuggerUrl);
  if (!version || !endpoint) return { port };
  const refusal = await browserRefusal(port, version, endpoint, workspace);
  return refusal ? { port, refusal } : { port, endpoint };
}

/** Why a call must not reach the browser on `port`, or undefined when it may (see attachDecision). */
export async function attachRefusal(
  explicitPort: string | undefined,
  workspace = process.cwd()
): Promise<string | undefined> {
  return (await attachDecision(explicitPort, workspace)).refusal;
}

// ---------- the approved launch, handed to the runner and the proxy ----------

/** The launch `decision` approved, as the runner flag value: NO_BROWSER when no browser answered. */
export const approvedLaunch = (decision: AttachDecision) =>
  decision.endpoint ?? NO_BROWSER;

/** The runner arguments that bind a run to the launch `decision` approved (see browserSwapRefusal). */
export const approvedLaunchArgs = (decision: AttachDecision) => [
  BROWSER_ENDPOINT_FLAG,
  approvedLaunch(decision),
];

// ---------- another browser's DevTools endpoint named by a call ----------

/** Every string in a call's input; text that holds JSON is searched inside as well. */
function stringsIn(value: unknown, found: string[] = [], seen = new Set()) {
  if (typeof value === 'string') {
    found.push(value);
    const text = value.trim();
    if (/^[[{]/.test(text))
      try {
        stringsIn(JSON.parse(text), found, seen);
      } catch {
        // Not JSON: the text itself was searched.
      }
  } else if (typeof value === 'object' && value !== null && !seen.has(value)) {
    seen.add(value);
    for (const item of Object.values(value)) stringsIn(item, found, seen);
  }
  return found;
}

const URL_CANDIDATE = /(?:\b(?:https?|wss?):|[\\/]{2})[^\s'"`<>(){}]*/gi;

/** The http(s) and ws(s) URLs a text names, parsed the way a browser parses them. */
function urlsIn(text: string): URL[] {
  const urls: URL[] = [];
  for (const [match] of text.matchAll(URL_CANDIDATE)) {
    const candidate = /^[\\/]/.test(match) ? `http:${match}` : match;
    // Trailing punctuation of the surrounding text (`url,` or `url;`) is not part of the URL.
    for (const form of [candidate, candidate.replace(/[^\w/\]]+$/, '')]) {
      try {
        const url = new URL(form);
        if (/^(https?|wss?):$/.test(url.protocol)) urls.push(url);
        break;
      } catch {
        // Try the trimmed form, then give up: a browser would not load it either.
      }
    }
  }
  return urls;
}

async function probeVersion(
  host: string,
  port: string
): Promise<ChromeVersion | null> {
  if (host === '127.0.0.1') return checkRunning(port);
  try {
    const res = await fetch(`http://${host}:${port}/json/version`, {
      signal: AbortSignal.timeout(DEVTOOLS_PROBE_MS),
    });
    return res.ok ? ((await res.json()) as ChromeVersion) : null;
  } catch {
    return null;
  }
}

/**
 * Refusal when the call's input (`reached`: plan, URLs, script text, options) names a loopback URL
 * served by another browser's DevTools endpoint that this workspace may not act on. A page loaded
 * from that origin can open the other browser's page sockets, so sending an approved browser there
 * needs the other browser's consent as well. The call's own port (`ownPort`) is that browser.
 */
export async function devtoolsReachRefusal(
  reached: unknown,
  ownPort: string,
  workspace = process.cwd()
): Promise<string | undefined> {
  const targets = new Map<string, { host: string; port: string; url: URL }>();
  for (const text of stringsIn(reached))
    for (const url of urlsIn(text)) {
      const host = loopbackProbeHost(url.hostname);
      const port =
        url.port || (/^(https|wss):$/.test(url.protocol) ? '443' : '80');
      if (!host || port === ownPort) continue;
      targets.set(`${host}:${port}`, { host, port, url });
    }
  const refusals = await Promise.all(
    [...targets.values()].map(async ({ host, port, url }) => {
      const version = await probeVersion(host, port);
      const endpoint = browserEndpoint(version?.webSocketDebuggerUrl);
      if (!version || !endpoint) return undefined;
      const refusal = await browserRefusal(port, version, endpoint, workspace);
      return refusal
        ? `${originAndPath(url.href)} is the DevTools endpoint of another browser; a page loaded from it can drive that browser. ${refusal}`
        : undefined;
    })
  );
  return refusals.find(Boolean);
}

/** attachDecision for the call's port, refused as well when the call reaches another browser's DevTools endpoint. */
export async function callConsent(
  explicitPort: string | undefined,
  reached: unknown,
  workspace = process.cwd()
): Promise<AttachDecision> {
  const decision = await attachDecision(explicitPort, workspace);
  if (decision.refusal) return decision;
  const refusal = await devtoolsReachRefusal(reached, decision.port, workspace);
  return refusal ? { port: decision.port, refusal } : decision;
}
