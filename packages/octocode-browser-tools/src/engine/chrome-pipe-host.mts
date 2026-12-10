// The Chrome pipe host: a detached process per port that owns an isolated Chrome. Chrome gets both
// --remote-debugging-port (every existing client keeps using it) and --remote-debugging-pipe, whose root
// session enables domains the port connection lacks (PWA.*). The host also keeps target-scoped state alive
// between tool calls: network routes, non-pausing logpoints and screencast recordings.
// Usage: chrome-pipe-host.mjs <launch-config.json>; the state file named in the config tells the opener
// where the loopback RPC listens. The RPC needs `Authorization: Bearer <token>`.
import { spawn } from 'node:child_process';
import type { ChildProcess } from 'node:child_process';
import { createHash, randomBytes, timingSafeEqual } from 'node:crypto';
import { StringDecoder } from 'node:string_decoder';
import {
  closeSync,
  mkdirSync,
  openSync,
  readFileSync,
  renameSync,
  rmSync,
  writeFileSync,
  appendFileSync,
} from 'node:fs';
import { createServer } from 'node:http';
import type { IncomingMessage, ServerResponse } from 'node:http';
import { join } from 'node:path';
import { connectCDP } from './cdp-connection.mjs';
import type { Payload, Session } from './cdp-connection.mjs';
import { OCTOCODE_DIR } from './engine-io.mjs';
import { errorMessage } from './error-message.mjs';
import { sessionTmpDir } from './session-registry.mjs';
import {
  resolveAndParseSourceMap,
  type ParsedMap,
} from './sourcemap-resolver.mjs';

/** The 0600 launch file `open` writes; the host deletes it as soon as it has read it. */
export type PipeHostConfig = {
  chromeBin: string;
  chromeArgs: string[];
  chromeLogPath: string;
  stateFile: string;
  port: string;
  token: string;
  workspace: string;
};

const MAX_BODY_BYTES = 8 * 1024 * 1024;
const DEFAULT_MAX_FRAMES = 120;
const MAX_LOG_ENTRIES = 1000;
const PIPE_TIMEOUT_MS = 30_000;

const tokenMatches = (header: string | undefined, token: string) => {
  const digest = (text: string) => createHash('sha256').update(text).digest();
  const got = digest((header ?? '').replace(/^Bearer /, ''));
  return timingSafeEqual(got, digest(token));
};

const escapeRegex = (text: string) =>
  text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

/** `*` is the only wildcard of a route URL pattern. */
const globToRegex = (glob: string) =>
  new RegExp(`^${glob.split('*').map(escapeRegex).join('.*')}$`);

// ---- the pipe connection (root session) ----

type PipeReply = {
  id?: number;
  result?: Payload;
  error?: { code?: number; message?: string };
};

function pipeConnection(chrome: ChildProcess) {
  const writer = chrome.stdio[3];
  const reader = chrome.stdio[4];
  if (!writer || !reader || !('write' in writer) || !('on' in reader))
    throw new Error('Chrome did not open the debugging pipe');
  writer.on('error', () => {});
  reader.on('error', () => {});
  const pending = new Map<
    number,
    { resolve: (value: Payload) => void; reject: (error: Error) => void }
  >();
  let nextId = 1;
  const decoder = new StringDecoder('utf8');
  let buffered = '';
  reader.on('data', (chunk: Buffer) => {
    buffered += decoder.write(chunk);
    for (
      let end = buffered.indexOf('\0');
      end >= 0;
      end = buffered.indexOf('\0')
    ) {
      const frame = buffered.slice(0, end);
      buffered = buffered.slice(end + 1);
      let reply: PipeReply;
      try {
        reply = JSON.parse(frame);
      } catch {
        continue;
      }
      const entry = reply.id === undefined ? undefined : pending.get(reply.id);
      if (!entry || reply.id === undefined) continue;
      pending.delete(reply.id);
      if (reply.error)
        entry.reject(
          new Error(`${reply.error.message ?? 'error'} (${reply.error.code})`)
        );
      else entry.resolve(reply.result ?? {});
    }
  });
  return {
    send(method: string, params: Payload): Promise<Payload> {
      return new Promise<Payload>((resolve, reject) => {
        const id = nextId++;
        const timer = setTimeout(() => {
          pending.delete(id);
          reject(new Error(`${method} timed out on the Chrome pipe`));
        }, PIPE_TIMEOUT_MS);
        pending.set(id, {
          resolve: value => {
            clearTimeout(timer);
            resolve(value);
          },
          reject: error => {
            clearTimeout(timer);
            reject(error);
          },
        });
        writer.write(`${JSON.stringify({ id, method, params })}\0`);
      }).catch(error => {
        throw new Error(`${method} failed: ${errorMessage(error)}`);
      });
    },
  };
}

