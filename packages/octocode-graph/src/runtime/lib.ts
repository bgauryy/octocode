// Shared helpers: flag parsing, async octocode-mcp calls with a tool-call hook, a small worker pool.
import { AsyncLocalStorage } from 'node:async_hooks';
import { constants as bufferConstants } from 'node:buffer';
import { execFile, execFileSync, spawn } from 'node:child_process';
import type { ChildProcess, ExecFileException } from 'node:child_process';
import { existsSync, realpathSync } from 'node:fs';
import { freezeExecutable } from './lib/pin-cli.ts';
import { basename, isAbsolute, resolve, sep } from 'node:path';

// Directories a graph build never reads; the frozen copy skips the same ones.
export const SKIPPED_DIRS = [
  'target',
  'node_modules',
  '.git',
  'dist',
  'build',
  '.octocode',
];

// The top-level folder a root-relative id belongs to; a file at the root belongs to the root, `.`, not to a folder
// named after itself.
export const topGroup = (id: string) =>
  id.includes('/') ? id.split('/')[0] : '.';

/** A JSON object (not null, not an array): its fields can be read and written by name. */
export const isRecord = (value: unknown): value is Record<string, unknown> =>
  value !== null && typeof value === 'object' && !Array.isArray(value);

/** Number.isInteger as a type guard: an integer count or line. */
export const isInteger = (value: unknown): value is number =>
  Number.isInteger(value);

/** A thrown value's message: an Error's own message, else the value as text. */
export const errorMessage = (error: unknown) =>
  error instanceof Error ? error.message : String(error);

// Import degrees from production imports: test code depending on a file does not make it a hub.
export function degrees(
  imports: readonly { source: string; target: string; test?: boolean }[]
) {
  const fanIn = new Map<string, number>(),
    fanOut = new Map<string, number>();
  for (const e of imports.filter(x => !x.test)) {
    fanIn.set(e.target, (fanIn.get(e.target) ?? 0) + 1);
    fanOut.set(e.source, (fanOut.get(e.source) ?? 0) + 1);
  }
  return { fanIn, fanOut };
}

export function flags(argv: string[], spec: Record<string, string>) {
  const out: Record<string, string> = {};
  for (const [name, dflt] of Object.entries(spec)) {
    const i = argv.indexOf(`--${name}`);
    if (i >= 0 && (argv[i + 1] === undefined || argv[i + 1].startsWith('--'))) {
      process.stderr.write(`--${name} needs a value\n`);
      process.exit(2);
    }
    out[name] = i < 0 ? dflt : argv.splice(i, 2)[1];
  }
  return out;
}

// Resolve lazily so replay and offline queries need no binary.
let cli: string[] | undefined;
let resolving: Promise<string[]> | undefined;
async function selectedCli() {
  if (cli) return cli;
  resolving ??= resolveCli().catch((error: unknown) => {
    resolving = undefined;
    throw error;
  });
  return (cli ??= await resolving);
}

