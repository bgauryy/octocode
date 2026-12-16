// Sandbox bookkeeping that outlives one call: content-addressed helper staging and old run-folder pruning.
import { createHash } from 'crypto';
import {
  copyFileSync,
  existsSync,
  readdirSync,
  readFileSync,
  renameSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'fs';
import { join } from 'path';

/** Run folders older than this many days are removed when a new sandbox run folder is created. */
export const RUN_DIR_MAX_AGE_DAYS = 3;
/** Same name shape the sandbox gives a run folder and `prune` matches. */
export const RUN_DIR_RE = /^\d{4}-\d{2}-\d{2}-\d{2}-\d{2}-\d{2}(?:-\d+)?$/;
/** Per-session folder shape under `tmp/sessions/`. */
export const SESSION_TMP_DIR_RE = /^(?:s-\d+-[0-9a-f]{8}|port-\d+)$/;
/** Names the stamp of the helper set staged in a helpers folder. */
export const STAMP_FILE = '.stage-hash';

/** Hash of the names and bytes of every helper that exists in `sourceDir`. */
export function helperSetHash(sourceDir: string, names: string[]) {
  const hash = createHash('sha256');
  for (const name of [...names].sort()) {
    const src = join(sourceDir, name);
    if (!existsSync(src)) continue;
    hash.update(`${name}\0`).update(readFileSync(src)).update('\0');
  }
  return hash.digest('hex');
}

/**
 * Stages helpers into `targetDir` once per content hash. Returns the files copied (zero when the folder
 * already holds this exact set). Files land by rename so a concurrent run never reads a half-written one;
 * the stamp is written last, so a folder without a valid stamp is simply restaged.
 */
export function stageHelpers(
  sourceDir: string,
  targetDir: string,
  names: string[],
  warn: (message: string) => void = () => {}
) {
  const hash = helperSetHash(sourceDir, names);
  const stampPath = join(targetDir, STAMP_FILE);
  const present = names.filter(name => existsSync(join(sourceDir, name)));
  try {
    if (
      readFileSync(stampPath, 'utf8') === hash &&
      present.every(name => existsSync(join(targetDir, name)))
    )
      return 0;
  } catch {
    // No usable stamp: stage below.
  }
  // Another package version may share this folder: drop the old stamp so its check cannot match mid-copy.
  rmSync(stampPath, { force: true });
  let copied = 0;
  for (const name of present) {
    const dst = join(targetDir, name);
    const part = `${dst}.${process.pid}.part`;
    try {
      copyFileSync(join(sourceDir, name), part);
      renameSync(part, dst);
      copied++;
    } catch (error) {
      rmSync(part, { force: true });
      warn(
        `could not copy ${name}: ${error instanceof Error ? error.message : String(error)}`
      );
    }
  }
  if (copied === present.length) {
    try {
      writeFileSync(stampPath, hash, { mode: 0o600 });
    } catch {
      // Without a stamp the next call restages; staging itself succeeded.
    }
  }
  return copied;
}

/** Ephemeral cache directories under `packageTmpDir()` pruned by age/count. */
export const PRUNABLE_CACHE_DIRS = [
  'adapter',
  'api-responses',
  'evidence-index',
  'flow-catalog',
  'json-pointer-index',
  'protocol',
  'protocol-cache',
  'proxy-captures',
  'plans',
  'redacted-har',
] as const;

/** A folder's last activity: nested writes do not bump its own mtime, so take its direct entries too. */
function newestMtimeMs(path: string): number | null {
  const rootStat = statSync(path, { throwIfNoEntry: false });
  if (!rootStat) return null;
  let newest = rootStat.mtimeMs;
  let entries: string[];
  try {
    entries = readdirSync(path);
  } catch {
    return newest;
  }
  for (const entry of entries) {
    try {
      const entryStat = statSync(join(path, entry), { throwIfNoEntry: false });
      if (entryStat) newest = Math.max(newest, entryStat.mtimeMs);
    } catch {
      // An entry that vanished mid-scan does not age the folder.
    }
  }
  return newest;
}

/**
 * Removes run folders and expired cache entries (`adapter`, `evidence-index`, `json-pointer-index`,
 * `protocol-cache`, `proxy-captures`, `plans`) under `runsDir` last touched more than `maxAgeMs`
 * before `nowMs`, except `keep`.
 * Session metadata, staged helpers, and scratch root folders stay intact.
 */
export function pruneOldRunDirs(
  runsDir: string,
  nowMs: number,
  keep: string,
  maxAgeMs = RUN_DIR_MAX_AGE_DAYS * 24 * 60 * 60 * 1000
) {
  const removed: string[] = [];
  let entries: string[];
  try {
    entries = readdirSync(runsDir);
  } catch {
    return removed;
  }
  for (const name of entries) {
    const path = join(runsDir, name);
    if (path === keep || !RUN_DIR_RE.test(name)) continue;
    try {
      const touched = newestMtimeMs(path);
      if (touched === null || nowMs - touched <= maxAgeMs) continue;
      rmSync(path, { recursive: true, force: true });
      removed.push(path);
    } catch {
      // Best effort: `prune` reports failures; a call never fails over old folders.
    }
  }
  const sessionsBase = join(runsDir, 'sessions');
  let sessionNames: string[] = [];
  try {
    sessionNames = readdirSync(sessionsBase);
  } catch {
    sessionNames = [];
  }
  for (const sessionName of sessionNames) {
    if (!SESSION_TMP_DIR_RE.test(sessionName)) continue;
    const sessionPath = join(sessionsBase, sessionName);
    if (keep === sessionPath || keep.startsWith(`${sessionPath}/`)) continue;
    const sessionTouchedBefore = newestMtimeMs(sessionPath);
    let children: string[] = [];
    try {
      children = readdirSync(sessionPath);
    } catch {
      continue;
    }
    for (const child of children) {
      const childPath = join(sessionPath, child);
      if (childPath === keep) continue;
      if (RUN_DIR_RE.test(child)) {
        try {
          const touched = newestMtimeMs(childPath);
          if (touched === null || nowMs - touched <= maxAgeMs) continue;
          rmSync(childPath, { recursive: true, force: true });
          removed.push(childPath);
        } catch {
          // Best effort.
        }
        continue;
      }
      if (
        child === 'screencasts' ||
        child === 'logpoints' ||
        child === 'scratch'
      ) {
        let subEntries: string[] = [];
        try {
          subEntries = readdirSync(childPath);
        } catch {
          continue;
        }
        for (const sub of subEntries) {
          const subPath = join(childPath, sub);
          if (subPath === keep) continue;
          try {
            const info = statSync(subPath, { throwIfNoEntry: false });
            if (!info) continue;
            const touched = info.isDirectory()
              ? (newestMtimeMs(subPath) ?? info.mtimeMs)
              : info.mtimeMs;
            if (nowMs - touched <= maxAgeMs) continue;
            rmSync(subPath, { recursive: true, force: true });
            removed.push(subPath);
          } catch {
            // Best effort.
          }
        }
        try {
          if (readdirSync(childPath).length === 0)
            rmSync(childPath, { recursive: true, force: true });
        } catch {
          // Best effort.
        }
      }
    }
    try {
      if (
        sessionTouchedBefore !== null &&
        nowMs - sessionTouchedBefore > maxAgeMs &&
        readdirSync(sessionPath).length === 0
      ) {
        rmSync(sessionPath, { recursive: true, force: true });
      }
    } catch {
      // Best effort.
    }
  }
  for (const cacheName of PRUNABLE_CACHE_DIRS) {
    const cacheDir = join(runsDir, cacheName);
    let children: string[];
    try {
      children = readdirSync(cacheDir);
    } catch {
      continue;
    }
    for (const child of children) {
      const childPath = join(cacheDir, child);
      if (childPath === keep) continue;
      try {
        const info = statSync(childPath, { throwIfNoEntry: false });
        if (!info) continue;
        const touched = info.isDirectory()
          ? (newestMtimeMs(childPath) ?? info.mtimeMs)
          : info.mtimeMs;
        if (nowMs - touched <= maxAgeMs) continue;
        rmSync(childPath, { recursive: true, force: true });
        removed.push(childPath);
      } catch {
        // Best effort on ephemeral cache entries.
      }
    }
  }
  return removed;
}