// ---- target-scoped persistent state ----

type Route = {
  routeId: string;
  group?: string;
  urlPattern: string;
  matcher: RegExp;
  mode: 'mock' | 'block' | 'headers';
  status?: number;
  body?: string;
  contentType?: string;
  headers?: Record<string, string>;
};
type Logpoint = {
  breakpointId: string;
  spec: Payload;
  locations: unknown;
};
type Script = { scriptId: string; url: string; sourceMapURL?: string };
type Screencast = {
  id: string;
  dir: string;
  format: 'jpeg' | 'png';
  maxFrames: number;
  startedAt: number;
  frames: { file: string; at: number }[];
  dropped: number;
};
type TargetState = {
  targetId: string;
  conn: Session;
  routes: Route[];
  fetchOn: boolean;
  logpoints: Logpoint[];
  debuggerOn: boolean;
  scripts: Map<string, Script>;
  maps: Map<string, ParsedMap | null>;
  screencast?: Screencast;
};

type Listing = { id: string; type: string; webSocketDebuggerUrl?: string };

class TargetManager {
  private readonly targets = new Map<string, TargetState>();
  private routeCounter = 0;
  readonly logLines: Payload[] = [];

  constructor(
    private readonly port: string,
    private readonly workspace: string
  ) {}

  private get sessionDir(): string {
    return sessionTmpDir(join(this.workspace, OCTOCODE_DIR), this.port);
  }

  private get logFile(): string {
    return join(this.sessionDir, 'logpoints', 'logpoints.jsonl');
  }

  private async listing(): Promise<Listing[]> {
    const response = await fetch(`http://127.0.0.1:${this.port}/json/list`, {
      signal: AbortSignal.timeout(5000),
    });
    return (await response.json()) as Listing[];
  }

  async target(targetId?: unknown): Promise<TargetState> {
    const pages = (await this.listing()).filter(t => t.type === 'page');
    const chosen =
      typeof targetId === 'string'
        ? pages.find(t => t.id === targetId)
        : pages[0];
    if (!chosen)
      throw new Error(
        typeof targetId === 'string'
          ? `Target ${targetId} is not an open page`
          : 'No open page to attach to'
      );
    const known = this.targets.get(chosen.id);
    if (known) return known;
    if (!chosen.webSocketDebuggerUrl)
      throw new Error(`Target ${chosen.id} accepts no DevTools client now`);
    const conn = await connectCDP(chosen.webSocketDebuggerUrl, {
      targetInfo: { type: 'page', targetId: chosen.id },
      timeoutMs: 15_000,
    });
    const state: TargetState = {
      targetId: chosen.id,
      conn,
      routes: [],
      fetchOn: false,
      logpoints: [],
      debuggerOn: false,
      scripts: new Map(),
      maps: new Map(),
    };
    conn.on('Fetch.requestPaused', params => this.onPaused(state, params));
    conn.on('Debugger.scriptParsed', params => {
      const { scriptId, url, sourceMapURL } = params as Payload;
      if (typeof scriptId === 'string' && typeof url === 'string')
        state.scripts.set(scriptId, {
          scriptId,
          url,
          sourceMapURL:
            typeof sourceMapURL === 'string' && sourceMapURL
              ? sourceMapURL
              : undefined,
        });
    });
    // Nothing else debugs this page: never leave it paused on a `debugger` statement.
    conn.on('Debugger.paused', () => {
      conn.send('Debugger.resume').catch(() => {});
    });
    conn.on('Runtime.consoleAPICalled', params =>
      this.onConsole(state, params)
    );
    conn.on('Page.screencastFrame', params => this.onFrame(state, params));
    this.targets.set(chosen.id, state);
    return state;
  }