export function splitCliOverride(override: string): string[] {
  if (existsSync(override)) return [override];
  const tokens = override.match(/(?:"[^"]*"|'[^']*'|\S+)/g) ?? [override];
  return tokens.map(t =>
    (t.startsWith('"') && t.endsWith('"')) ||
    (t.startsWith("'") && t.endsWith("'"))
      ? t.slice(1, -1)
      : t
  );
}

/**
 * The `OCTOCODE_CLI` override, or undefined when unset or when it names the Octocode Coding Agent bundle, which the
 * agent's own shell exports and which is not an `octocode-mcp` engine.
 */
export function octocodeCliOverride(
  env: NodeJS.ProcessEnv = process.env
): string | undefined {
  const raw = env.OCTOCODE_CLI;
  if (!raw) return undefined;
  if (env.OCTOCODE_CODING_AGENT && /(?:^|[\\/])coding-agent[\\/]/.test(raw))
    return undefined;
  return raw;
}

async function resolveCli() {
  const override = octocodeCliOverride();
  if (override) return splitCliOverride(override);
  const { resolveNativeBin } = await import('@octocodeai/octocode-mcp/native');
  const result = await resolveNativeBin();
  if (result.error) throw new Error(result.error);
  return [realpathSync(result.bin)];
}

/** What the pinned engine's schema allows a graph run: batch sizes, target list maximums and graph grammars. */
export interface GraphLimits {
  graphBatch: number;
  lspBatch: number | null;
  maxTargets: number;
  fileGroup: number;
  extensions: Set<string>;
}

/** A JSON Schema node as the schema views print it: only what the target list maximum is read from. */
interface SchemaNode {
  $ref?: string;
  $defs?: Record<string, SchemaNode>;
  properties?: Record<string, SchemaNode>;
  anyOf?: SchemaNode[];
  type?: string;
  maxItems?: unknown;
}

/** The parts of an `octocode-mcp schema` answer a graph run reads; each one is checked where it is read. */
interface SchemaAnswer {
  error?: string;
  executable?: unknown;
  tools: { name: string; maxQueries?: unknown }[];
  grammarCapabilities?: { graphFacts?: boolean; extensions: string[] }[];
  querySchema?: SchemaNode;
}

const isPositiveInteger = (value: unknown): value is number =>
  typeof value === 'number' && Number.isSafeInteger(value) && value >= 1;

// Ask the selected launcher which executable served the catalog. Read the contract again from
// its private copy: a package install or rebuild can replace the source between discovery and copy.
let contract: Promise<GraphLimits> | undefined;
export function prepareGraphRun() {
  contract ??= loadGraphContract().catch((error: unknown) => {
    contract = undefined;
    throw error;
  });
  return contract;
}

/**
 * The sha256 of the pinned engine executable (pin-cli.ts names its frozen image by it). The engine reports its
 * analysis and format versions only inside each snapshot's manifest, never through a tool or CLI answer, so the graph
 * cache keys engine answers by this digest: every engine change, a version bump included, changes it.
 */
export async function engineDigest() {
  await prepareGraphRun();
  // prepareGraphRun pinned the executable: cli is its frozen image.
  return basename(cli![0]).replace(/\.[^.]*$/, '');
}

async function loadGraphContract(): Promise<GraphLimits> {
  const schema = async (
    command: string[],
    args: string[]
  ): Promise<SchemaAnswer> => {
    const raw = await new Promise<string>((fulfill, reject) => {
      execFile(
        command[0],
        [...command.slice(1), ...args],
        { encoding: 'utf8', maxBuffer: Infinity },
        (error, stdout) => {
          if (error)
            reject(
              new Error(parseOutput(stdout)?.error ?? errorMessage(error), {
                cause: error,
              })
            );
          else fulfill(stdout);
        }
      );
    });
    const value: SchemaAnswer = JSON.parse(raw);
    if (value.error) throw new Error(value.error);
    return value;
  };
  // The machine form: without --json the engine prints the text an agent reads.
  const full = ['--view', 'full', '--json'];
  const source = (await schema(await selectedCli(), ['schema', ...full]))
    .executable;
  if (typeof source !== 'string' || !isAbsolute(source))
    throw new Error(
      'The CLI catalog must identify its native executable. Update Octocode and retry.'
    );
  const pinned = [await freezeExecutable(source)];
  // Once the executable is immutable, these independent schema reads need not serialize process startup.
  // Keep each selected operation's schema: its own target capacity can differ from the other operations.
  const [catalog, graph, unresolved, witnesses, symbols] = await Promise.all([
    schema(pinned, ['schema', ...full]),
    schema(pinned, ['__graph', 'schema', ...full]),
    ...['unresolved', 'witnesses', 'symbols'].map(operation =>
      schema(pinned, [
        '__graph',
        'schema',
        'graphQuery',
        '--select',
        `operation=${operation}`,
        '--json',
      ])
    ),
  ]);
  const limit = (name: string) => {
    const owner = name === 'graphQuery' ? graph : catalog;
    const max = owner.tools?.find(t => t.name === name)?.maxQueries;
    if (!isPositiveInteger(max))
      throw new Error(`${name} schema declares no positive queries maximum`);
    return max;
  };
  const targetLimit = (operation: string, answer: SchemaAnswer) => {
    const query = answer.querySchema;
    const dereference = (node: SchemaNode | undefined) => {
      const seen = new Set<SchemaNode>();
      while (node?.$ref?.startsWith('#/$defs/') && !seen.has(node)) {
        seen.add(node);
        node = query?.$defs?.[node.$ref.slice('#/$defs/'.length)];
      }
      return node;
    };
    const target = dereference(query?.properties?.target);
    const maxTargets = (target?.anyOf ?? [target])
      .map(dereference)
      .find(s => s?.type === 'array')?.maxItems;
    if (!isPositiveInteger(maxTargets))
      throw new Error(
        `graphQuery ${operation} schema declares no positive target list maximum`
      );
    return maxTargets;
  };
  if (!Array.isArray(catalog.grammarCapabilities))
    throw new Error('The CLI catalog is missing grammarCapabilities');
  const limits = {
    graphBatch: limit('graphQuery'),
    lspBatch: catalog.tools.some(t => t.name === 'lspSearch')
      ? limit('lspSearch')
      : null,
    maxTargets: targetLimit('unresolved', unresolved),
    fileGroup: Math.min(
      targetLimit('witnesses', witnesses),
      targetLimit('symbols', symbols)
    ),
    extensions: new Set(
      catalog.grammarCapabilities
        .filter(g => g.graphFacts)
        .flatMap(g => g.extensions)
    ),
  };
  cli = pinned;
  return limits;
}

// The engine reads only inside its workspace root (WORKSPACE_ROOT, else its cwd). A build or refresh of a root outside
// this process's workspace runs the engine rooted elsewhere for that run's calls only: where its build ran, else at the
// root itself. The MCP server and the viewer serve several runs at once, so the root is per call chain, never global.
const engineRoots = new AsyncLocalStorage<string>();

/** Runs `task` with every engine call it makes rooted at `root` (cwd and WORKSPACE_ROOT); null leaves them as they are. */
export function withEngineRoot<T>(root: string | null, task: () => T): T {
  return root ? engineRoots.run(root, task) : task();
}

// Containment of real paths: a symlinked spelling (/var and /private/var on macOS) is the same directory.
const real = (path: string) => {
  try {
    return realpathSync(path);
  } catch {
    return resolve(path);
  }
};
const within = (dir: string, base: string) => {
  const [d, b] = [real(dir), real(base)];
  return d === b || d.startsWith(b.endsWith(sep) ? b : b + sep);
};

/**
 * Where the engine must be rooted to read `root`: null when this process's workspace holds it; else the workspace its
 * build recorded, when that still exists and holds the root (parent tsconfigs and manifests stay readable); else the
 * root itself.
 */
export async function engineRootFor(root: string, recorded?: string | null) {
  const current = await nativeWorkspaceRoot();
  if (recorded && within(root, recorded) && existsSync(recorded))
    return real(recorded) === real(current) ? null : recorded;
  return within(root, current) ? null : root;
}

// The engine can root its answers in a configured ancestor of the CLI caller's cwd.
// Read the effective setting from Octocode so .env, .octocoderc and defaults agree.
let workspace: Promise<string> | undefined;
export function nativeWorkspaceRoot() {
  const rooted = engineRoots.getStore();
  if (rooted) return Promise.resolve(rooted);
  workspace ??= octocode(['config', 'get', 'WORKSPACE_ROOT', '--json'])
    .then(answer => {
      // `config get --json` prints one setting object; its key is checked here.
      const setting = answer as { key?: unknown; value?: string | null };
      if (setting.key !== 'WORKSPACE_ROOT')
        throw new Error('Octocode did not report its effective workspace root');
      return resolve(setting.value ?? process.cwd());
    })
    .catch((error: unknown) => {
      workspace = undefined;
      throw error;
    });
  return workspace;
}

/**
 * The directory a local tool answer's paths are relative to: the `root` an answer names (a path in an allowed root
 * outside the workspace, such as a clone), else the workspace root.
 */
export function answerBase(data: unknown, workspaceRoot: string) {
  const root = (data as { root?: unknown } | undefined)?.root;
  return typeof root === 'string' && root ? root : workspaceRoot;
}

// Ordinary local tools use the research interface of the same pinned engine.
function nativeArgs(args: string[]) {
  const name = args[0] === 'schema' ? args[1] : args[0];
  return name === 'graphBuild' || name === 'graphQuery'
    ? ['__graph', ...args]
    : args;
}

/** One CLI call as the tool hook sees it: at its start, then when it is done with its answer or error. */
export interface ToolCallEvent {
  id: number;
  state: 'start' | 'done';
  args: string[];
  ms?: number;
  bytes?: number;
  exitCode?: string | number;
  value?: unknown;
  error?: string;
}
export type ToolHook = (event: ToolCallEvent) => void;

// Every CLI call is reported twice (start, done) so a viewer can show each tool, page and cursor live.
const toolHooks = new AsyncLocalStorage<ToolHook>();
let callSeq = 0;
export function withToolHook<T>(hook: ToolHook, task: () => T) {
  return toolHooks.run(hook, task);
}

// A clasify-style `next.read` is a source read, not missing evidence (TOOL_DATA_CONTRACT "source-read continuations").
const incomplete = (v: object) =>
  ('kind' in v && v.kind === 'continue') ||
  ('isPartial' in v && v.isPartial === true);
export function requireCompleteToolResponse(value: unknown): void {
  if (!value || typeof value !== 'object') return;
  if (incomplete(value))
    throw new Error(
      'Incomplete tool evidence: follow the saved continuation or rerun a narrower query before judging this layer'
    );
  for (const [key, child] of Object.entries(value))
    if (key !== 'related' && key !== 'hints')
      requireCompleteToolResponse(child);
}

/** What this module reads of a printed answer before handing it on: a batch's rows and a refusal's message. */
interface PrintedAnswer {
  results?: unknown;
  error?: string;
}

function parseOutput(stdout: string | undefined): PrintedAnswer | undefined {
  try {
    return JSON.parse(stdout ?? '');
  } catch {
    return undefined;
  }
}

interface CallOutput {
  err: ExecFileException | null;
  stdout: string;
  stderr: string;
}

// `octocode-mcp` exits 1 on an empty result but still prints one JSON object, and a batch exits with a rejected or
// failed row's code (1 only when every row is empty) while stdout still carries every row: both are answers. `partial: true` callers (graph pages among them) follow
// their own continuations; every other caller gets only complete evidence. No wall-clock or output cap: the runtime owns its
// deadlines. `timeout` (ms) is only for a caller that explicitly asks for one.
// The parsed answer, or the error to reject with (and to report to the tool hook).
function settle(
  args: string[],
  partial: boolean,
  { err, stdout, stderr }: CallOutput
): { value?: unknown; error?: string } {
  // A failed batch can still carry every row. Decode that envelope once.
  const value = parseOutput(stdout);
  if (
    !value ||
    (err &&
      err.code !== 1 &&
      !(Number.isInteger(err.code) && Array.isArray(value.results)))
  )
    return {
      error: `octocode-mcp ${args.slice(0, 2).join(' ')}: ${stderr || stdout || err?.message || 'no output'}`,
    };
  try {
    if (!partial) requireCompleteToolResponse(value);
  } catch (error) {
    return { error: errorMessage(error) };
  }
  return { value };
}

export interface CallOptions {
  timeout?: number;
  partial?: boolean;
  signal?: AbortSignal;
  onStderr?: (line: string) => void;
}

const MAX_CLI_BUFFER = bufferConstants.MAX_STRING_LENGTH;
const MAX_STDIO_LINE_BYTES = 64 * 1024 * 1024;
const MAX_STDIO_STDERR_BYTES = 8 * 1024;
const MAX_STDIO_UNANSWERED_CRASHES = 2;
const STDIO_CLOSE_TIMEOUT_MS = 2_000;

const STDIO_TOOLS = new Set([
  'graphBuild',
  'graphQuery',
  'lspSearch',
  'localSearch',
  'localFetch',
  'structureSearch',
]);

interface StdioReply {
  id: number | null;
  exit: number;
  stdout: string;
  stderr?: string;
}

class StdioFallback {
  readonly stderr: string;
  constructor(stderr: string) {
    this.stderr = stderr;
  }
}

interface StdioWaiter {
  fulfill: (out: CallOutput) => void;
  reject: (reason: unknown) => void;
  cleanup: () => void;
}

interface StdioWorker {
  key: string;
  child: ChildProcess;
  pending: Map<number, StdioWaiter>;
  syncRefs: () => void;
  stderrTail: () => string;
  closing: boolean;
}

let stdioWorker: StdioWorker | undefined;
let stdioSeq = 0;
const stdioUnansweredCrashes = new Map<string, number>();

function abortError(signal: AbortSignal): unknown {
  return (
    signal.reason ?? new DOMException('The operation was aborted', 'AbortError')
  );
}

function recycleWorker(worker: StdioWorker, reason: unknown): void {
  worker.closing = true;
  if (stdioWorker === worker) stdioWorker = undefined;
  const waiters = [...worker.pending.values()];
  worker.pending.clear();
  for (const waiter of waiters) {
    waiter.cleanup();
    waiter.reject(reason);
  }
  try {
    worker.child.kill();
  } catch {
    /* process already exited */
  }
}

/**
 * Gracefully closes the persistent `octocode-mcp serve --stdio` worker so Rust can shut down pooled LSP clients,
 * waiting up to 2s before force-killing.
 */
export async function closeStdioWorker(): Promise<void> {
  const worker = stdioWorker;
  if (!worker) return;
  worker.closing = true;
  stdioWorker = undefined;
  const waiters = [...worker.pending.values()];
  worker.pending.clear();
  for (const waiter of waiters) {
    waiter.cleanup();
    waiter.reject(new Error('octocode-mcp stdio worker closed'));
  }
  const { child } = worker;
  if (child.exitCode !== null || child.killed) return;
  child.ref();
  await new Promise<void>(resolveClose => {
    let settled = false;
    const finish = () => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      resolveClose();
    };
    const timer = setTimeout(() => {
      try {
        child.kill();
      } catch {
        /* already exited */
      }
      finish();
    }, STDIO_CLOSE_TIMEOUT_MS);
    timer.unref?.();
    child.once('close', finish);
    child.once('exit', finish);
    child.once('error', finish);
    try {
      child.stdin?.end();
    } catch {
      try {
        child.kill();
      } catch {
        /* already exited */
      }
      finish();
    }
  });
}

