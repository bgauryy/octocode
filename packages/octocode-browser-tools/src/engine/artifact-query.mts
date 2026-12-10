#!/usr/bin/env node
import {
  openSync,
  readSync,
  closeSync,
  fstatSync,
  lstatSync,
  statSync,
  realpathSync,
  existsSync,
  mkdirSync,
  readFileSync,
  writeFileSync,
  renameSync,
  rmSync,
} from 'node:fs';
import { dirname, isAbsolute, join, relative, resolve } from 'node:path';
import { tmpdir } from 'node:os';
import { createHash, randomUUID } from 'node:crypto';
import { fileURLToPath } from 'node:url';
import { validateFlags } from './cli-flags.mjs';
import { errorMessage } from './error-message.mjs';
import { packageTmpDir } from './engine-io.mjs';
import { jsonPointerWindow } from './json-pointer-index.mjs';
import { getOctocodeHome } from './octocode-config.mjs';

const DENIED_SEGMENTS = new Set([
  'browser-state',
  'pins',
  '.ssh',
  '.aws',
  '.gnupg',
  '.kube',
  '.docker',
  '.git',
]);

const DENIED_BASENAME =
  /^(?:\.env(?:\..+)?|credentials(?:\.json)?|package\.json|package-lock\.json|yarn\.lock|pnpm-lock\.yaml|tsconfig(?:\..+)?\.json|\.npmrc|\.netrc|\.git-credentials|authorized_keys|known_hosts|passwd|shadow|master\.passwd|id_(?:rsa|dsa|ecdsa|ed25519)(?:\.pub)?|cdp-proxy-.*\.json|(?:cdp-)?default-(?:browser-)?bridge-.*\.json|cdp-session-.*\.json|active-session\.json|sessions\.json|storage-state.*\.json|cookies.*\.json)$/i;

const DENIED_EXT = /\.(?:pem|key|p12|pfx|keystore|jks)$/i;

function safeRealpath(target: string): string | null {
  try {
    return realpathSync(target);
  } catch {
    return null;
  }
}

function isWithinDir(childPath: string, parentDir: string): boolean {
  const rel = relative(parentDir, childPath);
  return rel !== '' && !rel.startsWith('..') && !isAbsolute(rel);
}

function hasOctocodeCaptureSubpath(canonicalPath: string): boolean {
  const norm = canonicalPath.replace(/\\/g, '/');
  return (
    norm.includes('/.octocode/octocode-browser-tools/tmp/') ||
    norm.includes('/.octocode/octocode-browser-tools/flows/')
  );
}

function isInOctocodeTmpTree(canonicalPath: string): boolean {
  return canonicalPath.replace(/\\/g, '/').includes('/.octocode/tmp/');
}

function checkDeniedComponents(targetPath: string, rawArg: string) {
  const norm = targetPath.replace(/\\/g, '/');
  const parts = norm.split('/').filter(Boolean);
  const base = parts.at(-1) ?? '';
  if (DENIED_BASENAME.test(base) || DENIED_EXT.test(base)) {
    throw new Error(`Refusing to read restricted file: ${rawArg}`);
  }
  for (const seg of parts.slice(0, -1)) {
    if (DENIED_SEGMENTS.has(seg.toLowerCase())) {
      throw new Error(
        `Refusing to read internal state or secret path: ${rawArg}`
      );
    }
  }
  if (/\/chrome-devtools\/sessions\//i.test(norm)) {
    throw new Error(`Refusing to read browser session state file: ${rawArg}`);
  }
}

export type SourceStatDigest = {
  version: 1;
  file: string;
  size: number;
  mtimeMs: number;
  ctimeMs: number;
  mtimeNs: string;
  ctimeNs: string;
  ino: number;
  dev: number;
  sha256: string;
};

