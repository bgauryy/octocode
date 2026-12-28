// The shared graph cache: content-addressed results that every build, refresh and result directory reuses, kept in
// the Octocode home (OCTOCODE_HOME, else ~/.octocode) under graph-cache/. Keys hold everything that changes an
// answer, never a modification time, so a hit is the answer a new run would compute:
//   chunks/<k>/   a chunk's section result and evidence. Key: the engine executable's digest, this package's version
//                 and code digest, the options that change output, the section path and every file it owns (content
//                 digests of graph sources and configs; the other listed paths by name). The entry also records the
//                 configs the engine reads outside the chunk (its snapshot manifest's `inputs`, plus the conventional
//                 config names of every ancestor up to the workspace): a lookup checks each one's digest again.
//   lsp/<k>.json  one declaration's callees answer. Key: the engine digest, the language server route that answers
//                 its file (command, arguments, the executables' stamps), the configs of its directories, its file
//                 digest, name, line and kind. The entry records the digest of every file the answer points into; a
//                 lookup checks them again. The LSP mode is not part of the key: it chooses which declarations are
//                 probed, never what one probe answers, so `--lsp all` reuses the answers `--lsp smart` paid for.
//   derived/<namespace>/<k>.json.gz   data derived the same way (package closures, search indexes): getDerived and
//                 putDerived take the namespace and the parts that decide it.
// A version bump changes every key, so nothing is migrated. A corrupt entry is a miss: logged, removed, rewritten.
// Entries are written whole under tmp/ and renamed into place; readers touch what they use, and `cache prune`
// evicts the least recently used.
import { CONFIG_FIELDS, getOctocodeHome } from '@octocodeai/config';
import { createHash, randomUUID } from 'node:crypto';
import {
  constants,
  copyFileSync,
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  realpathSync,
  renameSync,
  rmSync,
  statSync,
  utimesSync,
  writeFileSync,
} from 'node:fs';
import { readFile, stat } from 'node:fs/promises';
import {
  basename,
  delimiter,
  dirname,
  extname,
  isAbsolute,
  join,
  relative,
  resolve,
  sep,
} from 'node:path';
import { fileURLToPath } from 'node:url';
import { gunzipSync, gzipSync } from 'node:zlib';
import { writeFileAtomicSync } from './out-lock.ts';
import {
  engineDigest,
  errorMessage,
  isRecord,
  nativeWorkspaceRoot,
  octocode,
  octocodeCliOverride,
  pool,
} from './lib.ts';
import type { BuiltGraph } from './graph-pages.ts';
import type { Declaration, Emit, SectionData } from './types.ts';

/** Bumped when an entry's layout or meaning changes: every key changes with it. */
export const CACHE_FORMAT = 1;

/** The cache directory: graph-cache in the Octocode home (OCTOCODE_HOME when set, else ~/.octocode). */
export function cacheHome(env: NodeJS.ProcessEnv = process.env) {
  return join(getOctocodeHome(env), 'graph-cache');
}

/** Whether a build or refresh reads and writes the cache (`--no-cache`: off). Every lookup is a `cache` event. */
export interface CacheSettings {
  enabled: boolean;
}

/** Why a lookup missed: the first key part that differs from the nearest previous entry. */
export interface MissReason {
  part: string;
  detail: string;
}

/** A `cache` event: one chunk, or one probe group (the declarations of one file), hit or missed. */
export interface CacheEvent {
  type: 'cache';
  scope: 'chunk' | 'lsp';
  id: string;
  state: 'hit' | 'miss' | 'off';
  key?: string;
  hits?: number;
  misses?: number;
  reason?: MissReason;
}

