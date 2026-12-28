import { trace } from './trace.ts';
import { getOctocodeHome } from '@octocodeai/config';
import { createHash, randomUUID } from 'node:crypto';
import { createReadStream } from 'node:fs';
import {
  chmod,
  link,
  lstat,
  mkdir,
  mkdtemp,
  open,
  readdir,
  readFile,
  realpath,
  rename,
  rm,
  stat,
  utimes,
  writeFile,
} from 'node:fs/promises';
import { basename, dirname, extname, join } from 'node:path';

const COPY_HIGH_WATER_MARK = 1024 * 1024;
const SHA256_HEX = /^[0-9a-f]{64}$/;

interface FileIdentity {
  dev: bigint;
  ino: bigint;
  size: bigint;
  mtimeMs: bigint;
  mtimeNs: bigint;
  ctimeNs: bigint;
}

const sameFile = (before: FileIdentity, after: FileIdentity) =>
  after.dev === before.dev &&
  after.ino === before.ino &&
  after.size === before.size &&
  after.mtimeMs === before.mtimeMs &&
  after.mtimeNs === before.mtimeNs;

const sameIdentity = (before: FileIdentity, after: FileIdentity) =>
  sameFile(before, after) && after.ctimeNs === before.ctimeNs;

const imageIdentity = (id: FileIdentity) =>
  `${id.dev}-${id.ino}-${id.size}-${id.mtimeNs}-${id.ctimeNs}`;

const stampPath = (cache: string, id: FileIdentity) =>
  join(cache, 'digests', imageIdentity(id));

async function readStamp(stamp: string): Promise<string | null> {
  const known = await readFile(stamp, 'utf8').catch(() => null);
  return known && SHA256_HEX.test(known) ? known : null;
}

async function writeStamp(cache: string, stamp: string, key: string) {
  await mkdir(cache, { recursive: true, mode: 0o700 });
  await mkdir(join(cache, 'digests'), { recursive: true, mode: 0o700 });
  await replaceStamp(stamp, key);
}

async function replaceStamp(stamp: string, key: string) {
  const temporary = `${stamp}.${process.pid}.${randomUUID()}.tmp`;
  try {
    await writeFile(temporary, key);
    await rename(temporary, stamp);
  } catch (error) {
    await rm(temporary, { force: true }).catch(() => undefined);
    throw error;
  }
}

async function assertPrivateCache(cache: string, create: boolean) {
  if (create) await mkdir(cache, { recursive: true, mode: 0o700 });
  let dir;
  try {
    dir = await lstat(cache);
  } catch (error) {
    if (!create && isCode(error, 'ENOENT')) return false;
    throw error;
  }
  if (
    !dir.isDirectory() ||
    (process.getuid && (dir.uid !== process.getuid() || dir.mode & 0o077))
  ) {
    throw new Error(
      `The graph executable cache must be a private directory: ${cache}`
    );
  }
  return true;
}

async function digest(file: string) {
  const start = performance.now();
  let total = 0;
  const hash = createHash('sha256');
  for await (const bytes of createReadStream(file, {
    highWaterMark: COPY_HIGH_WATER_MARK,
  })) {
    total += bytes.length;
    hash.update(bytes);
  }
  trace('digest', start, { bytes: total });
  return hash.digest('hex');
}

// Stream-copies `source` to a fresh private file `dest` while computing its SHA-256 inline in one pass.
// Because the exact bytes written to `dest` are hashed on the fly, no second read pass over `dest` is needed.
async function copyAndDigest(source: string, dest: string): Promise<string> {
  const start = performance.now();
  let total = 0;
  const hash = createHash('sha256');
  const out = await open(dest, 'wx', 0o600);
  try {
    for await (const chunk of createReadStream(source, {
      highWaterMark: COPY_HIGH_WATER_MARK,
    })) {
      const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk);
      hash.update(buf);
      total += buf.length;
      let offset = 0;
      while (offset < buf.length) {
        const { bytesWritten } = await out.write(
          buf,
          offset,
          buf.length - offset
        );
        offset += bytesWritten;
      }
    }
  } finally {
    await out.close();
  }
  trace('copyDigest', start, { bytes: total });
  return hash.digest('hex');
}