export function assertConfinedCaptureFile(fileArg: string): {
  resolved: string;
  realFile: string;
  stat: ReturnType<typeof statSync>;
} {
  const cwd = process.cwd();
  const resolved = resolve(cwd, fileArg);
  checkDeniedComponents(resolved, fileArg);
  const lst = lstatSync(resolved);
  if (lst.isSymbolicLink()) {
    throw new Error(`Refusing to read symbolic link capture path: ${fileArg}`);
  }
  const realFile = realpathSync(resolved);
  checkDeniedComponents(realFile, fileArg);
  const stat = statSync(realFile, { bigint: true });
  if (!stat.isFile()) {
    throw new Error(`Capture path must be a regular file: ${fileArg}`);
  }

  for (const lexGuard of [
    join(cwd, '.octocode', 'octocode-browser-tools', 'tmp'),
    join(cwd, '.octocode', 'octocode-browser-tools', 'flows'),
    join(cwd, '.octocode'),
  ]) {
    if (isWithinDir(resolved, lexGuard)) {
      const realGuard = safeRealpath(lexGuard);
      if (!realGuard || !isWithinDir(realFile, realGuard)) {
        throw new Error(
          `Refusing symbolic link escaping capture directory: ${fileArg}`
        );
      }
    }
  }

  const realCwd = safeRealpath(cwd) ?? cwd;
  const octoHome = getOctocodeHome();
  const realOctoHome = safeRealpath(octoHome);
  const pkgRoot = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
  const pkgDocsRoot = safeRealpath(join(pkgRoot, 'docs'));
  const pkgSkillsRoot = safeRealpath(join(pkgRoot, 'skills'));
  const isPkgMarkdownGuide =
    realFile.toLowerCase().endsWith('.md') &&
    Boolean(
      (pkgDocsRoot && isWithinDir(realFile, pkgDocsRoot)) ||
      (pkgSkillsRoot && isWithinDir(realFile, pkgSkillsRoot))
    );
  const allowedRoots = [
    safeRealpath(join(cwd, '.octocode', 'octocode-browser-tools', 'tmp')),
    safeRealpath(join(cwd, '.octocode', 'octocode-browser-tools', 'flows')),
    safeRealpath(join(cwd, '.octocode', 'octocode-browser-tools', 'sessions')),
    realOctoHome
      ? safeRealpath(join(realOctoHome, 'octocode-browser-tools'))
      : null,
    realOctoHome ? safeRealpath(join(realOctoHome, 'browser')) : null,
  ].filter((p): p is string => Boolean(p));

  const inExplicitRoot =
    isPkgMarkdownGuide ||
    allowedRoots.some(root => isWithinDir(realFile, root)) ||
    hasOctocodeCaptureSubpath(realFile);

  if (!inExplicitRoot) {
    let allowedScratch = false;
    if (isInOctocodeTmpTree(realCwd)) {
      allowedScratch = isWithinDir(realFile, realCwd);
    } else {
      const rawTmp =
        process.env.TMPDIR !== undefined ? process.env.TMPDIR : tmpdir();
      const realTmp = rawTmp ? safeRealpath(rawTmp) : null;
      if (
        realTmp &&
        isWithinDir(realFile, realTmp) &&
        dirname(realFile) !== realTmp
      ) {
        allowedScratch = true;
      }
    }
    if (!allowedScratch) {
      throw new Error(
        `Capture file must reside inside an allowed .octocode capture directory: ${fileArg}`
      );
    }
  }

  return { resolved, realFile, stat };
}

function statMetaOf(
  realFile: string,
  stat: ReturnType<typeof statSync>
): Omit<SourceStatDigest, 'version' | 'sha256'> {
  const b = stat as unknown as {
    size: bigint;
    mtimeMs: bigint;
    ctimeMs: bigint;
    mtimeNs: bigint;
    ctimeNs: bigint;
    ino: bigint;
    dev: bigint;
  };
  return {
    file: realFile,
    size: Number(b.size),
    mtimeMs: Number(b.mtimeMs),
    ctimeMs: Number(b.ctimeMs),
    mtimeNs: String(b.mtimeNs),
    ctimeNs: String(b.ctimeNs),
    ino: Number(b.ino),
    dev: Number(b.dev),
  };
}

function statCacheFile(realFile: string): string {
  const key = createHash('sha256').update(realFile).digest('hex');
  return join(packageTmpDir(), 'json-pointer-index', `stat-${key}.json`);
}

function readCachedStatDigest(
  realFile: string,
  meta: Omit<SourceStatDigest, 'version' | 'sha256'>
): string | null {
  try {
    const cachePath = statCacheFile(realFile);
    if (!existsSync(cachePath)) return null;
    const parsed = JSON.parse(
      readFileSync(cachePath, 'utf8')
    ) as Partial<SourceStatDigest>;
    if (
      parsed.version === 1 &&
      parsed.file === realFile &&
      parsed.size === meta.size &&
      parsed.ino === meta.ino &&
      parsed.dev === meta.dev &&
      parsed.mtimeMs === meta.mtimeMs &&
      parsed.ctimeMs === meta.ctimeMs &&
      parsed.mtimeNs === meta.mtimeNs &&
      parsed.ctimeNs === meta.ctimeNs &&
      typeof parsed.sha256 === 'string' &&
      /^[0-9a-f]{64}$/.test(parsed.sha256)
    ) {
      return parsed.sha256;
    }
  } catch {
    // Recompute on corrupt or unreadable cache.
  }
  return null;
}