function getStdioWorker(command: string[]): StdioWorker | undefined {
  const key = command.join('\0');
  if ((stdioUnansweredCrashes.get(key) ?? 0) >= MAX_STDIO_UNANSWERED_CRASHES)
    return undefined;
  if (
    stdioWorker?.key === key &&
    !stdioWorker.closing &&
    stdioWorker.child.exitCode === null &&
    !stdioWorker.child.killed
  )
    return stdioWorker;
  if (stdioWorker) {
    stdioWorker.closing = true;
    stdioWorker.child.kill();
    stdioWorker = undefined;
  }
  let child: ChildProcess;
  try {
    child = spawn(command[0], [...command.slice(1), 'serve', '--stdio'], {
      stdio: ['pipe', 'pipe', 'pipe'],
    });
  } catch {
    stdioUnansweredCrashes.set(key, (stdioUnansweredCrashes.get(key) ?? 0) + 1);
    return undefined;
  }
  if (!child.stdin || !child.stdout) {
    child.kill();
    stdioUnansweredCrashes.set(key, (stdioUnansweredCrashes.get(key) ?? 0) + 1);
    return undefined;
  }
  const pending: StdioWorker['pending'] = new Map();
  let stderrBuf: Buffer = Buffer.alloc(0);
  child.stderr?.on('data', (chunk: Buffer | string) => {
    const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk, 'utf8');
    if (buf.length >= MAX_STDIO_STDERR_BYTES) {
      stderrBuf = buf.subarray(buf.length - MAX_STDIO_STDERR_BYTES);
    } else if (stderrBuf.length + buf.length > MAX_STDIO_STDERR_BYTES) {
      const keep = MAX_STDIO_STDERR_BYTES - buf.length;
      stderrBuf = Buffer.concat([
        stderrBuf.subarray(stderrBuf.length - keep),
        buf,
      ]);
    } else {
      stderrBuf = Buffer.concat([stderrBuf, buf]);
    }
  });
  const stderrTail = () => stderrBuf.toString('utf8').trim();
  const syncRefs = () => {
    if (pending.size > 0) {
      child.ref();
      (child.stdout as unknown as { ref?: () => void }).ref?.();
      (child.stderr as unknown as { ref?: () => void } | null)?.ref?.();
    } else {
      (child.stdout as unknown as { unref?: () => void }).unref?.();
      (child.stderr as unknown as { unref?: () => void } | null)?.unref?.();
      (child.stdin as unknown as { unref?: () => void }).unref?.();
      child.unref();
    }
  };
  let answeredAny = false;
  let chunks: Buffer[] = [];
  let bufferedBytes = 0;

  const worker: StdioWorker = {
    key,
    child,
    pending,
    syncRefs,
    stderrTail,
    closing: false,
  };

  const handleLine = (lineBuf: Buffer) => {
    if (lineBuf.length === 0) return;
    const line =
      lineBuf[lineBuf.length - 1] === 0x0d
        ? lineBuf.subarray(0, lineBuf.length - 1).toString('utf8')
        : lineBuf.toString('utf8');
    if (!line) return;
    let parsed: unknown;
    try {
      parsed = JSON.parse(line);
    } catch {
      const diag = stderrTail();
      recycleWorker(
        worker,
        new Error(
          `octocode-mcp serve --stdio sent invalid JSON frame${diag ? `: ${diag}` : ''}`
        )
      );
      return;
    }
    if (!isRecord(parsed)) {
      recycleWorker(
        worker,
        new Error('octocode-mcp serve --stdio sent non-object JSON frame')
      );
      return;
    }
    answeredAny = true;
    stdioUnansweredCrashes.delete(key);
    const reply = parsed as unknown as StdioReply;
    if (reply.id === null || reply.id === undefined) {
      const parsedStdout =
        typeof reply.stdout === 'string'
          ? parseOutput(reply.stdout)
          : undefined;
      const detail =
        parsedStdout?.error ||
        (typeof reply.stderr === 'string' && reply.stderr) ||
        (typeof reply.stdout === 'string' && reply.stdout) ||
        stderrTail() ||
        `Command exited with ${String(reply.exit ?? 2)}`;
      const frameErr = new Error(`octocode-mcp stdio error: ${detail}`);
      if (pending.size === 1) {
        const [onlyId, onlyWaiter] = pending.entries().next().value!;
        pending.delete(onlyId);
        onlyWaiter.cleanup();
        syncRefs();
        onlyWaiter.reject(frameErr);
      } else if (pending.size > 1) {
        recycleWorker(worker, frameErr);
      }
      return;
    }
    const waiter = pending.get(reply.id);
    if (!waiter) return;
    pending.delete(reply.id);
    waiter.cleanup();
    syncRefs();
    const exitCode = typeof reply.exit === 'number' ? reply.exit : 1;
    const err: ExecFileException | null =
      exitCode === 0
        ? null
        : Object.assign(new Error(`Command exited with ${exitCode}`), {
            code: exitCode,
            cmd: '',
          });
    waiter.fulfill({
      err,
      stdout: typeof reply.stdout === 'string' ? reply.stdout : '',
      stderr: typeof reply.stderr === 'string' ? reply.stderr : '',
    });
  };

  child.stdout.on('data', (raw: Buffer | string) => {
    if (worker.closing) return;
    const chunk = Buffer.isBuffer(raw) ? raw : Buffer.from(raw, 'utf8');
    let start = 0;
    while (start < chunk.length) {
      const nl = chunk.indexOf(0x0a, start);
      if (nl === -1) {
        const tail = start === 0 ? chunk : chunk.subarray(start);
        bufferedBytes += tail.length;
        if (bufferedBytes > MAX_STDIO_LINE_BYTES) {
          chunks = [];
          bufferedBytes = 0;
          recycleWorker(
            worker,
            new Error(
              `octocode-mcp serve --stdio reply exceeded ${MAX_STDIO_LINE_BYTES} bytes`
            )
          );
          return;
        }
        chunks.push(tail);
        break;
      }
      const head = chunk.subarray(start, nl);
      const totalLen = bufferedBytes + head.length;
      if (totalLen > MAX_STDIO_LINE_BYTES) {
        chunks = [];
        bufferedBytes = 0;
        recycleWorker(
          worker,
          new Error(
            `octocode-mcp serve --stdio reply exceeded ${MAX_STDIO_LINE_BYTES} bytes`
          )
        );
        return;
      }
      const lineBuf =
        chunks.length === 0 ? head : Buffer.concat([...chunks, head], totalLen);
      chunks = [];
      bufferedBytes = 0;
      start = nl + 1;
      handleLine(lineBuf);
      if (worker.closing) return;
    }
  });

  const failAll = () => {
    if (worker.closing) return;
    worker.closing = true;
    if (stdioWorker === worker) stdioWorker = undefined;
    if (!answeredAny) {
      stdioUnansweredCrashes.set(
        key,
        (stdioUnansweredCrashes.get(key) ?? 0) + 1
      );
    }
    const diag = stderrTail();
    const waiters = [...pending.values()];
    pending.clear();
    for (const waiter of waiters) {
      waiter.cleanup();
      waiter.reject(new StdioFallback(diag));
    }
  };
  child.on('error', failAll);
  child.on('close', failAll);
  child.stdin.on('error', failAll);
  syncRefs();
  stdioWorker = worker;
  return worker;
}