function canonical(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map(canonical).join(',')}]`;
  if (isRecord(value))
    return `{${Object.keys(value)
      .filter(k => value[k] !== undefined)
      .sort()
      .map(k => `${JSON.stringify(k)}:${canonical(value[k])}`)
      .join(',')}}`;
  return JSON.stringify(value) ?? 'null';
}

/** The key of a value: sha256 of its canonical JSON (object keys sorted). */
export const cacheKey = (value: unknown) =>
  createHash('sha256').update(canonical(value)).digest('hex');

const short = (digest: string | null | undefined) =>
  digest ? digest.slice(0, 12) : 'absent';

// File digests, remembered per process by the file's identity (device, inode, size, both times): an edit changes the
// Process-wide digest memo keyed by path and full file stamp (device, inode, size, nanosecond modification and
// change time), bounded so long-lived MCP processes cannot grow without bound.
const MAX_DIGEST_MEMO = 50_000;
const digests = new Map<string, { stamp: string; digest: string }>();

/** The sha256 of a file's content; null when it is missing or not a file. */
export async function fileDigest(path: string): Promise<string | null> {
  let s;
  try {
    s = await stat(path, { bigint: true });
  } catch {
    return null;
  }
  if (!s.isFile()) return null;
  const stamp = `${s.dev}-${s.ino}-${s.size}-${s.mtimeNs}-${s.ctimeNs}`;
  const known = digests.get(path);
  if (known?.stamp === stamp) return known.digest;
  let bytes;
  try {
    bytes = await readFile(path);
  } catch {
    return null;
  }
  const digest = createHash('sha256').update(bytes).digest('hex');
  if (digests.size >= MAX_DIGEST_MEMO) digests.clear();
  digests.set(path, { stamp, digest });
  return digest;
}

/** Digests of many absolute paths, by path. */
export async function fileDigests(paths: readonly string[]) {
  const unique = [...new Set(paths)];
  const values = await pool(unique, 16, fileDigest);
  return Object.fromEntries(unique.map((p, i) => [p, values[i]])) as Record<
    string,
    string | null
  >;
}

// The package that runs this module: its version and the digest of the code that shapes a chunk's result. From
// sources (tests, a checkout) that is the import closure of section.ts and this module; from the published build,
// every bundled Node module.
let packageId: { version: string; code: string } | undefined;
export function packageIdentity() {
  if (packageId) return packageId;
  const here = fileURLToPath(import.meta.url);
  let dir = dirname(here);
  while (!existsSync(join(dir, 'package.json')) && dirname(dir) !== dir)
    dir = dirname(dir);
  let version = 'unknown';
  try {
    const pj: unknown = JSON.parse(
      readFileSync(join(dir, 'package.json'), 'utf8')
    );
    if (isRecord(pj) && typeof pj.version === 'string') version = pj.version;
  } catch {
    /* a package without a readable manifest keeps the code digest only */
  }
  const files = here.endsWith('.ts') ? sourceModules(dir) : bundledModules(dir);
  const hash = createHash('sha256');
  for (const f of files.toSorted()) {
    hash.update(relative(dir, f));
    hash.update('\0');
    hash.update(readFileSync(f));
    hash.update('\0');
  }
  packageId = { version, code: hash.digest('hex') };
  return packageId;
}

function sourceModules(pkg: string) {
  const src = join(pkg, 'src');
  if (!existsSync(src)) return [];
  return readdirSync(src, { recursive: true, withFileTypes: true })
    .filter(
      e =>
        e.isFile() &&
        e.name.endsWith('.ts') &&
        !/^(browser|assets)(\/|$)/.test(
          relative(src, e.parentPath).split(sep).join('/')
        )
    )
    .map(e => join(e.parentPath, e.name));
}

function bundledModules(pkg: string) {
  const dist = join(pkg, 'dist');
  if (!existsSync(dist)) return [];
  return readdirSync(dist, { recursive: true, withFileTypes: true })
    .filter(
      e =>
        e.isFile() &&
        /\.m?js$/.test(e.name) &&
        !/^(browser|assets)(\/|$)/.test(
          relative(dist, e.parentPath).split(sep).join('/')
        )
    )
    .map(e => join(e.parentPath, e.name));
}

// Config files the engine and the language servers read beside the sources (package manifests, TypeScript and
// JavaScript, Cargo, Go, Python, JVM, C#/dotnet and C/C++ projects). A superset is safe: a change only costs a miss.
const CONFIG =
  /^(package\.json|[tj]sconfig(\..*)?\.json|deno\.jsonc?|Cargo\.(toml|lock)|go\.(mod|work|sum)|pyproject\.toml|setup\.cfg|requirements\.txt|Pipfile|pyrightconfig\.json|pnpm-workspace\.yaml|pom\.xml|(build|settings)\.gradle(\.kts)?|build\.sbt|CMakeLists\.txt|compile_commands\.json|Directory\.Build\.(props|targets)|.*\.(csproj|fsproj|vbproj|sln|slnx))$/;
const CONFIG_NAMES = [
  'package.json',
  'tsconfig.json',
  'tsconfig.base.json',
  'jsconfig.json',
  'deno.json',
  'Cargo.toml',
  'Cargo.lock',
  'go.mod',
  'go.work',
  'pyproject.toml',
  'setup.cfg',
  'requirements.txt',
  'Pipfile',
  'pyrightconfig.json',
  'pnpm-workspace.yaml',
  'pom.xml',
  'build.gradle',
  'build.gradle.kts',
  'settings.gradle',
  'settings.gradle.kts',
  'build.sbt',
  'CMakeLists.txt',
  'compile_commands.json',
  'Directory.Build.props',
  'Directory.Build.targets',
];

// Directories from `dir` up to `top` (inclusive) when `dir` lies inside it; else none.
function ancestors(dir: string, top: string) {
  const out: string[] = [];
  const rel = relative(top, dir);
  if (rel.startsWith('..') || isAbsolute(rel)) return out;
  for (let d = dir; ; d = dirname(d)) {
    out.push(d);
    if (d === top || dirname(d) === d) break;
  }
  return out;
}

const readJson = (file: string): unknown =>
  JSON.parse(readFileSync(file, 'utf8'));

// Copy-on-write where the filesystem supports it: entries and result directories never share an inode, so writing
// one never changes the other.
function copyTree(from: string, to: string) {
  mkdirSync(to, { recursive: true });
  for (const e of readdirSync(from, { withFileTypes: true })) {
    const [src, dst] = [join(from, e.name), join(to, e.name)];
    if (e.isDirectory()) copyTree(src, dst);
    else if (e.isFile()) copyFileSync(src, dst, constants.COPYFILE_FICLONE);
  }
}

function touch(path: string) {
  const now = new Date();
  try {
    utimesSync(path, now, now);
  } catch {
    /* an entry removed meanwhile is a miss next time */
  }
}

function writeAtomic(file: string, data: string | Buffer) {
  writeFileAtomicSync(file, data);
}

const shard = (key: string) => key.slice(0, 2);

/** The parts a chunk's result depends on: its key is their digest. */
export interface ChunkParts {
  format: number;
  engine: string;
  package: { version: string; code: string };
  /** The Octocode settings the engine reads (config files and OCTOCODE_* variables), as one digest. */
  settings: string;
  options: { exclude: string[]; file: string | null; cross: boolean };
  section: string;
  /** Section-relative path → content digest for graph sources and configs, `listed` for any other listed file. */
  files: Record<string, string | null>;
}

interface ChunkMeta {
  format: number;
  key: string;
  parts: ChunkParts;
  /** Original section path when stored (used to distinguish clone rebinds from in-place replacements). */
  sectionPath?: string;
  /** Config paths outside the chunk's files (relative to sectionDir when possible, else absolute) → digest (null: absent). */
  inputs: Record<string, string | null>;
  snapshot: { id: string; counts: unknown; digest?: string };
  /** The engine's own record of its versions, from the snapshot manifest when it could be read. */
  reported?: Record<string, unknown>;
  at: string;
}

// Native publish_snapshot appends a six-hex root tag before the optional
// collision sequence. A decimal-only root tag is still part of the scope.
const TIMESTAMPED_SNAPSHOT = /^\d{8}T\d{6}Z-(.+-[0-9a-f]{6})(?:-\d+)?$/;

function timestampScope(id: string): string | undefined {
  const scope = TIMESTAMPED_SNAPSHOT.exec(id)?.[1];
  // A six-digit sequence after a tag is indistinguishable from a numeric
  // tag after a hex-looking slug. Require independent manifest proof.
  return scope && !/-[0-9a-f]{6}-\d{6}$/.test(id) ? scope : undefined;
}

function isTimestampEquivalentSnapshot(a: string, b: string): boolean {
  if (a === b) return true;
  const scope = timestampScope(a);
  return scope !== undefined && scope === timestampScope(b);
}

/** A chunk's lookup: its key, the entry that answers it (null on a miss) and why it missed. */
export interface ChunkProbe {
  key: string;
  hit: boolean;
  reason?: MissReason;
  /** On a hit: the cached result restored into `dir` for the fresh snapshot, or null when the engine disagrees. */
  restore(dir: string, snap: BuiltGraph): Promise<SectionData | null>;
  /** After a build: the result in `dir` stored under this key. */
  store(dir: string, data: SectionData): Promise<void>;
}

/** What a chunk build asks the cache with. */
export interface ChunkRequest {
  id: string;
  section: string;
  /** The section's own directory (a file section: its directory). */
  sectionDir: string;
  /** Section-relative paths of every listed file the chunk owns. */
  files: string[];
  exclude: string[];
  file: string | null;
  cross: boolean;
  /** Extensions with a graph grammar: their content is part of the key. */
  extensions: ReadonlySet<string>;
}

/** The lspSearch route that serves an extension, as `octocode-mcp lsp-server status --json` lists it. */
interface Route {
  extension?: string;
  available?: boolean;
  server?: {
    command?: string;
    args?: string[];
    source?: string;
    languageId?: string;
    initializationOptions?: unknown;
  };
}

// A server executable's identity without running it: its real path, size and modification time, and the
// `name@version` of the package that holds it, when one does.
function executableStamp(path: string) {
  let file = path;
  if (!isAbsolute(file)) {
    const found = (process.env.PATH ?? '')
      .split(delimiter)
      .filter(Boolean)
      .map(d => join(d, file))
      .find(p => statSync(p, { throwIfNoEntry: false })?.isFile());
    if (!found) return { path, missing: true };
    file = found;
  }
  try {
    const real = realpathSync(file);
    const s = statSync(real);
    if (!s.isFile()) return null;
    let pkg: string | undefined;
    for (let d = dirname(real); dirname(d) !== d; d = dirname(d)) {
      const pj = join(d, 'package.json');
      if (!existsSync(pj)) continue;
      const m = readJson(pj);
      if (isRecord(m)) pkg = `${String(m.name)}@${String(m.version)}`;
      break;
    }
    return { path: real, size: s.size, mtime: s.mtimeMs, pkg };
  } catch {
    return { path, missing: true };
  }
}

/** One declaration's callees answer as lspSearch gave it: every definition with its absolute path and call sites. */
export interface RawCallee {
  path: string;
  symbolName: string;
  line: number;
  sites: { line?: number }[];
}

/** A declaration probed for callees. */
export interface ProbedDeclaration {
  id: string;
  file: string;
  name: string;
  line: number;
  kind: string;
}

/** The LSP answers cache as lspPhase sees it (lsp.ts): look up a batch of declarations, store complete answers. */
export interface ProbeCache {
  lookup(
    probes: readonly ProbedDeclaration[]
  ): Promise<Map<string, RawCallee[]>>;
  store(probe: ProbedDeclaration, callees: RawCallee[]): void;
  /** Writes the stored answers and reports each probe group (the declarations of one file). */
  flush(): Promise<void>;
}

interface LspEntry {
  format: number;
  key: string;
  file: string;
  name: string;
  line: number;
  deps: Record<string, string | null>;
  callees: RawCallee[];
  at: string;
}

/** The declarations of one file in one LSP pass: the key parts they share, and how many hit and missed. */
interface LspGroup {
  parts: LspGroupParts;
  hits: number;
  misses: number;
  reason?: MissReason;
}

interface LspGroupParts {
  engine: string;
  server: string;
  settings: string;
  level: 'server';
  configs: string;
  context: string;
  digest: string | null;
}

/** Content-addressed binding context for LSP probe caching (decoupled from timestamped snapshot IDs). */
export interface ProbeCacheContext {
  /** Declared symbol surface in the repository (file, name, kind, exported, params, returns). */
  declarations?: readonly Pick<
    Declaration,
    'file' | 'name' | 'kind' | 'exported' | 'params' | 'returns'
  >[];
  /** Scope options that bound which files are visible to the workspace. */
  options?: {
    exclude?: readonly string[];
    scopes?: readonly string[];
    maxDepth?: number;
    file?: string | null;
  };
  /** Direct local imports (`source -> target`) so editing an imported file invalidates its importers. */
  imports?: readonly { source: string; target: string }[];
  /** Legacy fallback snapshot IDs when declarations are not supplied. */
  snapshots?: readonly string[];
}

const MAX_ROUTE_MEMO = 16;
const processRouteMemo = new Map<string, Promise<Map<string, string> | null>>();

function fileStampSync(path: string): string {
  const s = statSync(path, { throwIfNoEntry: false });
  return s?.isFile() ? `${s.size}:${s.mtimeMs}:${s.ctimeMs}` : 'absent';
}

/** The cache of one build or refresh: settings, the identities every key shares, and the record of lookups. */
export class RunCache {
  readonly settings: CacheSettings;
  readonly home: string;
  readonly events: CacheEvent[] = [];
  private readonly emit: Emit;
  private shared?: Promise<{
    engine: string;
    package: { version: string; code: string };
    settings: string;
    lspSettings: string;
    workspace: string;
  }>;
  private routes?: Promise<Map<string, string> | null>;
  private readonly configMemo = new Map<string, Promise<string>>();

  constructor(settings: CacheSettings, emit: Emit, home = cacheHome()) {
    this.settings = settings;
    this.emit = emit;
    this.home = home;
  }

  private note(text: string) {
    this.emit({ type: 'note', level: 'warn', text: `graph cache: ${text}` });
  }

  private record(event: Omit<CacheEvent, 'type'>) {
    const e: CacheEvent = { type: 'cache', ...event };
    this.events.push(e);
    this.emit({ ...e });
  }

  // The parts every key shares, read once per run.
  private identities() {
    this.shared ??= (async () => {
      const [engine, workspace] = await Promise.all([
        engineDigest(),
        nativeWorkspaceRoot(),
      ]);
      const [settings, lspSettings] = await Promise.all([
        settingsDigest(workspace, false),
        settingsDigest(workspace, true),
      ]);
      return {
        engine,
        package: packageIdentity(),
        settings,
        lspSettings,
        workspace,
      };
    })();
    return this.shared;
  }

  // The conventional configs of `dir` and its ancestors up to the workspace root, as one digest.
  private configsOf(dir: string, workspace: string) {
    let found = this.configMemo.get(dir);
    if (!found) {
      found = (async () =>
        cacheKey(
          await fileDigests(
            ancestors(dir, workspace).flatMap(d =>
              CONFIG_NAMES.map(n => join(d, n))
            )
          )
        ))();
      this.configMemo.set(dir, found);
    }
    return found;
  }

  private corrupt(path: string, error: unknown) {
    this.note(
      `corrupt entry ${path} (${errorMessage(error).split('\n')[0]}): removed, rebuilt`
    );
    rmSync(path, { recursive: true, force: true });
  }

  // ---- chunks ----

  private chunkDir(key: string) {
    return join(this.home, 'chunks', shard(key), key);
  }

  private sectionIndex(section: string) {
    return join(this.home, 'chunks', 'sections', `${cacheKey(section)}.json`);
  }

  private readMeta(dir: string): ChunkMeta | null {
    const file = join(dir, 'meta.json');
    if (!existsSync(dir)) return null;
    try {
      const meta = readJson(file);
      if (
        !isRecord(meta) ||
        meta.format !== CACHE_FORMAT ||
        !isRecord(meta.parts) ||
        !isRecord(meta.inputs) ||
        !isRecord(meta.snapshot) ||
        !existsSync(join(dir, 'data.json.gz'))
      )
        throw new Error('missing fields or result');
      return meta as unknown as ChunkMeta;
    } catch (error) {
      this.corrupt(dir, error);
      return null;
    }
  }

  // The nearest previous entry of a section: the most recently used one with another key.
  private nearestChunk(section: string, key: string) {
    let keys: string[] = [];
    try {
      const index = readJson(this.sectionIndex(section));
      if (isRecord(index) && Array.isArray(index.keys))
        keys = index.keys.filter((k): k is string => typeof k === 'string');
    } catch {
      return null;
    }
    const metas = keys
      .filter(k => k !== key)
      .flatMap(k => {
        const dir = this.chunkDir(k);
        const meta = existsSync(dir) ? this.readMeta(dir) : null;
        if (!meta) return [];
        const st = statSync(join(dir, 'meta.json'), { throwIfNoEntry: false });
        return st ? [{ meta, used: st.mtimeMs }] : [];
      });
    return metas.toSorted((a, b) => b.used - a.used)[0]?.meta ?? null;
  }

  /** Looks a chunk up; a disabled cache answers a miss that stores nothing. */
  async chunk(request: ChunkRequest): Promise<ChunkProbe> {
    if (!this.settings.enabled) {
      this.record({ scope: 'chunk', id: request.id, state: 'off' });
      return {
        key: '',
        hit: false,
        restore: async () => null,
        store: async () => {},
      };
    }
    const ids = await this.identities();
    const contentOf = (p: string) =>
      request.extensions.has(extname(p).slice(1).toLowerCase()) ||
      CONFIG.test(basename(p));
    const content = await fileDigests(
      request.files.filter(contentOf).map(p => join(request.sectionDir, p))
    );
    const files = Object.fromEntries(
      request.files
        .toSorted()
        .map(p => [
          p,
          contentOf(p) ? content[join(request.sectionDir, p)] : 'listed',
        ])
    );
    const parts: ChunkParts = {
      format: CACHE_FORMAT,
      engine: ids.engine,
      package: ids.package,
      settings: ids.settings,
      options: {
        exclude: request.exclude.toSorted(),
        file: request.file,
        cross: request.cross,
      },
      section: request.file ? basename(request.section) : request.id,
      files,
    };
    const key = cacheKey(parts);
    const dir = this.chunkDir(key);
    const meta = this.readMeta(dir);
    let reason: MissReason | undefined;
    if (meta) {
      const inputEntries = Object.entries(meta.inputs);
      const resolvedInputs = inputEntries.map(([p]) =>
        isAbsolute(p) ? p : resolve(request.sectionDir, p)
      );
      const now = await fileDigests(resolvedInputs);
      const changedIdx = inputEntries.findIndex(
        ([, digest], i) => now[resolvedInputs[i]] !== digest
      );
      if (changedIdx >= 0) {
        const [rawPath, beforeDigest] = inputEntries[changedIdx];
        const absPath = resolvedInputs[changedIdx];
        reason = {
          part: 'input',
          detail: `${rawPath} ${short(beforeDigest)} → ${short(now[absPath])}`,
        };
      }
    } else reason = diffChunk(parts, this.nearestChunk(request.section, key));
    const hit = !reason;
    const record = (r?: MissReason) =>
      this.record({
        scope: 'chunk',
        id: request.id,
        state: r ? 'miss' : 'hit',
        key,
        ...(r && { reason: r }),
      });
    if (!hit) record(reason);
    return {
      key,
      hit,
      ...(reason && { reason }),
      restore: async (out, snap) => {
        // A hit's lookup found the entry.
        const m = meta!;
        const countsMatch =
          canonical(snap.counts) === canonical(m.snapshot.counts);
        let idCompatible =
          snap.graph === m.snapshot.id ||
          isTimestampEquivalentSnapshot(snap.graph, m.snapshot.id);
        if (
          !idCompatible &&
          timestampScope(snap.graph) &&
          timestampScope(m.snapshot.id) &&
          m.sectionPath &&
          resolve(request.section) !== resolve(m.sectionPath)
        ) {
          // Content-identical clone at a different directory gets a distinct slug/root_tag in its timestamped snapshot ID.
          idCompatible = true;
        }
        if (!idCompatible && countsMatch && m.snapshot.digest) {
          const freshManifest = await snapshotManifest(snap.graph);
          if (
            freshManifest?.digest &&
            freshManifest.digest === m.snapshot.digest
          ) {
            idCompatible = true;
          }
        }
        // Matching totals alone cannot prove that two non-timestamped snapshots bind the same edges.
        if (!idCompatible || !countsMatch) {
          record({
            part: 'engine',
            detail: !idCompatible
              ? `native snapshot changed from ${m.snapshot.id} to ${snap.graph}`
              : `native snapshot ${snap.graph} has different counts`,
          });
          return null;
        }
        let restored: SectionData;
        try {
          restored = JSON.parse(
            gunzipSync(readFileSync(join(dir, 'data.json.gz'))).toString('utf8')
          );
          if (
            restored.snapshot.id !== m.snapshot.id ||
            !existsSync(join(dir, 'evidence', 'ingest.json.gz'))
          )
            throw new Error('missing or inconsistent snapshot evidence');
        } catch (error) {
          this.corrupt(dir, error);
          record({ part: 'cache', detail: 'corrupt section data' });
          return null;
        }
        const needsRebind =
          snap.graph !== m.snapshot.id ||
          resolve(request.section) !== resolve(restored.section);
        mkdirSync(out, { recursive: true });
        copyTree(join(dir, 'evidence'), join(out, 'evidence'));
        if (needsRebind) {
          const snapRoot = snap.root
            ? resolve(snap.root)
            : restored.snapshot.root;
          const queryRoot =
            snap.root &&
            statSync(snap.root, { throwIfNoEntry: false })?.isFile()
              ? dirname(snap.root)
              : (snap.root ?? restored.snapshot.queryRoot);
          restored = {
            ...restored,
            section: resolve(request.section),
            snapshot: {
              ...restored.snapshot,
              id: snap.graph,
              root: snapRoot,
              queryRoot,
            },
          };
          writeAtomic(
            join(out, 'evidence', 'ingest.json.gz'),
            gzipSync(JSON.stringify(snap))
          );
          writeAtomic(
            join(out, 'data.json.gz'),
            gzipSync(JSON.stringify(restored))
          );
        } else {
          copyFileSync(
            join(dir, 'data.json.gz'),
            join(out, 'data.json.gz'),
            constants.COPYFILE_FICLONE
          );
        }
        touch(join(dir, 'meta.json'));
        record();
        return restored;
      },
      store: async (out, data) => {
        // A frozen copy's snapshot lives in that result directory only; a failed chunk has no result.
        if (data.frozen) return;
        await this.storeChunk(
          key,
          parts,
          request.section,
          request.sectionDir,
          out,
          data,
          ids.workspace
        );
      },
    };
  }

  private async storeChunk(
    key: string,
    parts: ChunkParts,
    sectionPath: string,
    sectionDir: string,
    out: string,
    data: SectionData,
    workspace: string
  ) {
    try {
      const manifest = await snapshotManifest(data.snapshot.id);
      const inside = (p: string) =>
        !relative(sectionDir, p).startsWith('..') &&
        parts.files[relative(sectionDir, p).split(sep).join('/')] !== undefined;
      const conventional = ancestors(
        parts.options.file ? sectionDir : dirname(sectionDir),
        workspace
      ).flatMap(d => CONFIG_NAMES.map(n => join(d, n)));
      const paths = [...conventional, ...(manifest?.inputs ?? [])].filter(
        p => !inside(p)
      );
      const rawInputs = await fileDigests(paths);
      const inputs = Object.fromEntries(
        Object.entries(rawInputs).map(([absPath, digest]) => {
          const rel = relative(sectionDir, absPath);
          const storedKey =
            rel && !isAbsolute(rel) ? rel.split(sep).join('/') : absPath;
          return [storedKey, digest];
        })
      );
      const meta: ChunkMeta = {
        format: CACHE_FORMAT,
        key,
        parts,
        sectionPath: resolve(sectionPath),
        inputs,
        snapshot: {
          id: data.snapshot.id,
          counts: data.snapshot.counts,
          ...(manifest?.digest && { digest: manifest.digest }),
        },
        ...(manifest?.reported && { reported: manifest.reported }),
        at: new Date().toISOString(),
      };
      const final = this.chunkDir(key);
      const stage = join(this.home, 'tmp', randomUUID());
      let trash: string | null = null;
      mkdirSync(stage, { recursive: true });
      try {
        copyFileSync(
          join(out, 'data.json.gz'),
          join(stage, 'data.json.gz'),
          constants.COPYFILE_FICLONE
        );
        if (existsSync(join(out, 'evidence')))
          copyTree(join(out, 'evidence'), join(stage, 'evidence'));
        writeFileSync(join(stage, 'meta.json'), JSON.stringify(meta));
        mkdirSync(dirname(final), { recursive: true });
        if (existsSync(final)) {
          const candidate = `${final}.old.${randomUUID()}`;
          try {
            renameSync(final, candidate);
            trash = candidate;
          } catch (error) {
            if (!(
              error instanceof Error &&
              'code' in error &&
              error.code === 'ENOENT'
            ))
              throw error;
          }
        }
        try {
          renameSync(stage, final);
        } catch (error) {
          if (trash) {
            try {
              renameSync(trash, final);
              trash = null;
            } catch {
              /* another writer already published final */
            }
          }
          throw error;
        }
      } finally {
        rmSync(stage, { recursive: true, force: true });
        if (trash) rmSync(trash, { recursive: true, force: true });
      }
      const index = this.sectionIndex(sectionPath);
      let keys: string[] = [];
      try {
        const known = readJson(index);
        if (isRecord(known) && Array.isArray(known.keys))
          keys = known.keys.filter((k): k is string => typeof k === 'string');
      } catch {
        /* a new or unreadable index starts again */
      }
      writeAtomic(
        index,
        JSON.stringify({
          section: sectionPath,
          keys: [key, ...keys.filter(k => k !== key)].slice(0, 16),
        })
      );
    } catch (error) {
      this.note(`chunk entry not written: ${errorMessage(error)}`);
    }
  }

  // ---- LSP answers ----

  // Each extension's route identity, from the engine's own route listing; null when it cannot be read (the LSP
  // answers are then neither read nor written). Memoized across RunCache instances by engine, workspace, env, and config stamps.
  private serverRoutes() {
    this.routes ??= (async () => {
      try {
        const ids = await this.identities();
        const home = getOctocodeHome();
        const routeMemoKey = cacheKey({
          engine: ids.engine,
          workspace: ids.workspace,
          path: process.env.PATH ?? '',
          home,
          cli: octocodeCliOverride() ?? '',
          globalLsp: fileStampSync(join(home, 'lsp-servers.json')),
          projectLsp: fileStampSync(
            join(ids.workspace, '.octocode', 'lsp-servers.json')
          ),
        });
        let cached = processRouteMemo.get(routeMemoKey);
        if (!cached) {
          cached = (async () => {
            const answer = await octocode(['lsp-server', 'status', '--json']);
            const routes =
              isRecord(answer) && Array.isArray(answer.routes)
                ? (answer.routes as Route[])
                : null;
            if (!routes) throw new Error('no routes in `lsp-server status`');
            return new Map(
              routes.flatMap(r => {
                if (typeof r.extension !== 'string' || !r.server) return [];
                const { command, args = [], source, languageId } = r.server;
                const executables = [command ?? '', ...args].filter(
                  p => p && (isAbsolute(p) || p === command)
                );
                return [
                  [
                    r.extension.replace(/^\./, ''),
                    cacheKey({
                      command,
                      args,
                      source,
                      languageId,
                      initializationOptions: r.server.initializationOptions,
                      available: r.available,
                      stamps: executables.map(executableStamp),
                    }),
                  ] as const,
                ];
              })
            );
          })();
          if (processRouteMemo.size >= MAX_ROUTE_MEMO) processRouteMemo.clear();
          processRouteMemo.set(routeMemoKey, cached);
          cached.catch(() => {
            if (processRouteMemo.get(routeMemoKey) === cached)
              processRouteMemo.delete(routeMemoKey);
          });
        }
        return await cached;
      } catch (error) {
        this.note(
          `LSP answers not cached: the language server routes are unknown (${errorMessage(error).split('\n')[0]})`
        );
        return null;
      }
    })();
    return this.routes;
  }

  /** The LSP answers cache for probes under `root` (lsp.ts ProbeCache); null when it is off or cannot key. */
  async probes(
    root: string,
    contextInput: readonly string[] | ProbeCacheContext
  ): Promise<ProbeCache | null> {
    if (!this.settings.enabled) return null;
    const [ids, routes] = await Promise.all([
      this.identities(),
      this.serverRoutes(),
    ]);
    if (!routes) return null;
    // Key binding context by symbol-surface fingerprint + scope options instead of timestamped snapshot IDs,
    // so a 1-line body edit preserves unchanged files' LSP cache entries while declaration/scope changes invalidate.
    let context: string;
    const importsByFile = new Map<string, string[]>();
    if (Array.isArray(contextInput)) {
      context = cacheKey({
        snapshots: contextInput.toSorted(),
        compactCallees: true,
      });
    } else {
      const ctx = contextInput as ProbeCacheContext;
      if (ctx.imports) {
        for (const edge of ctx.imports) {
          if (edge.target.startsWith('pkg:')) continue;
          const list = importsByFile.get(edge.source) ?? [];
          if (!list.includes(edge.target)) list.push(edge.target);
          importsByFile.set(edge.source, list);
        }
      }
      if (ctx.declarations) {
        const symbolSurface = ctx.declarations
          .map(d => [
            d.file,
            d.name,
            d.kind,
            d.exported,
            d.params ?? null,
            d.returns ?? null,
          ])
          .toSorted((a, b) => {
            const ka = `${String(a[0])}\0${String(a[1])}\0${String(a[2])}`;
            const kb = `${String(b[0])}\0${String(b[1])}\0${String(b[2])}`;
            return ka < kb ? -1 : ka > kb ? 1 : 0;
          });
        context = cacheKey({
          symbolSurface,
          options: ctx.options
            ? {
                exclude: (ctx.options.exclude ?? []).toSorted(),
                scopes: ctx.options.scopes
                  ? [...ctx.options.scopes].toSorted()
                  : null,
                maxDepth: ctx.options.maxDepth ?? null,
                file: ctx.options.file ?? null,
              }
            : null,
          compactCallees: true,
        });
      } else {
        context = cacheKey({
          snapshots: (ctx.snapshots ?? []).toSorted(),
          compactCallees: true,
        });
      }
    }
    const groups = new Map<string, LspGroup>();
    const pending: { key: string; relFile: string; entry: LspEntry }[] = [];
    const entryFile = (key: string) =>
      join(this.home, 'lsp', shard(key), `${key}.json`);
    const groupIndex = (file: string) =>
      join(this.home, 'lsp', 'files', `${cacheKey(file)}.json`);
    // One group per file, created once: concurrent lookups of its declarations share it.
    const pendingGroups = new Map<string, Promise<LspGroup>>();
    const groupOf = (file: string) => {
      const abs = join(root, file);
      let g = pendingGroups.get(abs);
      if (!g) {
        const ext = extname(file).slice(1);
        g = (async () => {
          const group: LspGroup = {
            parts: {
              engine: ids.engine,
              server: routes.get(ext) ?? `none:${ext}`,
              settings: ids.lspSettings,
              level: 'server',
              configs: await this.configsOf(dirname(abs), ids.workspace),
              context,
              digest: await fileDigest(abs),
            },
            hits: 0,
            misses: 0,
          };
          groups.set(abs, group);
          return group;
        })();
        pendingGroups.set(abs, g);
      }
      return g;
    };
    const keyOf = (p: ProbedDeclaration, parts: LspGroupParts) =>
      cacheKey({
        format: CACHE_FORMAT,
        scope: 'lsp-callees',
        ...parts,
        file: join(root, p.file),
        name: p.name,
        line: p.line,
        kind: p.kind,
      });
    // Why a declaration of this group has no entry: what changed since the group's last recorded parts.
    const groupReason = (abs: string, parts: LspGroupParts): MissReason => {
      try {
        const index = readJson(groupIndex(abs));
        const last =
          isRecord(index) && Array.isArray(index.records) && index.records[0];
        if (isRecord(last)) {
          for (const part of [
            'engine',
            'server',
            'settings',
            'level',
            'configs',
          ] as const)
            if (last[part] !== parts[part])
              return {
                part,
                detail: `${short(String(last[part]))} → ${short(parts[part])}`,
              };
          if (last.digest !== parts.digest)
            return {
              part: 'file',
              detail: `${abs} ${short(String(last.digest))} → ${short(parts.digest)}`,
            };
          if (last.context !== parts.context)
            return {
              part: 'context',
              detail: 'the repository binding context changed',
            };
          return {
            part: 'declaration',
            detail: 'not answered in full before (new, moved or unanswered)',
          };
        }
      } catch {
        /* no index: nothing was cached for this file */
      }
      return { part: 'none', detail: 'no previous entry for this file' };
    };
    return {
      lookup: async probes => {
        const found = new Map<string, RawCallee[]>();
        await pool(probes, 16, async p => {
          const g = await groupOf(p.file);
          const abs = join(root, p.file);
          const file = entryFile(keyOf(p, g.parts));
          let entry: LspEntry | null = null;
          if (existsSync(file))
            try {
              const e = readJson(file);
              if (
                !isRecord(e) ||
                e.format !== CACHE_FORMAT ||
                !Array.isArray(e.callees) ||
                !isRecord(e.deps)
              )
                throw new Error('missing fields');
              entry = e as unknown as LspEntry;
            } catch (error) {
              this.corrupt(file, error);
            }
          let reason: MissReason | undefined;
          if (entry) {
            const deps = entry.deps;
            const now = await fileDigests(Object.keys(deps));
            const changed = Object.keys(deps).find(d => now[d] !== deps[d]);
            if (changed)
              reason = {
                part: 'callee',
                detail: `${changed} ${short(deps[changed])} → ${short(now[changed])}`,
              };
          } else reason = groupReason(abs, g.parts);
          if (reason) {
            g.misses++;
            g.reason ??= reason;
          } else {
            g.hits++;
            found.set(p.id, entry!.callees);
            touch(file);
          }
        });
        return found;
      },
      store: (p, callees) => {
        const g = groups.get(join(root, p.file));
        if (!g) return;
        const key = keyOf(p, g.parts);
        pending.push({
          key,
          relFile: p.file,
          entry: {
            format: CACHE_FORMAT,
            key,
            file: join(root, p.file),
            name: p.name,
            line: p.line,
            deps: {},
            callees,
            at: new Date().toISOString(),
          },
        });
      },
      flush: async () => {
        for (const { key, relFile, entry } of pending)
          try {
            // An edit while the server answered: the answer may be of the new text, the key is of the old.
            if (
              (await fileDigest(entry.file)) !==
              groups.get(entry.file)?.parts.digest
            )
              continue;
            const depPaths = [
              ...entry.callees.map(c => c.path),
              ...(importsByFile.get(relFile) ?? []).map(target =>
                join(root, target)
              ),
            ];
            entry.deps = await fileDigests(depPaths);
            writeAtomic(entryFile(key), JSON.stringify(entry));
          } catch (error) {
            this.note(`LSP entry not written: ${errorMessage(error)}`);
          }
        pending.length = 0;
        for (const [abs, g] of groups) {
          this.record({
            scope: 'lsp',
            id: relative(root, abs),
            state: g.misses ? 'miss' : 'hit',
            hits: g.hits,
            misses: g.misses,
            ...(g.reason && { reason: g.reason }),
          });
          try {
            const file = groupIndex(abs);
            let records: unknown[] = [];
            try {
              const known = readJson(file);
              if (isRecord(known) && Array.isArray(known.records))
                records = known.records;
            } catch {
              /* a new index */
            }
            writeAtomic(
              file,
              JSON.stringify({
                file: abs,
                records: [
                  { ...g.parts, at: new Date().toISOString() },
                  ...records,
                ].slice(0, 8),
              })
            );
          } catch (error) {
            this.note(`LSP index not written: ${errorMessage(error)}`);
          }
        }
        groups.clear();
        pendingGroups.clear();
      },
    };
  }

  /** Hits and misses so far, by scope (an LSP count is per declaration). */
  summary() {
    const of = (scope: CacheEvent['scope']) => {
      const events = this.events.filter(e => e.scope === scope);
      const final = new Map(events.map(e => [e.id, e]));
      const list = [...final.values()];
      return scope === 'chunk'
        ? {
            hit: list.filter(e => e.state === 'hit').length,
            miss: list.filter(e => e.state === 'miss').length,
          }
        : {
            hit: list.reduce((a, e) => a + (e.hits ?? 0), 0),
            miss: list.reduce((a, e) => a + (e.misses ?? 0), 0),
          };
    };
    return {
      enabled: this.settings.enabled,
      chunks: of('chunk'),
      lsp: of('lsp'),
    };
  }
}

// The first part of `parts` that differs from the nearest previous entry's: the engine, this package, the settings,
// an option, then a file (changed, added or removed).
function diffChunk(parts: ChunkParts, previous: ChunkMeta | null): MissReason {
  if (!previous)
    return { part: 'none', detail: 'no previous entry for this section' };
  const p = previous.parts;
  if (p.engine !== parts.engine) {
    const v = previous.reported;
    return {
      part: 'engine',
      detail: `executable ${short(p.engine)} → ${short(parts.engine)}${v ? ` (cached entry built by analysis ${String(v.analysisVersion)}, format ${String(v.formatVersion)})` : ''}`,
    };
  }
  if (p.package?.version !== parts.package.version)
    return {
      part: 'package',
      detail: `version ${p.package?.version} → ${parts.package.version}`,
    };
  if (p.package?.code !== parts.package.code)
    return {
      part: 'package',
      detail: `code ${short(p.package?.code)} → ${short(parts.package.code)}`,
    };
  if (p.settings !== parts.settings)
    return {
      part: 'settings',
      detail: `${short(p.settings)} → ${short(parts.settings)}`,
    };
  for (const option of ['exclude', 'file', 'cross'] as const)
    if (canonical(p.options?.[option]) !== canonical(parts.options[option]))
      return {
        part: `option ${option}`,
        detail: `${canonical(p.options?.[option])} → ${canonical(parts.options[option])}`,
      };
  const before = p.files ?? {};
  const names = [
    ...new Set([...Object.keys(before), ...Object.keys(parts.files)]),
  ].toSorted();
  const changed = names.filter(n => before[n] !== parts.files[n]);
  if (changed.length) {
    const n = changed[0];
    const what =
      before[n] === undefined
        ? 'added'
        : parts.files[n] === undefined
          ? 'removed'
          : `${short(before[n])} → ${short(parts.files[n])}`;
    return {
      part: 'file',
      detail: `${n} ${what}${changed.length > 1 ? ` (+${changed.length - 1} more)` : ''}`,
    };
  }
  return { part: 'section', detail: `${p.section} → ${parts.section}` };
}

// ---- what the engine reads besides the tree ----

// The four deterministic Octocode config/env file paths for a workspace root (zero subprocesses, always current with env/cwd).
function settingsFiles(rootKey: string): string[] {
  const home = getOctocodeHome();
  return [
    join(home, '.octocoderc'),
    join(rootKey, '.octocode', '.octocoderc'),
    join(home, '.env'),
    join(rootKey, '.octocode', '.env'),
  ];
}

// Variables that name this process's tools, transport tuning, or home directory, not an engine setting.
const NOT_SETTINGS = new Set([
  'OCTOCODE_CLI',
  'OCTOCODE_CODING_AGENT',
  'OCTOCODE_LANE',
  'OCTOCODE_GRAPH_STDIO',
  'OCTOCODE_GRAPH_STDIO_IDLE_MS',
  'OCTOCODE_GRAPH_CONTRACT_CACHE',
  'OCTOCODE_NATIVE_BIN',
  'OCTOCODE_HOME',
]);

// Variables that affect LSP routing only, never AST graph extraction (`chunks/`).
const LSP_ONLY_SETTINGS = new Set(['OCTOCODE_LSP_ROUTER']);

/**
 * Every setting's environment variable, derived directly from `@octocodeai/config`'s `CONFIG_FIELDS`.
 */
export const SETTING_ENV: ReadonlySet<string> = new Set(
  CONFIG_FIELDS.flatMap(f => (f.env?.name ? [f.env.name] : []))
);

// The Octocode environment variables and config files, as one digest: the engine's settings come from them.
async function settingsDigest(rootKey: string, includeLspOnly: boolean) {
  const env = Object.fromEntries(
    Object.entries(process.env)
      .filter(
        ([k]) =>
          ((k.startsWith('OCTOCODE_') && !NOT_SETTINGS.has(k)) ||
            SETTING_ENV.has(k)) &&
          (includeLspOnly || !LSP_ONLY_SETTINGS.has(k))
      )
      .toSorted(([a], [b]) => (a < b ? -1 : 1))
  );
  if (includeLspOnly && !('OCTOCODE_LSP_ROUTER' in env)) {
    env.OCTOCODE_LSP_ROUTER = 'default';
  }
  return cacheKey({ env, files: await fileDigests(settingsFiles(rootKey)) });
}

const MAX_GRAPH_HOME_MEMO = 64;
const graphHomeMemo = new Map<string, Promise<string>>();

function configFilesMentionGraphHome(files: readonly string[]): boolean {
  for (const file of files) {
    try {
      if (!existsSync(file)) continue;
      const text = readFileSync(file, 'utf8');
      if (/\b(?:OCTOCODE_GRAPH_HOME|graphHome|graph_home|graph)\b/.test(text))
        return true;
    } catch {
      /* unreadable config file falls back cleanly */
    }
  }
  return false;
}

// Where the engine keeps snapshots: its configured graph home, else <workspace>/.octocode/graph.
// Avoids spawning `config get OCTOCODE_GRAPH_HOME` in the common case (env var or no custom config) and invalidates if env/cwd/files change.
async function graphHome(): Promise<string | null> {
  const envGraphHome = process.env.OCTOCODE_GRAPH_HOME?.trim();
  if (envGraphHome) return envGraphHome;
  let rootKey: string;
  try {
    rootKey = await nativeWorkspaceRoot();
  } catch {
    return null;
  }
  const files = settingsFiles(rootKey);
  if (!configFilesMentionGraphHome(files)) {
    return join(rootKey, '.octocode', 'graph');
  }
  const memoKey = cacheKey({
    rootKey,
    home: getOctocodeHome(),
    cli: octocodeCliOverride() ?? '',
    stamps: files.map(fileStampSync),
  });
  let pending = graphHomeMemo.get(memoKey);
  if (!pending) {
    pending = (async () => {
      const answer = await octocode([
        'config',
        'get',
        'OCTOCODE_GRAPH_HOME',
        '--json',
      ]);
      if (
        isRecord(answer) &&
        answer.key === 'OCTOCODE_GRAPH_HOME' &&
        typeof answer.value === 'string'
      )
        return answer.value;
      return join(rootKey, '.octocode', 'graph');
    })();
    if (graphHomeMemo.size >= MAX_GRAPH_HOME_MEMO) graphHomeMemo.clear();
    graphHomeMemo.set(memoKey, pending);
    pending.catch(() => {
      if (graphHomeMemo.get(memoKey) === pending) graphHomeMemo.delete(memoKey);
    });
  }
  try {
    return await pending;
  } catch {
    return join(rootKey, '.octocode', 'graph');
  }
}

// The engine's manifest of a snapshot: the configs it read (`inputs`, absolute), its binary digest, and the versions it was built with.
async function snapshotManifest(id: string) {
  const home = await graphHome();
  if (!home) return null;
  try {
    const m = readJson(join(home, id, 'manifest.json'));
    if (!isRecord(m) || typeof m.root !== 'string') return null;
    const root = m.root;
    return {
      digest: typeof m.digest === 'string' ? m.digest : undefined,
      inputs: isRecord(m.inputs)
        ? Object.keys(m.inputs).map(p => resolve(root, p))
        : [],
      reported: Object.fromEntries(
        [
          'formatVersion',
          'analysisVersion',
          'factsSchemaVersion',
          'octocodeVersion',
          'buildIdentity',
        ].map(k => [k, m[k]])
      ),
    };
  } catch {
    return null;
  }
}

// ---- derived data ----

/** A derived value (a package closure, a search index) by its namespace and the parts that decide it. */
export function getDerived(
  namespace: string,
  parts: unknown,
  { home = cacheHome(), log = defaultLog }: DerivedOptions = {}
): unknown {
  const file = derivedFile(home, namespace, parts);
  if (!existsSync(file)) return null;
  try {
    const entry: unknown = JSON.parse(
      gunzipSync(readFileSync(file)).toString('utf8')
    );
    if (
      !isRecord(entry) ||
      entry.format !== CACHE_FORMAT ||
      entry.namespace !== namespace ||
      !('value' in entry)
    )
      throw new Error('missing fields');
    touch(file);
    return entry.value;
  } catch (error) {
    log(
      `graph cache: corrupt entry ${file} (${errorMessage(error).split('\n')[0]}): removed, rebuilt`
    );
    rmSync(file, { force: true });
    return null;
  }
}

/** Stores a derived value under its namespace and parts (getDerived reads it back). */
export function putDerived(
  namespace: string,
  parts: unknown,
  value: unknown,
  { home = cacheHome(), log = defaultLog }: DerivedOptions = {}
) {
  try {
    writeAtomic(
      derivedFile(home, namespace, parts),
      gzipSync(
        JSON.stringify({
          format: CACHE_FORMAT,
          namespace,
          parts,
          value,
          at: new Date().toISOString(),
        })
      )
    );
  } catch (error) {
    log(`graph cache: derived entry not written: ${errorMessage(error)}`);
  }
}

/** Where derived entries live and where a corrupt one is reported. */
export interface DerivedOptions {
  home?: string;
  log?: (text: string) => void;
}

const defaultLog = (text: string) => process.stderr.write(`${text}\n`);

function derivedFile(home: string, namespace: string, parts: unknown) {
  if (!/^[a-z0-9][a-z0-9-]*$/.test(namespace))
    throw new Error(`Invalid derived namespace ${namespace}`);
  const key = cacheKey({ format: CACHE_FORMAT, namespace, parts });
  return join(home, 'derived', namespace, shard(key), `${key}.json.gz`);
}

// ---- upkeep ----

/** One evictable entry: its path, kind, bytes and last use. */
interface Unit {
  path: string;
  kind: string;
  bytes: number;
  used: number;
}

function sizeOf(path: string): number {
  const s = statSync(path, { throwIfNoEntry: false });
  if (!s) return 0;
  if (!s.isDirectory()) return s.size;
  try {
    return readdirSync(path).reduce((a, n) => a + sizeOf(join(path, n)), 0);
  } catch {
    return 0;
  }
}

const dirs = (path: string) => {
  try {
    return readdirSync(path, { withFileTypes: true })
      .filter(e => e.isDirectory())
      .map(e => e.name);
  } catch {
    return [];
  }
};
const filesIn = (path: string) => {
  try {
    return readdirSync(path, { withFileTypes: true })
      .filter(e => e.isFile())
      .map(e => e.name);
  } catch {
    return [];
  }
};

// Every entry of the cache. Indexes (chunks/sections, lsp/files) are bookkeeping, never evicted.
function units(home: string): Unit[] {
  const out: Unit[] = [];
  const chunks = join(home, 'chunks');
  for (const s of dirs(chunks).filter(d => d !== 'sections'))
    for (const k of dirs(join(chunks, s)).filter(d => !d.includes('.old.'))) {
      const path = join(chunks, s, k);
      const dirSt = statSync(path, { throwIfNoEntry: false });
      if (!dirSt) continue;
      const meta = statSync(join(path, 'meta.json'), { throwIfNoEntry: false });
      out.push({
        path,
        kind: 'chunk',
        bytes: sizeOf(path),
        used: meta?.mtimeMs ?? 0,
      });
    }
  const lsp = join(home, 'lsp');
  for (const s of dirs(lsp).filter(d => d !== 'files'))
    for (const f of filesIn(join(lsp, s))) {
      const path = join(lsp, s, f);
      const st = statSync(path, { throwIfNoEntry: false });
      if (!st) continue;
      out.push({ path, kind: 'lsp', bytes: st.size, used: st.mtimeMs });
    }
  const derived = join(home, 'derived');
  for (const ns of dirs(derived))
    for (const s of dirs(join(derived, ns)))
      for (const f of filesIn(join(derived, ns, s))) {
        const path = join(derived, ns, s, f);
        const st = statSync(path, { throwIfNoEntry: false });
        if (!st) continue;
        out.push({
          path,
          kind: `derived:${ns}`,
          bytes: st.size,
          used: st.mtimeMs,
        });
      }
  return out;
}

/** Entries and bytes by kind, with the oldest and newest last use. */
export function cacheStats(home = cacheHome()) {
  const all = units(home);
  const byKind: Record<string, { entries: number; bytes: number }> = {};
  let minUsed = Infinity;
  let maxUsed = -Infinity;
  for (const u of all) {
    const k = (byKind[u.kind] ??= { entries: 0, bytes: 0 });
    k.entries++;
    k.bytes += u.bytes;
    if (u.used) {
      if (u.used < minUsed) minUsed = u.used;
      if (u.used > maxUsed) maxUsed = u.used;
    }
  }
  return {
    home,
    entries: all.length,
    bytes: all.reduce((a, u) => a + u.bytes, 0),
    indexBytes:
      sizeOf(join(home, 'chunks', 'sections')) +
      sizeOf(join(home, 'lsp', 'files')),
    byKind,
    oldestUse: Number.isFinite(minUsed)
      ? new Date(minUsed).toISOString()
      : null,
    newestUse: Number.isFinite(maxUsed)
      ? new Date(maxUsed).toISOString()
      : null,
  };
}

/** Evicts the least recently used entries until the entries hold at most `maxBytes`. */
export function pruneCache(maxBytes: number, home = cacheHome()) {
  if (!Number.isSafeInteger(maxBytes) || maxBytes < 0)
    throw new Error('--max-bytes requires a nonnegative integer');
  const all = units(home).toSorted((a, b) => a.used - b.used);
  const before = all.reduce((a, u) => a + u.bytes, 0);
  let total = before;
  const removed: Unit[] = [];
  for (const u of all) {
    if (total <= maxBytes) break;
    rmSync(u.path, { recursive: true, force: true });
    total -= u.bytes;
    removed.push(u);
  }
  return {
    home,
    maxBytes,
    before: { entries: all.length, bytes: before },
    after: { entries: all.length - removed.length, bytes: total },
    removed: { entries: removed.length, bytes: before - total },
  };
}