  /** Drops a target whose connection died (tab closed): its page-side state died with it. */
  private async send(
    state: TargetState,
    method: string,
    params: Payload = {}
  ): Promise<Payload> {
    try {
      return await state.conn.send(method, params);
    } catch (error) {
      if (/closed/i.test(errorMessage(error)))
        this.targets.delete(state.targetId);
      throw error;
    }
  }

  // -- routes (Fetch domain) --

  private onPaused(state: TargetState, params: Payload) {
    const requestId = params.requestId;
    const request = (params.request ?? {}) as {
      url?: string;
      headers?: Record<string, string>;
    };
    if (typeof requestId !== 'string') return;
    const route = state.routes.find(r => r.matcher.test(request.url ?? ''));
    const act = async () => {
      if (!route)
        return this.send(state, 'Fetch.continueRequest', { requestId });
      if (route.mode === 'block')
        return this.send(state, 'Fetch.failRequest', {
          requestId,
          errorReason: 'BlockedByClient',
        });
      if (route.mode === 'mock')
        return this.send(state, 'Fetch.fulfillRequest', {
          requestId,
          responseCode: route.status ?? 200,
          responseHeaders: [
            {
              name: 'Content-Type',
              value: route.contentType ?? 'text/plain; charset=utf-8',
            },
            { name: 'Access-Control-Allow-Origin', value: '*' },
            ...Object.entries(route.headers ?? {}).map(([name, value]) => ({
              name,
              value,
            })),
          ],
          body: Buffer.from(route.body ?? '', 'utf8').toString('base64'),
        });
      const merged = { ...request.headers, ...route.headers };
      return this.send(state, 'Fetch.continueRequest', {
        requestId,
        headers: Object.entries(merged).map(([name, value]) => ({
          name,
          value,
        })),
      });
    };
    act().catch(() => {});
  }

  private async syncFetch(state: TargetState) {
    if (state.routes.length && !state.fetchOn) {
      await this.send(state, 'Fetch.enable', {
        patterns: [{ urlPattern: '*', requestStage: 'Request' }],
      });
      state.fetchOn = true;
    } else if (!state.routes.length && state.fetchOn) {
      state.fetchOn = false;
      await this.send(state, 'Fetch.disable').catch(() => {});
    }
  }

  async routeAdd(params: Payload, group?: string) {
    const { urlPattern, mode } = params;
    if (typeof urlPattern !== 'string' || !urlPattern)
      throw new Error('route.add needs urlPattern');
    if (mode !== 'mock' && mode !== 'block' && mode !== 'headers')
      throw new Error('route.add mode must be mock, block or headers');
    const state = await this.target(params.targetId);
    const route: Route = {
      routeId: `route-${++this.routeCounter}`,
      group,
      urlPattern,
      matcher: globToRegex(urlPattern),
      mode,
      status: typeof params.status === 'number' ? params.status : undefined,
      body: typeof params.body === 'string' ? params.body : undefined,
      contentType:
        typeof params.contentType === 'string' ? params.contentType : undefined,
      headers:
        typeof params.headers === 'object' && params.headers !== null
          ? (params.headers as Record<string, string>)
          : undefined,
    };
    state.routes.push(route);
    await this.syncFetch(state);
    return { routeId: route.routeId, targetId: state.targetId };
  }

  async routeClear(params: Payload, group?: string) {
    let cleared = 0;
    for (const state of this.targets.values()) {
      const before = state.routes.length;
      state.routes = state.routes.filter(route => {
        const hit =
          group !== undefined
            ? route.group === group
            : params.routeId === undefined || route.routeId === params.routeId;
        return !hit;
      });
      cleared += before - state.routes.length;
      if (before !== state.routes.length) await this.syncFetch(state);
    }
    return { cleared };
  }