function parseStdioToolCall(
  args: string[]
): { tool: string; input: unknown } | undefined {
  const normalized = args[0] === '__graph' ? args.slice(1) : args;
  if (normalized.length !== 3 || !STDIO_TOOLS.has(normalized[0]))
    return undefined;
  const raw =
    normalized[1] === '--json'
      ? normalized[2]
      : normalized[2] === '--json'
        ? normalized[1]
        : undefined;
  if (!raw || !raw.startsWith('{')) return undefined;
  try {
    return { tool: normalized[0], input: JSON.parse(raw) };
  } catch {
    return undefined;
  }
}

function callOverStdio(
  command: string[],
  tool: string,
  input: unknown,
  rooted: string | undefined,
  timeout: number,
  signal: AbortSignal | undefined
): Promise<CallOutput> | undefined {
  if (signal?.aborted) return Promise.reject(abortError(signal));
  const worker = getStdioWorker(command);
  if (!worker?.child.stdin?.writable) return undefined;
  const reqId = ++stdioSeq;
  const payload = `${JSON.stringify({
    id: reqId,
    tool,
    input,
    ...(rooted && { root: rooted }),
  })}\n`;
  return new Promise<CallOutput>((fulfill, reject) => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const onAbort = () => {
      if (worker.pending.delete(reqId)) {
        cleanup();
        worker.syncRefs();
        reject(abortError(signal!));
      }
    };
    const cleanup = () => {
      if (timer !== undefined) {
        clearTimeout(timer);
        timer = undefined;
      }
      signal?.removeEventListener('abort', onAbort);
    };
    if (signal) signal.addEventListener('abort', onAbort, { once: true });
    if (timeout > 0) {
      timer = setTimeout(() => {
        if (!worker.pending.has(reqId)) return;
        const timeoutErr = new Error(
          `octocode-mcp ${tool}: timed out after ${timeout}ms`
        );
        worker.pending.delete(reqId);
        cleanup();
        recycleWorker(
          worker,
          new Error(
            `octocode-mcp stdio worker recycled after ${tool} timed out`
          )
        );
        reject(timeoutErr);
      }, timeout);
    }
    worker.pending.set(reqId, { fulfill, reject, cleanup });
    worker.syncRefs();
    worker.child.stdin!.write(payload, err => {
      if (err && worker.pending.delete(reqId)) {
        cleanup();
        worker.syncRefs();
        reject(new StdioFallback(worker.stderrTail()));
      }
    });
  });
}