// The source's digest, hashed once per file identity. Device, inode, size and both times name one content: a
// rebuild or reinstall writes a new inode or new times, and the change time follows any edit and cannot be set
// back. Re-stats the canonical file after hashing and retries once if the binary was being overwritten mid-read.
export async function executableDigest(
  source: string,
  cache = join(getOctocodeHome(), 'cache', 'pinned-cli'),
  options: { onRetry?: () => void } = {}
) {
  const cacheExists = await assertPrivateCache(cache, false);
  for (let attempt = 0; attempt < 2; attempt++) {
    const start = performance.now();
    const real = await realpath(source);
    const before = await stat(real, { bigint: true });
    const stamp = stampPath(cache, before);
    const known = cacheExists ? await readStamp(stamp) : null;
    trace('identity', start, { hit: !!known });
    if (known) return known;
    const key = await digest(real);
    const after = await stat(real, { bigint: true });
    if (!sameIdentity(before, after)) {
      if (attempt === 0) {
        options.onRetry?.();
        continue;
      }
      throw new Error(
        'The Octocode executable changed while it was being pinned. Rerun the build.'
      );
    }
    // Digest stamp persistence is an optimization; a read-only cache directory must not break direct execution.
    await writeStamp(cache, stamp, key).catch(() => undefined);
    return key;
  }
  throw new Error(
    'The Octocode executable changed while it was being pinned. Rerun the build.'
  );
}

// A filesystem error with this code (ENOENT, EEXIST); any other thrown value is not one.
const isCode = (error: unknown, code: string) =>
  error instanceof Error && 'code' in error && error.code === code;

/**
 * How long an image nobody uses stays in the cache. Removing one costs the next run that wants it one copy and hash
 * of the executable (about a second for 250 MB); keeping one costs its whole size on disk, and every engine build or
 * upgrade adds one (38 images, 9.3 GB, had piled up). A day keeps the images a user switches between within a day,
 * such as an installed release and a fresh build; an older one is recreated on demand. Age never removes the image
 * being returned or one a live process pinned, so no run loses its executable to pruning.
 */
export const IMAGE_RETENTION_MS = 24 * 60 * 60 * 1000;

const IMAGE = /^[0-9a-f]{64}(?:\.[A-Za-z0-9]+)?$/;

type CacheClock = {
  /** The current time, in milliseconds since the epoch. */
  now?: number;
  /** Whether a process is running. */
  alive?: (pid: number) => boolean;
};

const processAlive = (pid: number) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return isCode(error, 'EPERM');
  }
};

// Removal is housekeeping: an entry that cannot be removed now stays for the next prune.
const discard = (path: string) =>
  rm(path, { recursive: true, force: true }).catch(() => undefined);

const modified = (path: string) =>
  stat(path).then(
    s => s.mtimeMs,
    () => null
  );

// This process uses an image: used/<image>/<pid>, whose modification time is the last use. A use is recorded before
// the image is checked, so a concurrent prune sees it.
async function recordUse(cache: string, name: string, now: number) {
  const dir = join(cache, 'used', name);
  await mkdir(dir, { recursive: true, mode: 0o700 });
  const record = join(dir, String(process.pid));
  await writeFile(record, '');
  await utimes(record, now / 1000, now / 1000);
}

// An image's recorded uses: whether a live process recorded one, and the last use. Records of exited processes
// past the retention period are dropped on the way.
async function uses(
  cache: string,
  name: string,
  now: number,
  alive: (pid: number) => boolean
) {
  const dir = join(cache, 'used', name);
  let last: number | null = null;
  for (const record of await readdir(dir).catch(() => [] as string[])) {
    if (record === '.verified') continue;
    const pid = Number(record);
    if (Number.isInteger(pid) && pid > 0 && alive(pid))
      return { live: true, last };
    const time = await modified(join(dir, record));
    if (time === null) continue;
    if (now - time > IMAGE_RETENTION_MS) await discard(join(dir, record));
    last = Math.max(last ?? time, time);
  }
  return { live: false, last };
}