  async blockedSet(params: Payload) {
    const urls = Array.isArray(params.urls) ? params.urls : [];
    const state = await this.target(params.targetId);
    await this.routeClear({ targetId: state.targetId }, 'blocked');
    for (const url of urls)
      if (typeof url === 'string')
        await this.routeAdd(
          { targetId: state.targetId, urlPattern: url, mode: 'block' },
          'blocked'
        );
    return { blocked: urls.length, targetId: state.targetId };
  }

  async headersSet(params: Payload) {
    const headers = (params.headers ?? {}) as Record<string, string>;
    const state = await this.target(params.targetId);
    await this.routeClear({ targetId: state.targetId }, 'headers');
    if (Object.keys(headers).length)
      await this.routeAdd(
        { targetId: state.targetId, urlPattern: '*', mode: 'headers', headers },
        'headers'
      );
    return { headers: Object.keys(headers).length, targetId: state.targetId };
  }

  // -- logpoints (Debugger + Runtime) --

  private onConsole(state: TargetState, params: Payload) {
    const args = Array.isArray(params.args)
      ? (params.args as {
          value?: unknown;
          description?: string;
          type?: string;
        }[])
      : [];
    if (args[0]?.value !== '[LOGPOINT]' || !state.logpoints.length) return;
    const entry: Payload = {
      at: new Date().toISOString(),
      targetId: state.targetId,
      values: args.slice(1).map(a => a.value ?? a.description ?? a.type),
    };
    this.logLines.push(entry);
    if (this.logLines.length > MAX_LOG_ENTRIES) this.logLines.shift();
    try {
      mkdirSync(join(this.logFile, '..'), { recursive: true, mode: 0o700 });
      appendFileSync(this.logFile, `${JSON.stringify(entry)}\n`, {
        mode: 0o600,
      });
    } catch {
      // The in-memory buffer still holds the entry.
    }
  }

  private async mapOriginal(state: TargetState, spec: Payload) {
    const url = typeof spec.url === 'string' ? spec.url : undefined;
    const regex =
      typeof spec.urlRegex === 'string' ? new RegExp(spec.urlRegex) : undefined;
    const wanted = (candidate: string) =>
      url !== undefined
        ? candidate === url || candidate.endsWith(`/${url}`)
        : (regex?.test(candidate) ?? false);
    const line = spec.lineNumber as number;
    for (const script of state.scripts.values()) {
      if (!script.sourceMapURL) continue;
      let parsed = state.maps.get(script.scriptId);
      if (parsed === undefined) {
        parsed = await resolveAndParseSourceMap(
          state.conn,
          script.sourceMapURL,
          script.url
        )
          .then(r => r.parsed)
          .catch(() => null);
        state.maps.set(script.scriptId, parsed);
      }
      if (!parsed) continue;
      const index = parsed.sourceUrls.findIndex(
        (source, at) => wanted(source ?? '') || wanted(parsed.sources[at] ?? '')
      );
      if (index < 0) continue;
      const hits = parsed.segments
        .filter(s => s.si === index && s.sl === line)
        .sort((a, b) => a.gl - b.gl || a.gc - b.gc);
      if (hits[0]) return { script, line: hits[0].gl, column: hits[0].gc };
    }
    return undefined;
  }