function writeCachedStatDigest(entry: SourceStatDigest) {
  let tmp = '';
  try {
    const cachePath = statCacheFile(entry.file);
    mkdirSync(dirname(cachePath), { recursive: true, mode: 0o700 });
    tmp = `${cachePath}.${process.pid}.${randomUUID()}.tmp`;
    writeFileSync(tmp, JSON.stringify(entry), { mode: 0o600, flag: 'wx' });
    renameSync(tmp, cachePath);
    tmp = '';
  } catch {
    if (tmp) {
      try {
        rmSync(tmp, { force: true });
      } catch {
        // Ignore best-effort temp cleanup in read-only sandboxes.
      }
    }
  }
}

function fitText(content: string) {
  if (Buffer.byteLength(JSON.stringify(content)) <= 20000) return content;
  let low = 0,
    high = content.length;
  while (low < high) {
    const mid = Math.ceil((low + high) / 2);
    if (Buffer.byteLength(JSON.stringify(content.slice(0, mid))) <= 20000)
      low = mid;
    else high = mid - 1;
  }
  if (
    low &&
    /[\uD800-\uDBFF]/u.test(content[low - 1]) &&
    /[\uDC00-\uDFFF]/u.test(content[low] || '')
  )
    low--;
  return content.slice(0, low);
}

function isMainModule(): boolean {
  const entry = process.argv[1];
  if (!entry) return false;
  try {
    return (
      realpathSync(resolve(entry)) ===
      realpathSync(fileURLToPath(import.meta.url))
    );
  } catch {
    return resolve(entry) === fileURLToPath(import.meta.url);
  }
}

