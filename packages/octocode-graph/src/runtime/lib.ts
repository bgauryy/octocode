// Shared helpers: flag parsing, async octocode-mcp calls with a tool-call hook, a small worker pool.
import { getOctocodeHome, loadOctocodeEnv } from '@octocodeai/config';
import { AsyncLocalStorage } from 'node:async_hooks';
import { constants as bufferConstants } from 'node:buffer';
import { execFile, execFileSync, spawn } from 'node:child_process';
import type { ChildProcess, ExecFileException } from 'node:child_process';
import { createHash } from 'node:crypto';
import {
  closeSync,
  existsSync,
  openSync,
  readFileSync,
  readSync,
  realpathSync,
  statSync,
} from 'node:fs';
import { homedir } from 'node:os';
import { trace, tracing } from './lib/trace.ts';
import { executableDigest, freezeExecutable } from './lib/pin-cli.ts';
import { writeFileAtomicSync } from './out-lock.ts';
import { basename, isAbsolute, join, relative, resolve, sep } from 'node:path';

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

// Resolve lazily so replay and offline queries need no binary. Invalidate automatically if OCTOCODE_CLI changes.
let cli: string[] | undefined;
let resolving: Promise<string[]> | undefined;
let cliEnvKey: string | undefined;
let pinnedDigest: string | undefined;
const nativeExecutableMemo = new Map<string, boolean>();

function isNativeExecutable(filePath: string): boolean {
  const st = statSync(filePath, { bigint: true, throwIfNoEntry: false });
  // Only inspect regular files so FIFOs/sockets/directories can never block openSync.
  if (!st?.isFile()) return false;
  const memoKey = `${filePath}\0${st.mtimeNs}\0${st.size}`;
  const cached = nativeExecutableMemo.get(memoKey);
  if (cached !== undefined) return cached;
  let fd: number | undefined;
  let result = false;
  try {
    fd = openSync(filePath, 'r');
    const header = Buffer.alloc(64);
    const bytesRead = readSync(fd, header, 0, header.length, 0);
    if (bytesRead >= 4) {
      // ELF (\x7fELF)
      if (
        header[0] === 0x7f &&
        header[1] === 0x45 &&
        header[2] === 0x4c &&
        header[3] === 0x46
      ) {
        result = true;
      } else if (bytesRead >= 64 && header[0] === 0x4d && header[1] === 0x5a) {
        // PE / Windows executable: verify DOS header e_lfanew points to "PE\0\0".
        const peOffset = header.readUInt32LE(0x3c);
        if (peOffset >= 0x40 && BigInt(peOffset + 4) <= st.size) {
          const peSig = Buffer.alloc(4);
          if (readSync(fd, peSig, 0, 4, peOffset) === 4) {
            result =
              peSig[0] === 0x50 &&
              peSig[1] === 0x45 &&
              peSig[2] === 0x00 &&
              peSig[3] === 0x00;
          }
        }
      } else {
        const u32 = header.readUInt32BE(0);
        // Single-arch Mach-O (32/64-bit, big/little endian)
        if (
          u32 === 0xfeedface ||
          u32 === 0xcefaedfe ||
          u32 === 0xfeedfacf ||
          u32 === 0xcffaedfe
        ) {
          result = true;
        } else if (
          bytesRead >= 8 &&
          (u32 === 0xcafebabe ||
            u32 === 0xbebafeca ||
            u32 === 0xcafebabf ||
            u32 === 0xbfbafeca)
        ) {
          // Universal/Fat Mach-O: nfat_arch is a small positive integer (< 32), distinguishing it from Java .class files.
          const littleEndian = u32 === 0xbebafeca || u32 === 0xbfbafeca;
          const nfatArch = littleEndian
            ? header.readUInt32LE(4)
            : header.readUInt32BE(4);
          result = nfatArch >= 1 && nfatArch < 0x20;
        }
      }
    }
  } catch {
    result = false;
  } finally {
    if (fd !== undefined) closeSync(fd);
  }
  nativeExecutableMemo.set(memoKey, result);
  return result;
}

/**
 * Whether a canonicalized binary path resides in an immutable installed location:
 * either an installed npm package (`node_modules/@octocodeai/...`) or a versioned download
 * directory (`<OCTOCODE_HOME>/native/<version>/...`). Mutable workspace builds (such as
 * `packages/octocode-native/npm/...`) and symlinks resolving into them return `false`.
 */