async function pruneImagesInternal(
  cache: string,
  keep: string,
  { now = Date.now(), alive = processAlive }: CacheClock = {},
  activeStaging?: string
) {
  const start = performance.now();
  const old = (time: number | null) =>
    time !== null && now - time > IMAGE_RETENTION_MS;
  const images = new Set<string>();
  const removed = new Set<string>();
  for (const name of await readdir(cache)) {
    const path = join(cache, name);
    if (IMAGE.test(name)) {
      const use = path === keep ? null : await uses(cache, name, now, alive);
      // Without a use record (written before records existed), the image's own time is its last use.
      if (!use || use.live || !old(use.last ?? (await modified(path)))) {
        images.add(name);
        continue;
      }
      await discard(path);
      await discard(join(cache, 'used', name));
      removed.add(name.slice(0, 64));
    } else if (name.startsWith('copy-')) {
      if (activeStaging && path === activeStaging) continue;
      const owner = /^copy-(\d+)-/.exec(name)?.[1];
      if (owner ? !alive(Number(owner)) : old(await modified(path)))
        await discard(path);
    }
  }
  const kept = new Set([...images].map(name => name.slice(0, 64)));
  const digests = join(cache, 'digests');
  for (const name of await readdir(digests).catch(() => [] as string[])) {
    const path = join(digests, name);
    const key = await readFile(path, 'utf8').catch(() => '');
    if (removed.has(key) || (!kept.has(key) && old(await modified(path))))
      await discard(path);
  }
  const used = join(cache, 'used');
  for (const name of await readdir(used).catch(() => [] as string[])) {
    if (images.has(name)) continue;
    const use = await uses(cache, name, now, alive);
    if (!use.live && (use.last === null || old(use.last)))
      await discard(join(used, name));
  }
  trace('prune', start);
}

/**
 * Removes from `cache` every image except `keep` that no live process uses and nobody used within the retention
 * period, with its use records and digest stamps; staging copies whose process exited (or, for unnamed ones, older
 * than the retention period); and stamps and records of images no longer present once they are that old.
 */
export async function pruneImages(
  cache: string,
  keep: string,
  clock: CacheClock = {}
) {
  await pruneImagesInternal(cache, keep, clock);
}

// An image can be replaced with another read-only file of the same size.
// Remember the identity of the verified bytes beside this image's leases.
// Old caches and changed identities require a full check before execution.
const verifiedPath = (image: string) =>
  join(dirname(image), 'used', basename(image), '.verified');

async function rememberImage(image: string, id: FileIdentity) {
  await replaceStamp(verifiedPath(image), imageIdentity(id)).catch(
    () => undefined
  );
}

async function checkExistingImage(
  image: string,
  expectedSize: bigint
): Promise<'valid' | 'missing' | 'size-mismatch'> {
  try {
    const found = await lstat(image, { bigint: true });
    if (!found.isFile() || found.mode & 0o222n)
      throw new Error(`Invalid frozen executable: ${image}`);
    if (found.size !== expectedSize) return 'size-mismatch';
    const verified = await readFile(verifiedPath(image), 'utf8').catch(
      () => null
    );
    if (verified !== imageIdentity(found)) {
      if ((await digest(image)) !== basename(image).slice(0, 64))
        throw new Error(`Invalid frozen executable: ${image}`);
      await rememberImage(image, found);
    }
    return 'valid';
  } catch (error) {
    if (isCode(error, 'ENOENT')) return 'missing';
    throw error;
  }
}