async function runCli() {
  const args = process.argv.slice(2);
  const get = (flag: string) =>
    args.includes(flag) ? args[args.indexOf(flag) + 1] : undefined;

  if (args.includes('--help') || args.includes('-h')) {
    console.log(
      'Usage: artifact-query.mjs --file <capture> [--format text|json|binary] [--pointer /JSON/pointer] [--offset 0] [--length 8000] [--sha256 <digest>]\nLossless bounded pages for any saved source. Whole-file offsets use source bytes; JSON-pointer offsets use UTF-16 units. Pages respect encoding boundaries and a 20000-byte encoded-content budget. Decode each binary page from base64 before joining bytes. Continuations pin the original file digest.'
    );
    process.exit(0);
  }

  validateFlags(args, [
    '--file',
    '--format',
    '--pointer',
    '--offset',
    '--length',
    '--sha256',
  ]);
  const fileArg = get('--file');
  if (!fileArg) throw new Error('--file is required');
  const { resolved: file, realFile, stat } = assertConfinedCaptureFile(fileArg);
  const format = get('--format') ?? 'text',
    pointer = get('--pointer') ?? '';
  const offset = Number(get('--offset') ?? '0'),
    length = Number(get('--length') ?? '8000');
  if (
    !Number.isSafeInteger(offset) ||
    offset < 0 ||
    !Number.isSafeInteger(length) ||
    length < 1 ||
    length > 20000
  )
    throw new Error('Invalid offset or length');
  if (!['text', 'json', 'binary'].includes(format))
    throw new Error('Invalid format');

  const meta = statMetaOf(realFile, stat);
  const cachedSha = !pointer ? readCachedStatDigest(realFile, meta) : null;
  let sourceBytes = meta.size,
    sha256: string,
    raw = Buffer.alloc(0);

  if (cachedSha !== null) {
    sha256 = cachedSha;
    if (!pointer) {
      if (offset > sourceBytes) throw new Error('Offset exceeds source size');
      const fd = openSync(file, 'r');
      try {
        const current = statMetaOf(realFile, fstatSync(fd, { bigint: true }));
        if (
          current.ino !== meta.ino ||
          current.dev !== meta.dev ||
          current.size !== meta.size ||
          current.mtimeNs !== meta.mtimeNs ||
          current.ctimeNs !== meta.ctimeNs
        )
          throw new Error('Capture changed while reading');
        raw = Buffer.alloc(
          Math.min(length + 3, Math.max(0, sourceBytes - offset))
        );
        let done = 0;
        while (done < raw.length) {
          const n = readSync(fd, raw, done, raw.length - done, offset + done);
          if (!n) throw new Error('Capture changed while reading');
          done += n;
        }
      } finally {
        closeSync(fd);
      }
    }
  } else {
    // Hash with bounded memory, including captures too large for readFileSync.
    const fd = openSync(file, 'r'),
      hash = createHash('sha256'),
      block = Buffer.alloc(1024 * 1024);
    try {
      const before = statMetaOf(realFile, fstatSync(fd, { bigint: true }));
      if (before.ino !== meta.ino || before.dev !== meta.dev)
        throw new Error('Capture changed while opening');
      sourceBytes = before.size;
      for (let at = 0; at < sourceBytes;) {
        const n = readSync(
          fd,
          block,
          0,
          Math.min(block.length, sourceBytes - at),
          at
        );
        if (!n) throw new Error('Capture changed while reading');
        hash.update(block.subarray(0, n));
        at += n;
      }
      sha256 = hash.digest('hex');
      if (!pointer) {
        if (offset > sourceBytes) throw new Error('Offset exceeds source size');
        raw = Buffer.alloc(
          Math.min(length + 3, Math.max(0, sourceBytes - offset))
        );
        let done = 0;
        while (done < raw.length) {
          const n = readSync(fd, raw, done, raw.length - done, offset + done);
          if (!n) throw new Error('Capture changed while reading');
          done += n;
        }
      }
      const after = statMetaOf(realFile, fstatSync(fd, { bigint: true }));
      if (
        before.size !== after.size ||
        before.mtimeNs !== after.mtimeNs ||
        before.ctimeNs !== after.ctimeNs
      )
        throw new Error('Capture changed while reading');
      writeCachedStatDigest({ version: 1, ...after, sha256 });
    } finally {
      closeSync(fd);
    }
  }

  if (get('--sha256') && get('--sha256') !== sha256)
    throw new Error('Capture changed; restart from offset 0');
  if (!pointer) {
    let content,
      used = Math.min(length, raw.length);
    if (format === 'binary') {
      used = Math.min(used, 14997);
      content = raw.subarray(0, used).toString('base64');
    } else {
      // Keep UTF-8 sequences on one page. A tiny page still returns one whole code point.
      if (offset + used < sourceBytes && used) {
        let start = used - 1;
        while (start >= 0 && (raw[start] & 0xc0) === 0x80) start--;
        if (start < 0) throw new Error('Offset splits a UTF-8 sequence');
        const lead = raw[start],
          width = lead < 0x80 ? 1 : lead < 0xe0 ? 2 : lead < 0xf0 ? 3 : 4;
        if (start + width > used) {
          if (start) used = start;
          else used = width;
        }
      }
      content = new TextDecoder('utf-8', {
        fatal: true,
        ignoreBOM: true,
      }).decode(raw.subarray(0, used));
      content = fitText(content);
      used = Buffer.byteLength(content);
    }
    const nextOffset = offset + used;
    console.log(
      JSON.stringify({
        file,
        format,
        pointer,
        sha256,
        encoding: format === 'binary' ? 'base64' : 'utf8',
        unit: 'source-byte',
        offset,
        length: used,
        totalUnits: sourceBytes,
        sourceBytes,
        content,
        ...(nextOffset < sourceBytes
          ? {
              next: {
                continue: {
                  command: process.execPath,
                  args: [
                    fileURLToPath(import.meta.url),
                    '--file',
                    file,
                    '--format',
                    format,
                    '--offset',
                    String(nextOffset),
                    '--length',
                    String(length),
                    '--sha256',
                    sha256,
                  ],
                },
              },
            }
          : {}),
      })
    );
    process.exit(0);
  }
  if (format !== 'json') throw new Error('--pointer requires --format json');
  const page = await jsonPointerWindow(file, pointer, sha256, offset, length);
  const content = fitText(page.content),
    nextOffset = offset + content.length;
  const nextArgs = [
    fileURLToPath(import.meta.url),
    '--file',
    file,
    '--format',
    format,
    '--offset',
    String(nextOffset),
    '--length',
    String(length),
    '--sha256',
    sha256,
    ...(pointer ? ['--pointer', pointer] : []),
  ];
  console.log(
    JSON.stringify({
      file,
      format,
      pointer,
      sha256,
      encoding: 'utf8',
      unit: 'utf16-code-unit',
      offset,
      length: content.length,
      totalUnits: page.totalUnits,
      sourceBytes,
      content,
      ...(nextOffset < page.totalUnits
        ? { next: { continue: { command: process.execPath, args: nextArgs } } }
        : {}),
    })
  );
}

if (isMainModule()) {
  runCli().catch(error => {
    console.error(`[ARTIFACT_QUERY] ${errorMessage(error)}`);
    process.exitCode = 1;
  });
}