  async logpointSet(params: Payload) {
    const { lineNumber, expression } = params;
    if (typeof lineNumber !== 'number')
      throw new Error('logpoint.set needs a numeric lineNumber');
    if (typeof params.url !== 'string' && typeof params.urlRegex !== 'string')
      throw new Error('logpoint.set needs url or urlRegex');
    const condition =
      typeof params.condition === 'string' && params.condition
        ? params.condition
        : typeof expression === 'string' && expression
          ? `(console.info('[LOGPOINT]', ${expression}), false)`
          : undefined;
    if (!condition)
      throw new Error('logpoint.set needs expression (or a condition)');
    const state = await this.target(params.targetId);
    if (!state.debuggerOn) {
      await this.send(state, 'Runtime.enable');
      await this.send(state, 'Debugger.enable');
      state.debuggerOn = true;
    }
    const direct = [...state.scripts.values()].some(script =>
      typeof params.url === 'string'
        ? script.url === params.url
        : new RegExp(params.urlRegex as string).test(script.url)
    );
    const mapped = direct ? undefined : await this.mapOriginal(state, params);
    const target: Payload = mapped
      ? {
          urlRegex: `^${escapeRegex(mapped.script.url)}$`,
          lineNumber: mapped.line,
          columnNumber: mapped.column,
        }
      : {
          ...(typeof params.url === 'string' ? { url: params.url } : {}),
          ...(typeof params.urlRegex === 'string'
            ? { urlRegex: params.urlRegex }
            : {}),
          lineNumber,
          ...(typeof params.columnNumber === 'number'
            ? { columnNumber: params.columnNumber }
            : {}),
        };
    const set = await this.send(state, 'Debugger.setBreakpointByUrl', {
      ...target,
      condition,
    });
    const breakpointId = String(set.breakpointId);
    state.logpoints.push({
      breakpointId,
      spec: { ...params, condition },
      locations: set.locations,
    });
    return {
      breakpointId,
      locations: set.locations,
      targetId: state.targetId,
      ...(mapped
        ? {
            sourceMapped: {
              generatedUrl: mapped.script.url,
              lineNumber: mapped.line,
              columnNumber: mapped.column,
            },
          }
        : {}),
      logFile: this.logFile,
    };
  }

  async logpointClear(params: Payload) {
    let cleared = 0;
    for (const state of this.targets.values()) {
      for (const lp of state.logpoints.slice()) {
        if (
          params.breakpointId !== undefined &&
          lp.breakpointId !== params.breakpointId
        )
          continue;
        await this.send(state, 'Debugger.removeBreakpoint', {
          breakpointId: lp.breakpointId,
        }).catch(() => {});
        state.logpoints = state.logpoints.filter(x => x !== lp);
        cleared++;
      }
      if (!state.logpoints.length && state.debuggerOn) {
        state.debuggerOn = false;
        await this.send(state, 'Debugger.disable').catch(() => {});
        await this.send(state, 'Runtime.disable').catch(() => {});
      }
    }
    if (params.breakpointId !== undefined && !cleared) {
      const id =
        typeof params.breakpointId === 'string'
          ? params.breakpointId
          : JSON.stringify(params.breakpointId);
      throw new Error(`No logpoint ${id} is active`);
    }
    return { cleared };
  }

  // -- screencast --

  private onFrame(state: TargetState, params: Payload) {
    const cast = state.screencast;
    const sessionId = params.sessionId;
    if (typeof sessionId === 'number')
      this.send(state, 'Page.screencastFrameAck', { sessionId }).catch(
        () => {}
      );
    if (!cast || typeof params.data !== 'string') return;
    if (cast.frames.length >= cast.maxFrames) {
      cast.dropped++;
      return;
    }
    const file = `frame-${String(cast.frames.length + 1).padStart(5, '0')}.${cast.format === 'png' ? 'png' : 'jpg'}`;
    writeFileSync(join(cast.dir, file), Buffer.from(params.data, 'base64'), {
      mode: 0o600,
    });
    cast.frames.push({ file, at: Date.now() });
  }