export function isImmutableInstalledBinary(
  filePath: string,
  env: NodeJS.ProcessEnv = process.env
): boolean {
  let canonical: string;
  try {
    canonical = realpathSync(filePath);
  } catch {
    return false;
  }
  if (/(?:^|[\\/])node_modules[\\/]@octocodeai[\\/]/.test(canonical))
    return true;
  const nativeRoot = join(octocodeHomeFor(env, process.cwd()), 'native');
  let canonicalNative: string;
  try {
    canonicalNative = realpathSync(nativeRoot);
  } catch {
    return false;
  }
  const rel = relative(canonicalNative, canonical);
  if (!rel || rel.startsWith('..') || isAbsolute(rel)) return false;
  // Expect at least `<version>/<binary>` under `<OCTOCODE_HOME>/native/`.
  return rel.split(/[\\/]/).length >= 2;
}

function syncCliEnv() {
  const nextKey = `${octocodeCliOverride() ?? ''}\0${process.env.OCTOCODE_NATIVE_BIN ?? ''}`;
  if (cliEnvKey !== nextKey) {
    cliEnvKey = nextKey;
    cli = undefined;
    resolving = undefined;
    contract = undefined;
    pinnedDigest = undefined;
    nativeExecutableMemo.clear();
  }
}

async function selectedCli() {
  syncCliEnv();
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

const CONTRACT_CACHE_VERSION = 1;
const CONTRACT_ENV_KEYS = [
  'ENABLE_LOCAL',
  'TOOLS_TO_RUN',
  'ENABLE_TOOLS',
  'DISABLE_TOOLS',
  'OCTOCODE_TOOLS_PRESET',
  'TEST_NO_LSP',
] as const;

function contractCachePath(digest: string): string {
  const env = Object.fromEntries(
    CONTRACT_ENV_KEYS.map(key => [key, process.env[key] ?? null])
  );
  const hash = createHash('sha256')
    .update(JSON.stringify({ v: CONTRACT_CACHE_VERSION, digest, env }))
    .digest('hex');
  return join(
    getOctocodeHome(),
    'cache',
    'pinned-cli',
    'contracts',
    `${hash}.json`
  );
}

function readCachedContract(file: string): GraphLimits | null {
  try {
    const raw: unknown = JSON.parse(readFileSync(file, 'utf8'));
    if (!isRecord(raw) || raw.version !== CONTRACT_CACHE_VERSION) return null;
    if (
      !isPositiveInteger(raw.graphBatch) ||
      !(raw.lspBatch === null || isPositiveInteger(raw.lspBatch)) ||
      !isPositiveInteger(raw.maxTargets) ||
      !isPositiveInteger(raw.fileGroup) ||
      !Array.isArray(raw.extensions) ||
      !raw.extensions.every(e => typeof e === 'string')
    )
      return null;
    return {
      graphBatch: raw.graphBatch,
      lspBatch: raw.lspBatch,
      maxTargets: raw.maxTargets,
      fileGroup: raw.fileGroup,
      extensions: new Set(raw.extensions),
    };
  } catch {
    return null;
  }
}

function writeCachedContract(file: string, limits: GraphLimits): void {
  try {
    writeFileAtomicSync(
      file,
      JSON.stringify({
        version: CONTRACT_CACHE_VERSION,
        graphBatch: limits.graphBatch,
        lspBatch: limits.lspBatch,
        maxTargets: limits.maxTargets,
        fileGroup: limits.fileGroup,
        extensions: [...limits.extensions].toSorted(),
      })
    );
  } catch {
    /* cache write failure must never fail contract loading */
  }
}

// Ask the selected launcher which executable served the catalog. Read the contract again from
// its private copy: a package install or rebuild can replace the source between discovery and copy.
let contract: Promise<GraphLimits> | undefined;
export function prepareGraphRun() {
  syncCliEnv();
  contract ??= loadGraphContract().catch((error: unknown) => {
    contract = undefined;
    throw error;
  });
  return contract;
}

/**
 * The sha256 of the pinned engine executable. The engine reports its analysis and format versions only inside each
 * snapshot's manifest, never through a tool or CLI answer, so the graph cache keys engine answers by this digest:
 * every engine change, a version bump included, changes it.
 */
export async function engineDigest() {
  await prepareGraphRun();
  return pinnedDigest ?? basename(cli![0]).replace(/\.[^.]*$/, '');
}

async function loadGraphContract(): Promise<GraphLimits> {
  const contractStart = performance.now();
  const schema = async <T = SchemaAnswer>(
    command: string[],
    args: string[],
    signal?: AbortSignal
  ): Promise<T> => {
    const operation =
      args
        .find(arg => arg.startsWith('operation='))
        ?.slice('operation='.length) ??
      (args.includes('__graphRun')
        ? 'bundle'
        : args[0] === '__graph'
          ? 'graph'
          : 'catalog');
    const start = performance.now();
    const raw = await new Promise<string>((fulfill, reject) => {
      const child = execFile(
        command[0],
        [...command.slice(1), ...args],
        { encoding: 'utf8', maxBuffer: Infinity, ...(signal && { signal }) },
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
      if (tracing) {
        trace('childStart', start, { operation });
        child.stdout?.once('data', () =>
          trace('firstByte', start, { operation })
        );
      }
    });
    const parseStart = performance.now();
    const value: T = JSON.parse(raw);
    if (tracing)
      trace('schemaParse', parseStart, {
        operation,
        bytes: Buffer.byteLength(raw),
      });
    if (isRecord(value) && typeof value.error === 'string')
      throw new Error(value.error);
    return value;
  };
  // The machine form: without --json the engine prints the text an agent reads.
  const full = ['--view', 'full', '--json'];
  const override = octocodeCliOverride();
  const selectionStart = performance.now();
  const selected = await selectedCli();
  const singleNativeOverride =
    Boolean(override) &&
    selected.length === 1 &&
    isAbsolute(selected[0]) &&
    isNativeExecutable(selected[0]);
  const useContractCache =
    (!override ||
      process.env.OCTOCODE_GRAPH_CONTRACT_CACHE === '1' ||
      singleNativeOverride) &&
    process.env.OCTOCODE_GRAPH_CONTRACT_CACHE !== '0';
  let source: unknown;
  if (
    (!override && selected.length === 1 && isAbsolute(selected[0])) ||
    singleNativeOverride
  ) {
    // resolveCli() already resolved the native binary directly, or OCTOCODE_CLI names a native binary directly.
    source = selected[0];
  } else {
    source = (await schema(selected, ['schema', ...full])).executable;
  }
  if (typeof source !== 'string' || !isAbsolute(source))
    throw new Error(
      'The CLI catalog must identify its native executable. Update Octocode and retry.'
    );

  // Executing an immutable installed binary (`node_modules/@octocodeai/...` or `<OCTOCODE_HOME>/native/<version>/...`)
  // directly avoids copying the full image and launching it from a new path on every cold home.
  // Mutable workspace builds (e.g. `packages/octocode-native/npm/...`),
  // symlinks resolving into them, and dev overrides ALWAYS pin a private copy via single-pass freezeExecutable().
  const directAllowed =
    !process.env.OCTOCODE_NATIVE_BIN?.trim() &&
    (!override || singleNativeOverride) &&
    isImmutableInstalledBinary(source);
  trace('selection', selectionStart, {
    branch: directAllowed ? 'installed' : 'override',
  });

  const fetchSchemas = async (target: string[], signal?: AbortSignal) => {
    // Only direct native binaries speak the private bootstrap. Preserve
    // custom launchers, and retry only an older engine's explicit refusal.
    if (!override || singleNativeOverride) {
      try {
        const views = await schema<SchemaAnswer[]>(
          target,
          ['__graph', 'schema', '__graphRun', '--json'],
          signal
        );
        if (
          !Array.isArray(views) ||
          views.length !== 5 ||
          !views.every(isRecord) ||
          !Array.isArray(views[0].tools) ||
          !Array.isArray(views[1].tools)
        )
          throw new Error('The CLI returned an invalid graph schema bundle');
        return views;
      } catch (error) {
        if (!(
          error instanceof Error &&
          isRecord(error.cause) &&
          error.cause.code === 2 &&
          error.message.startsWith('Unknown tool: __graphRun.')
        ))
          throw error;
      }
    }
    return Promise.all([
      schema(target, ['schema', ...full], signal),
      schema(target, ['__graph', 'schema', ...full], signal),
      ...['unresolved', 'witnesses', 'symbols'].map(operation =>
        schema(
          target,
          [
            '__graph',
            'schema',
            'graphQuery',
            '--select',
            `operation=${operation}`,
            '--json',
          ],
          signal
        )
      ),
    ]);
  };

  let pinned: string[];
  let digest: string;
  let prefetchedSchemas: ReturnType<typeof fetchSchemas> | undefined;

  if (directAllowed) {
    const canonicalSource = realpathSync(source);
    pinned = [canonicalSource];
    // On a cold OCTOCODE_HOME where no contract cache exists yet, overlap the single-pass SHA-256 digest with
    // schema discovery on the immutable binary; abort and discard prefetched schemas if digest fails or retries.
    const hasContractsDir =
      useContractCache &&
      existsSync(join(getOctocodeHome(), 'cache', 'pinned-cli', 'contracts'));
    if (hasContractsDir) {
      digest = await executableDigest(canonicalSource);
    } else {
      const prefetchAbort = new AbortController();
      let digestRetried = false;
      prefetchedSchemas = fetchSchemas(pinned, prefetchAbort.signal);
      prefetchedSchemas.catch(() => {});
      try {
        digest = await executableDigest(canonicalSource, undefined, {
          onRetry: () => {
            digestRetried = true;
            prefetchAbort.abort();
          },
        });
      } catch (error) {
        prefetchAbort.abort();
        throw error;
      }
      if (digestRetried) prefetchedSchemas = undefined;
    }
  } else {
    const frozen = await freezeExecutable(source);
    pinned = [frozen];
    digest = basename(frozen).replace(/\.[^.]*$/, '');
  }

  const cacheFile = useContractCache ? contractCachePath(digest) : null;
  if (cacheFile && !prefetchedSchemas) {
    const lookupStart = performance.now();
    const cached = readCachedContract(cacheFile);
    trace('contractLookup', lookupStart, { hit: !!cached });
    if (cached) {
      cli = pinned;
      pinnedDigest = digest;
      trace('contract', contractStart, { digest, hit: true });
      return cached;
    }
  }
  // Keep each selected operation's schema: its own target capacity can differ from the other operations.
  const [catalog, graph, unresolved, witnesses, symbols] =
    await (prefetchedSchemas ?? fetchSchemas(pinned));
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
  if (
    !catalog.grammarCapabilities.every(
      g =>
        isRecord(g) &&
        (g.graphFacts === undefined || typeof g.graphFacts === 'boolean') &&
        (!g.graphFacts ||
          (Array.isArray(g.extensions) &&
            g.extensions.every(e => typeof e === 'string')))
    )
  )
    throw new Error('The CLI catalog has invalid grammarCapabilities');
  const limits: GraphLimits = {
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
  if (cacheFile) writeCachedContract(cacheFile, limits);
  cli = pinned;
  pinnedDigest = digest;
  trace('contract', contractStart, { digest, hit: false });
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

function isLocalPath(value: string): boolean {
  if (!value.trim()) return false;
  if (value.split(/[/\\]/).includes('..')) return false;
  const windowsAbs = value.length >= 3 && /^[A-Za-z]:[/\\]/.test(value);
  return (
    isAbsolute(value) ||
    value === '~' ||
    value.startsWith('~/') ||
    value.startsWith('~\\') ||
    windowsAbs
  );
}

function osHomeDir(env: NodeJS.ProcessEnv): string {
  if (process.platform === 'win32') {
    const fromProfile = env.USERPROFILE?.trim();
    if (fromProfile) return fromProfile;
    const fromHome = env.HOME?.trim();
    if (fromHome) return fromHome;
  } else {
    const fromHome = env.HOME?.trim();
    if (fromHome) return fromHome;
  }
  try {
    return homedir();
  } catch {
    return '';
  }
}

function expandHomePath(value: string, env: NodeJS.ProcessEnv): string {
  if (value === '~') return osHomeDir(env);
  if (value.startsWith('~/') || value.startsWith('~\\'))
    return join(osHomeDir(env), value.slice(2));
  return value;
}

// Match native acquire.rs `octocode_home`: relative OCTOCODE_HOME resolves against `cwd`, not process.cwd().
function octocodeHomeFor(env: NodeJS.ProcessEnv, cwd: string): string {
  const caseInsensitive = process.platform === 'win32';
  let override: string | undefined;
  if (!caseInsensitive) {
    override = env.OCTOCODE_HOME;
  } else {
    for (const [k, v] of Object.entries(env))
      if (k.toUpperCase() === 'OCTOCODE_HOME' && v !== undefined) {
        override = v;
        break;
      }
  }
  const trimmed = override?.trim();
  if (trimmed)
    return isAbsolute(trimmed) ? resolve(trimmed) : resolve(cwd, trimmed);
  return join(osHomeDir(env), '.octocode');
}

// Match native loader.rs `strip_features`: strip UTF-8 BOM, `//` and closed `/* */` comments, and trailing commas
// outside JSON strings (leaving unterminated `/*` intact so JSON.parse fails cleanly).
function stripJsoncFeatures(content: string): string {
  const input = content.startsWith('\uFEFF') ? content.slice(1) : content;
  let noComments = '';
  let inString = false;
  for (let i = 0; i < input.length;) {
    const c = input[i];
    const next = input[i + 1];
    if (!inString && c === '"') {
      inString = true;
      noComments += c;
      i++;
      continue;
    }
    if (inString) {
      noComments += c;
      if (c === '\\' && next !== undefined) {
        noComments += next;
        i += 2;
        continue;
      }
      if (c === '"') inString = false;
      i++;
      continue;
    }
    if (c === '/' && next === '/') {
      while (i < input.length && input[i] !== '\n') i++;
      continue;
    }
    if (c === '/' && next === '*') {
      const end = input.indexOf('*/', i + 2);
      if (end >= 0) {
        i = end + 2;
        continue;
      }
      noComments += input.slice(i);
      break;
    }
    noComments += c;
    i++;
  }
  let clean = '';
  inString = false;
  for (let i = 0; i < noComments.length;) {
    const c = noComments[i];
    if (inString) {
      clean += c;
      if (c === '\\' && i + 1 < noComments.length) {
        clean += noComments[i + 1];
        i += 2;
        continue;
      }
      if (c === '"') inString = false;
      i++;
      continue;
    }
    if (c === '"') {
      inString = true;
      clean += c;
      i++;
      continue;
    }
    if (c === ',') {
      let j = i + 1;
      while (j < noComments.length && /\s/.test(noComments[j])) j++;
      if (
        j < noComments.length &&
        (noComments[j] === '}' || noComments[j] === ']')
      ) {
        i++;
        continue;
      }
    }
    clean += c;
    i++;
  }
  return clean;
}

/**
 * Resolve `local.workspaceRoot` / `WORKSPACE_ROOT` in-process with exact native config precedence:
 * process `WORKSPACE_ROOT` -> home `<OCTOCODE_HOME>/.env` -> home `<OCTOCODE_HOME>/.octocoderc` (JSONC) -> `cwd`.
 * Non-blank invalid process `WORKSPACE_ROOT` shadows home `.env` and falls through directly to `.octocoderc`.
 * Workspace `.env` and `.octocoderc` are ignored (`WORKSPACE_ROOT` is a home-trusted protected key).
 */
export function resolveWorkspaceRootInProcess(
  env: NodeJS.ProcessEnv = process.env,
  cwd: string = process.cwd()
): string {
  const caseInsensitive = process.platform === 'win32';
  const pickEnv = (
    source: Record<string, string | undefined>
  ): string | undefined => {
    if (!caseInsensitive) return source.WORKSPACE_ROOT;
    for (const [k, v] of Object.entries(source))
      if (k.toUpperCase() === 'WORKSPACE_ROOT' && v !== undefined) return v;
    return undefined;
  };
  const home = octocodeHomeFor(env, cwd);
  const envRaw = pickEnv(env)?.trim();
  if (envRaw) {
    if (isLocalPath(envRaw)) return resolve(expandHomePath(envRaw, env));
    // Non-blank process WORKSPACE_ROOT shadows home .env even when invalid (matching native dotenv.rs:184).
  } else {
    const { map } = loadOctocodeEnv({ home, trusted: false, caseInsensitive });
    const homeEnvRaw = pickEnv(map)?.trim();
    if (homeEnvRaw && isLocalPath(homeEnvRaw))
      return resolve(expandHomePath(homeEnvRaw, env));
  }

  try {
    const cleaned = stripJsoncFeatures(
      readFileSync(join(home, '.octocoderc'), 'utf8')
    );
    if (cleaned.trim()) {
      const rc: unknown = JSON.parse(cleaned);
      if (isRecord(rc) && isRecord(rc.local)) {
        const rcRaw = rc.local.workspaceRoot;
        if (typeof rcRaw === 'string' && rcRaw.trim() && isLocalPath(rcRaw))
          return resolve(expandHomePath(rcRaw, env));
      }
    }
  } catch {
    /* absent, unreadable, or malformed .octocoderc falls through to default */
  }
  return resolve(cwd);
}

// The engine can root its answers in a configured ancestor of the CLI caller's cwd.
// Resolve in-process via @octocodeai/config for native binaries (matching exact native precedence without a cold
// subprocess), and keep the `config get WORKSPACE_ROOT --json` fallback for custom mock/wrapper OCTOCODE_CLI scripts.
let workspace: Promise<string> | undefined;
let workspaceEnvKey: string | undefined;
export function nativeWorkspaceRoot() {
  const rooted = engineRoots.getStore();
  if (rooted) return Promise.resolve(rooted);
  const override = octocodeCliOverride();
  if (!override) return Promise.resolve(resolveWorkspaceRootInProcess());
  const parts = splitCliOverride(override);
  if (
    parts.length === 1 &&
    isAbsolute(parts[0]) &&
    isNativeExecutable(parts[0])
  )
    return Promise.resolve(resolveWorkspaceRootInProcess());
  const envRoot = process.env.WORKSPACE_ROOT?.trim();
  const nextKey = JSON.stringify([
    process.cwd(),
    envRoot ?? '',
    process.env.OCTOCODE_HOME ?? '',
    override,
  ]);
  if (workspaceEnvKey !== nextKey) {
    workspaceEnvKey = nextKey;
    workspace = undefined;
  }
  workspace ??= octocode(['config', 'get', 'WORKSPACE_ROOT', '--json'])
    .then(answer => {
      // `config get --json` prints one setting object; its key is checked here.
      const setting = answer as { key?: unknown; value?: string | null };
      if (setting.key !== 'WORKSPACE_ROOT')
        throw new Error('Octocode did not report its effective workspace root');
      return resolve(setting.value ?? process.cwd());
    })
    .catch((error: unknown) => {
      if (workspaceEnvKey === nextKey) workspace = undefined;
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
const DEFAULT_STDIO_IDLE_TIMEOUT_MS = 5 * 60_000;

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
  onStderr?: (line: string) => void;
  receivedProgress: boolean;
}

interface StdioWorker {
  key: string;
  child: ChildProcess;
  pending: Map<number, StdioWaiter>;
  syncRefs: () => void;
  stderrTail: () => string;
  closing: boolean;
  closeWhenIdle: boolean;
  idleTimer?: ReturnType<typeof setTimeout>;
  cancelSupported: boolean;
  unackedCancels: number;
  idleClosePromise?: Promise<void>;
  resolveIdleClose?: () => void;
}

let stdioWorker: StdioWorker | undefined;
let stdioSeq = 0;
const stdioUnansweredCrashes = new Map<string, number>();

function stdioIdleTimeoutMs(): number {
  const raw = process.env.OCTOCODE_GRAPH_STDIO_IDLE_MS;
  if (raw === undefined || raw === '') return DEFAULT_STDIO_IDLE_TIMEOUT_MS;
  const parsed = Number(raw);
  return Number.isFinite(parsed) && parsed >= 0
    ? parsed
    : DEFAULT_STDIO_IDLE_TIMEOUT_MS;
}

/** Active in-flight request count on the shared `serve --stdio` worker. */
export function stdioWorkerPendingCount(): number {
  return stdioWorker?.pending.size ?? 0;
}

function abortError(signal: AbortSignal): unknown {
  return (
    signal.reason ?? new DOMException('The operation was aborted', 'AbortError')
  );
}

function clearIdleTimer(worker: StdioWorker): void {
  if (worker.idleTimer !== undefined) {
    clearTimeout(worker.idleTimer);
    worker.idleTimer = undefined;
  }
}

function emitLines(text: string, onLine: (line: string) => void): void {
  for (const rawLine of text.split(/\r?\n/)) {
    if (rawLine) onLine(rawLine);
  }
}

function extractProgressText(
  parsed: Record<string, unknown>
): string | undefined {
  if (typeof parsed.exit === 'number') return undefined;
  if (typeof parsed.progress === 'string') return parsed.progress;
  if (isRecord(parsed.progress) && typeof parsed.progress.line === 'string')
    return parsed.progress.line;
  if (typeof parsed.stderr === 'string') return parsed.stderr;
  return undefined;
}

function sendCancelFrame(worker: StdioWorker, reqId: number): void {
  if (
    worker.closing ||
    !worker.cancelSupported ||
    !worker.child.stdin?.writable
  )
    return;
  worker.unackedCancels++;
  try {
    worker.child.stdin.write(`${JSON.stringify({ cancel: reqId })}\n`, err => {
      if (err) worker.unackedCancels = Math.max(0, worker.unackedCancels - 1);
    });
  } catch {
    worker.unackedCancels = Math.max(0, worker.unackedCancels - 1);
  }
}

function closeWorkerProcess(worker: StdioWorker): Promise<void> {
  clearIdleTimer(worker);
  worker.closing = true;
  if (stdioWorker === worker) stdioWorker = undefined;
  const waiters = [...worker.pending.values()];
  worker.pending.clear();
  for (const waiter of waiters) {
    waiter.cleanup();
    waiter.reject(new Error('octocode-mcp stdio worker closed'));
  }
  const { child } = worker;
  if (child.exitCode !== null || child.killed) {
    worker.resolveIdleClose?.();
    return Promise.resolve();
  }
  child.ref();
  return new Promise<void>(resolveClose => {
    let settled = false;
    const finish = () => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      worker.resolveIdleClose?.();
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

function maybeCloseWhenIdle(worker: StdioWorker): void {
  if (worker.closing || worker.pending.size > 0) return;
  if (worker.closeWhenIdle) {
    void closeWorkerProcess(worker);
    return;
  }
  const idleMs = stdioIdleTimeoutMs();
  if (idleMs > 0 && worker.idleTimer === undefined) {
    worker.idleTimer = setTimeout(() => {
      worker.idleTimer = undefined;
      if (!worker.closing && worker.pending.size === 0) {
        void closeWorkerProcess(worker);
      }
    }, idleMs);
    worker.idleTimer.unref?.();
  }
}

function recycleWorker(worker: StdioWorker, reason: unknown): void {
  clearIdleTimer(worker);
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
  worker.resolveIdleClose?.();
}

/**
 * Gracefully closes the persistent `octocode-mcp serve --stdio` worker so Rust can shut down pooled LSP clients,
 * waiting up to 2s before force-killing. By default (`force: false`), when other in-flight requests are still active
 * on the worker it drains until the ref-count reaches 0 instead of terminating sibling callers.
 */
export async function closeStdioWorker(
  options: { force?: boolean } = {}
): Promise<void> {
  const worker = stdioWorker;
  if (!worker) return;
  if (!options.force && worker.pending.size > 0) {
    worker.closeWhenIdle = true;
    if (stdioWorker === worker) stdioWorker = undefined;
    worker.idleClosePromise ??= new Promise<void>(resolveDrain => {
      worker.resolveIdleClose = resolveDrain;
    });
    return worker.idleClosePromise;
  }
  await closeWorkerProcess(worker);
}

function getStdioWorker(command: string[]): StdioWorker | undefined {
  const key = command.join('\0');
  if ((stdioUnansweredCrashes.get(key) ?? 0) >= MAX_STDIO_UNANSWERED_CRASHES)
    return undefined;
  if (
    stdioWorker?.key === key &&
    !stdioWorker.closing &&
    !stdioWorker.closeWhenIdle &&
    stdioWorker.child.exitCode === null &&
    !stdioWorker.child.killed
  )
    return stdioWorker;
  if (stdioWorker) {
    if (stdioWorker.pending.size > 0) {
      // Let active requests on the previous worker finish draining cleanly.
      stdioWorker.closeWhenIdle = true;
      stdioWorker = undefined;
    } else {
      void closeWorkerProcess(stdioWorker);
    }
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
  let answeredAny = false;
  let chunks: Buffer[] = [];
  let bufferedBytes = 0;

  const worker: StdioWorker = {
    key,
    child,
    pending,
    syncRefs: () => {},
    stderrTail,
    closing: false,
    closeWhenIdle: false,
    cancelSupported: true,
    unackedCancels: 0,
  };

  const syncRefs = () => {
    if (pending.size > 0) {
      clearIdleTimer(worker);
      child.ref();
      (child.stdout as unknown as { ref?: () => void }).ref?.();
      (child.stderr as unknown as { ref?: () => void } | null)?.ref?.();
    } else {
      (child.stdout as unknown as { unref?: () => void }).unref?.();
      (child.stderr as unknown as { unref?: () => void } | null)?.unref?.();
      (child.stdin as unknown as { unref?: () => void }).unref?.();
      child.unref();
      maybeCloseWhenIdle(worker);
    }
  };
  worker.syncRefs = syncRefs;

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

    // Streaming progress/stderr notification frame: carries `id` + `progress`/`stderr`, no `exit` field.
    const progressText = extractProgressText(parsed);
    if (progressText !== undefined && typeof parsed.id === 'number') {
      const waiter = pending.get(parsed.id);
      if (waiter?.onStderr) {
        waiter.receivedProgress = true;
        emitLines(progressText, waiter.onStderr);
      }
      return;
    }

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
      // Pre-Wave-2 native binaries reject `{"cancel": id}` as a malformed request with `id: null`.
      // Absorb that rejection without disturbing concurrent in-flight requests and disable future cancel frames.
      if (
        worker.unackedCancels > 0 &&
        /malformed stdio JSON request/i.test(detail)
      ) {
        worker.unackedCancels = Math.max(0, worker.unackedCancels - 1);
        worker.cancelSupported = false;
        return;
      }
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
    const stderrText = typeof reply.stderr === 'string' ? reply.stderr : '';
    if (waiter.onStderr && !waiter.receivedProgress && stderrText) {
      emitLines(stderrText, waiter.onStderr);
    }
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
      stderr: stderrText,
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
    clearIdleTimer(worker);
    if (worker.closing) {
      worker.resolveIdleClose?.();
      return;
    }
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
    worker.resolveIdleClose?.();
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
  signal: AbortSignal | undefined,
  onStderr: ((line: string) => void) | undefined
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
    ...(onStderr && { progress: true }),
  })}\n`;
  return new Promise<CallOutput>((fulfill, reject) => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const onAbort = () => {
      if (worker.pending.delete(reqId)) {
        cleanup();
        sendCancelFrame(worker, reqId);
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
        if (worker.pending.size === 0) {
          recycleWorker(
            worker,
            new Error(
              `octocode-mcp stdio worker recycled after ${tool} timed out`
            )
          );
        } else {
          sendCancelFrame(worker, reqId);
          worker.syncRefs();
        }
        reject(timeoutErr);
      }, timeout);
    }
    worker.pending.set(reqId, {
      fulfill,
      reject,
      cleanup,
      onStderr,
      receivedProgress: false,
    });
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

// `onStderr` receives each progress/stderr line as the call prints it (graphBuild progress), before the call ends.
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

  const override = octocodeCliOverride();
  const useStdio =
    process.env.OCTOCODE_GRAPH_STDIO !== '0' &&
    (!override ||
      process.env.OCTOCODE_GRAPH_STDIO === '1' ||
      (command.length === 1 && isNativeExecutable(command[0])));
  const parsedStdio = useStdio ? parseStdioToolCall(args) : undefined;
  if (parsedStdio) {
    const attempt = callOverStdio(
      command,
      parsedStdio.tool,
      parsedStdio.input,
      rooted,
      timeout,
      signal,
      onStderr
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
  fn: (item: T, index: number) => R | Promise<R>,
  signal?: AbortSignal
) {
  signal?.throwIfAborted();
  const out = Array.from<R>({ length: items.length });
  let next = 0;
  await Promise.all(
    Array.from({ length: Math.min(size, items.length) }, async () => {
      while (next < items.length) {
        signal?.throwIfAborted();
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