async function publishImage(copy: string, image: string, size: bigint) {
  const start = performance.now();
  await chmod(copy, 0o500);
  const original = await lstat(copy, { bigint: true });
  try {
    await link(copy, image);
  } catch (error) {
    if (!isCode(error, 'EEXIST')) throw error;
    return (await checkExistingImage(image, size)) === 'valid';
  }
  // Dropping the staging link updates ctime. Stamp only the final identity
  // of the same immutable file whose bytes were hashed during the copy.
  await rm(copy);
  const published = await lstat(image, { bigint: true });
  if (
    !sameFile(original, published) ||
    published.size !== size ||
    published.mode & 0o222n
  )
    throw new Error(`Invalid frozen executable: ${image}`);
  await rememberImage(image, published);
  trace('publish', start);
  return true;
}

// An immutable image per binary content keeps the native server warm between runs.
// Publish with a hard link from a private copy, so concurrent builders never replace a live image.
// Each call records this process's use of the image it returns and prunes the images nobody uses.
export async function freezeExecutable(
  source: string,
  cache = join(getOctocodeHome(), 'cache', 'pinned-cli'),
  clock: CacheClock = {}
) {
  await assertPrivateCache(cache, true);
  for (let attempt = 0; attempt < 2; attempt++) {
    const start = performance.now();
    const real = await realpath(source);
    const before = await stat(real, { bigint: true });
    const stamp = stampPath(cache, before);
    const known = await readStamp(stamp);
    trace('identity', start, { hit: !!known });
    if (known) {
      const image = join(cache, known + extname(source));
      await recordUse(cache, basename(image), clock.now ?? Date.now());
      // Pruning before publishing frees the space a new copy needs.
      await pruneImagesInternal(cache, image, clock);
      const status = await checkExistingImage(image, before.size);
      if (status === 'valid') return image;
      if (status === 'size-mismatch') {
        if (attempt === 0) continue;
        throw new Error(`Invalid frozen executable: ${image}`);
      }
      // Stamp hit but the image was absent: stream-copy and hash in a single pass to recreate it.
      const staging = await mkdtemp(join(cache, `copy-${process.pid}-`));
      const copy = join(staging, 'image');
      try {
        const copiedKey = await copyAndDigest(real, copy);
        if (copiedKey !== known) {
          if (attempt === 0) continue;
          throw new Error(
            'The Octocode executable changed while it was being pinned. Rerun the build.'
          );
        }
        if (await publishImage(copy, image, before.size)) return image;
        if (attempt === 0) continue;
        throw new Error(`Invalid frozen executable: ${image}`);
      } finally {
        await rm(staging, { recursive: true, force: true });
      }
    }
    // Stamp miss (cold cache or rebuilt executable): stream-copy + SHA-256 inline in one single pass
    // (1 MiB chunks) instead of hashing source, copying, and re-hashing the copy.
    const staging = await mkdtemp(join(cache, `copy-${process.pid}-`));
    const copy = join(staging, 'image');
    try {
      const key = await copyAndDigest(real, copy);
      const after = await stat(real, { bigint: true });
      if (!sameIdentity(before, after)) {
        if (attempt === 0) continue;
        throw new Error(
          'The Octocode executable changed while it was being pinned. Rerun the build.'
        );
      }
      // Stamp persistence is advisory; concurrent rename contention on Windows must not fail pinning.
      await writeStamp(cache, stamp, key).catch(() => undefined);
      const image = join(cache, key + extname(source));
      await recordUse(cache, basename(image), clock.now ?? Date.now());
      await pruneImagesInternal(cache, image, clock, staging);
      const status = await checkExistingImage(image, before.size);
      if (status === 'valid') return image;
      if (status === 'size-mismatch') {
        if (attempt === 0) continue;
        throw new Error(`Invalid frozen executable: ${image}`);
      }
      if (await publishImage(copy, image, before.size)) return image;
      if (attempt === 0) continue;
      throw new Error(`Invalid frozen executable: ${image}`);
    } finally {
      await rm(staging, { recursive: true, force: true });
    }
  }
  throw new Error(
    'The Octocode executable changed while it was being pinned. Rerun the build.'
  );
}