  async screencastStart(params: Payload) {
    const state = await this.target(params.targetId);
    if (state.screencast)
      throw new Error('A screencast is already recording on this target');
    const format = params.format === 'png' ? 'png' : 'jpeg';
    const id = `${new Date().toISOString().replace(/[:.]/g, '-')}-${randomBytes(3).toString('hex')}`;
    const dir = join(this.sessionDir, 'screencasts', id);
    mkdirSync(dir, { recursive: true, mode: 0o700 });
    state.screencast = {
      id,
      dir,
      format,
      maxFrames:
        typeof params.maxFrames === 'number' && params.maxFrames > 0
          ? Math.floor(params.maxFrames)
          : DEFAULT_MAX_FRAMES,
      startedAt: Date.now(),
      frames: [],
      dropped: 0,
    };
    try {
      await this.send(state, 'Page.enable');
      await this.send(state, 'Page.startScreencast', {
        format,
        ...(typeof params.quality === 'number'
          ? { quality: params.quality }
          : {}),
        ...(typeof params.maxWidth === 'number'
          ? { maxWidth: params.maxWidth }
          : {}),
        ...(typeof params.maxHeight === 'number'
          ? { maxHeight: params.maxHeight }
          : {}),
        everyNthFrame:
          typeof params.everyNthFrame === 'number' ? params.everyNthFrame : 1,
      });
    } catch (error) {
      state.screencast = undefined;
      throw error;
    }
    return { id, dir, targetId: state.targetId };
  }

  async screencastStop(params: Payload) {
    const active = [...this.targets.values()].filter(t => t.screencast);
    const state =
      typeof params.targetId === 'string'
        ? active.find(t => t.targetId === params.targetId)
        : active[0];
    const cast = state?.screencast;
    if (!state || !cast) throw new Error('No screencast is recording');
    await this.send(state, 'Page.stopScreencast').catch(() => {});
    state.screencast = undefined;
    const durationMs = Date.now() - cast.startedAt;
    const manifest = {
      id: cast.id,
      targetId: state.targetId,
      format: cast.format,
      startedAt: new Date(cast.startedAt).toISOString(),
      durationMs,
      frameCount: cast.frames.length,
      droppedFrames: cast.dropped,
      frames: cast.frames.map(f => ({
        file: f.file,
        atMs: f.at - cast.startedAt,
      })),
    };
    const manifestFile = join(cast.dir, 'manifest.json');
    const playerHtml = join(cast.dir, 'player.html');
    writeFileSync(manifestFile, `${JSON.stringify(manifest, null, 2)}\n`, {
      mode: 0o600,
    });
    writeFileSync(playerHtml, playerPage(manifest), { mode: 0o600 });
    return {
      dir: cast.dir,
      manifestFile,
      playerHtml,
      frameCount: cast.frames.length,
      droppedFrames: cast.dropped,
      durationMs,
    };
  }
}

/** A self-contained viewer: frames load from the same folder, the manifest is embedded. */
function playerPage(manifest: {
  frames: { file: string; atMs: number }[];
}): string {
  const data = JSON.stringify(manifest).replace(/</g, '\\u003c');
  return `<!doctype html><meta charset="utf-8"><title>Screencast</title>
<style>body{font:14px system-ui;margin:1em}img{max-width:100%;border:1px solid #888}</style>
<button id="play">Play</button> <input id="seek" type="range" min="0" value="0"> <span id="info"></span><br>
<img id="frame" alt="frame">
<script>
const manifest = ${data};
const frames = manifest.frames;
const img = document.getElementById('frame'), seek = document.getElementById('seek'), info = document.getElementById('info');
seek.max = Math.max(0, frames.length - 1);
let at = 0, timer;
function show(i) { at = i; seek.value = i; if (frames[i]) { img.src = frames[i].file; info.textContent = (i + 1) + '/' + frames.length + ' at ' + frames[i].atMs + ' ms'; } }
seek.oninput = () => show(Number(seek.value));
document.getElementById('play').onclick = () => {
  clearInterval(timer);
  at = 0;
  timer = setInterval(() => { if (at >= frames.length) return clearInterval(timer); show(at++); }, 100);
};
show(0);
</script>
`;
}

// ---- the host ----

const readBody = (req: IncomingMessage) =>
  new Promise<string>((resolve, reject) => {
    const chunks: Buffer[] = [];
    let size = 0;
    req.on('data', (chunk: Buffer) => {
      size += chunk.length;
      if (size > MAX_BODY_BYTES) {
        reject(new Error('Request body too large'));
        req.destroy();
        return;
      }
      chunks.push(chunk);
    });
    req.on('end', () => resolve(Buffer.concat(chunks).toString('utf8')));
    req.on('error', reject);
  });