// `onStderr` receives each stderr line as the call prints it (graphBuild progress), before the call ends.
// The answer is the printed JSON, unchecked beyond the completeness rule above: each caller reads its own fields.
export async function octocode(
  args: string[],
  { timeout = 0, partial = false, signal, onStderr }: CallOptions = {}
): Promise<unknown> {
  const command = await selectedCli();
  const id = ++callSeq;
  const started = Date.now();
  const toolHook = toolHooks.getStore();
  toolHook?.({ id, state: 'start', args });
  if (signal?.aborted) {
    const err = abortError(signal);
    toolHook?.({
      id,
      state: 'done',
      args,
      ms: Date.now() - started,
      bytes: 0,
      error: errorMessage(err),
    });
    throw err;
  }
  const rooted = engineRoots.getStore();

  const useStdio =
    (!octocodeCliOverride() || process.env.OCTOCODE_GRAPH_STDIO === '1') &&
    process.env.OCTOCODE_GRAPH_STDIO !== '0' &&
    !onStderr;
  const parsedStdio = useStdio ? parseStdioToolCall(args) : undefined;
  if (parsedStdio) {
    const attempt = callOverStdio(
      command,
      parsedStdio.tool,
      parsedStdio.input,
      rooted,
      timeout,
      signal
    );
    if (attempt) {
      try {
        const out = await attempt;
        const r = settle(args, partial, out);
        toolHook?.({
          id,
          state: 'done',
          args,
          ms: Date.now() - started,
          bytes: out.stdout.length,
          exitCode: out.err?.code ?? 0,
          ...r,
        });
        if (r.error) throw new Error(r.error);
        return r.value;
      } catch (err) {
        if (!(err instanceof StdioFallback)) {
          toolHook?.({
            id,
            state: 'done',
            args,
            ms: Date.now() - started,
            bytes: 0,
            error: errorMessage(err),
          });
          throw err;
        }
        // Worker died before replying: fall through seamlessly to one-shot execFile.
      }
    }
  }

  return new Promise((fulfill, reject) => {
    const child = execFile(
      command[0],
      [...command.slice(1), ...nativeArgs(args)],
      {
        maxBuffer: MAX_CLI_BUFFER,
        timeout,
        ...(signal && { signal }),
        ...(rooted && {
          cwd: rooted,
          env: { ...process.env, WORKSPACE_ROOT: rooted },
        }),
      },
      (err, stdout, stderr) => {
        const r = settle(args, partial, { err, stdout, stderr });
        toolHook?.({
          id,
          state: 'done',
          args,
          ms: Date.now() - started,
          bytes: stdout.length,
          exitCode: err?.code ?? 0,
          ...r,
        });
        if (r.error) reject(new Error(r.error));
        else fulfill(r.value);
      }
    );
    if (onStderr) {
      let rest = '';
      child.stderr?.on('data', chunk => {
        const lines = (rest + chunk).split('\n');
        rest = lines.pop() ?? '';
        for (const line of lines) if (line) onStderr(line);
      });
    }
  });
}

export async function pool<T, R>(
  items: readonly T[],
  size: number,
  fn: (item: T, index: number) => R | Promise<R>
) {
  const out = Array.from<R>({ length: items.length });
  let next = 0;
  await Promise.all(
    Array.from({ length: Math.min(size, items.length) }, async () => {
      while (next < items.length) {
        const i = next++;
        out[i] = await fn(items[i], i);
      }
    })
  );
  return out;
}

// True when `octocode-mcp <args>` exits 0 (help text is not JSON, so octocode() cannot be used for it).
export async function cliOk(args: string[]) {
  try {
    const command = await selectedCli();
    execFileSync(command[0], [...command.slice(1), ...nativeArgs(args)], {
      stdio: 'ignore',
    });
    return true;
  } catch {
    return false;
  }
}