const reply = (res: ServerResponse, status: number, body: Payload) => {
  res.writeHead(status, { 'content-type': 'application/json' });
  res.end(JSON.stringify(body));
};

async function main() {
  const configFile = process.argv[2];
  const config = JSON.parse(readFileSync(configFile, 'utf8')) as PipeHostConfig;
  rmSync(configFile, { force: true });
  const logFd = openSync(config.chromeLogPath, 'a', 0o600);
  const chrome = spawn(config.chromeBin, config.chromeArgs, {
    detached: true,
    stdio: ['ignore', 'ignore', logFd, 'pipe', 'pipe'],
  });
  closeSync(logFd);
  if (chrome.pid === undefined) {
    process.exitCode = 1;
    return;
  }
  const chromePid = chrome.pid;
  const pipe = pipeConnection(chrome);
  const manager = new TargetManager(config.port, config.workspace);

  let stopping = false;
  const finish = () => {
    rmSync(config.stateFile, { force: true });
    process.exit(0);
  };
  const stop = () => {
    if (stopping) return;
    stopping = true;
    for (const target of [-chromePid, chromePid])
      try {
        process.kill(target, 'SIGTERM');
      } catch {
        // Already gone.
      }
    setTimeout(() => {
      try {
        process.kill(-chromePid, 'SIGKILL');
      } catch {
        // Already gone.
      }
      finish();
    }, 3000).unref();
  };
  chrome.once('exit', finish);
  chrome.once('error', finish);
  process.on('SIGTERM', stop);
  process.on('SIGINT', stop);

  const actions: Record<string, (params: Payload) => unknown> = {
    ping: () => ({ chromePid }),
    cdpPipe: params => {
      if (typeof params.method !== 'string')
        throw new Error('cdpPipe needs method');
      return pipe.send(params.method, (params.params ?? {}) as Payload);
    },
    'route.add': params => manager.routeAdd(params),
    'route.clear': params => manager.routeClear(params),
    'blocked.set': params => manager.blockedSet(params),
    'headers.set': params => manager.headersSet(params),
    'logpoint.set': params => manager.logpointSet(params),
    'logpoint.clear': params => manager.logpointClear(params),
    'screencast.start': params => manager.screencastStart(params),
    'screencast.stop': params => manager.screencastStop(params),
  };

  const server = createServer((req, res) => {
    if (
      req.method !== 'POST' ||
      req.url !== '/rpc' ||
      !tokenMatches(req.headers.authorization, config.token)
    ) {
      reply(res, 401, { ok: false, error: 'Unauthorized' });
      req.resume();
      return;
    }
    readBody(req)
      .then(async text => {
        const { action, params } = JSON.parse(text) as {
          action?: string;
          params?: Payload;
        };
        const handler = action ? actions[action] : undefined;
        if (!handler) throw new Error(`Unknown host action ${String(action)}`);
        const result = await handler(params ?? {});
        reply(res, 200, { ok: true, result });
      })
      .catch(error =>
        reply(res, 500, { ok: false, error: errorMessage(error) })
      );
  });
  await new Promise<void>(resolve => server.listen(0, '127.0.0.1', resolve));
  const address = server.address();
  const pipePort = typeof address === 'object' && address ? address.port : 0;
  mkdirSync(join(config.stateFile, '..'), { recursive: true, mode: 0o700 });
  const pending = `${config.stateFile}.${process.pid}`;
  writeFileSync(
    pending,
    JSON.stringify({
      port: config.port,
      hostPid: process.pid,
      chromePid,
      pipePort,
      pipeToken: config.token,
      startedAt: Date.now(),
    }),
    { mode: 0o600 }
  );
  renameSync(pending, config.stateFile);
}

if (process.argv[2]) {
  process.on('uncaughtException', error => {
    process.stderr.write(`${errorMessage(error)}\n`);
    process.exit(1);
  });
  await main();
}
