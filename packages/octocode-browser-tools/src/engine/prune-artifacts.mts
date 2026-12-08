#!/usr/bin/env node
import { readdirSync, statSync, rmSync, existsSync } from 'node:fs';
import { isAbsolute, join, relative, resolve } from 'node:path';
import { flagArgs, validateFlags } from './cli-flags.mjs';
import { errorMessage } from './error-message.mjs';
import {
  PRUNABLE_CACHE_DIRS,
  RUN_DIR_MAX_AGE_DAYS,
  SESSION_TMP_DIR_RE,
} from './sandbox-staging.mjs';
import { octocodeWorkspace, packageTmpDir } from './engine-io.mjs';

type RunDir = { name: string; path: string; mtimeMs: number };

const argv = process.argv.slice(2);
const { getArg, hasFlag } = flagArgs(argv);

if (hasFlag('--help') || hasFlag('-h')) {
  console.log(
    `[PRUNE] Usage: node prune-artifacts.mjs [--max-age-days ${RUN_DIR_MAX_AGE_DAYS}] [--max-count 50] [--dry-run] [--base <dir>]`
  );
  process.exit(0);
}

validateFlags(
  argv,
  ['--max-age-days', '--max-count', '--base'],
  ['--help', '-h', '--dry-run']
);
const MAX_AGE_DAYS = Number(
  getArg('--max-age-days', String(RUN_DIR_MAX_AGE_DAYS))
);
const MAX_COUNT = Number(getArg('--max-count', '50'));
if (
  !Number.isFinite(MAX_AGE_DAYS) ||
  MAX_AGE_DAYS < 0 ||
  !Number.isInteger(MAX_COUNT) ||
  MAX_COUNT < 0
) {
  console.error(
    '[PRUNE] Age must be nonnegative and count a nonnegative integer'
  );
  process.exit(2);
}
const failures: { path: string; error: string }[] = [];
const DRY_RUN = hasFlag('--dry-run');
const BASE_OVERRIDE = getArg('--base');

const WORKSPACE_OUTPUT_BASE = octocodeWorkspace();
const BASE = BASE_OVERRIDE
  ? resolve(BASE_OVERRIDE)
  : packageTmpDir(WORKSPACE_OUTPUT_BASE);
const baseRelative = relative(WORKSPACE_OUTPUT_BASE, BASE);
if (baseRelative.startsWith('..') || isAbsolute(baseRelative)) {
  console.error(`[PRUNE] --base must stay under ${WORKSPACE_OUTPUT_BASE}`);
  process.exit(2);
}
const TIMESTAMP_RE = /^\d{4}-\d{2}-\d{2}-\d{2}-\d{2}-\d{2}(?:-\d+)?$/;
const PORT_DIR_RE = /^port-\d+$/;

function listDirs(dir: string): RunDir[] {
  if (!existsSync(dir)) return [];
  let entries;
  try {
    entries = readdirSync(dir, { withFileTypes: true });
  } catch {
    return [];
  }
  return entries
    .filter(d => d.isDirectory())
    .flatMap(d => {
      const path = join(dir, d.name);
      const info = statSync(path, { throwIfNoEntry: false });
      return info ? [{ name: d.name, path, mtimeMs: info.mtimeMs }] : [];
    });
}

// Remove anything past max age, then trim survivors down to max count (newest first).
function prune(dirs: RunDir[], label: string) {
  const maxAgeMs = MAX_AGE_DAYS * 24 * 60 * 60 * 1000;
  const now = Date.now();
  const expired = dirs.filter(d => now - d.mtimeMs > maxAgeMs);
  const fresh = dirs
    .filter(d => now - d.mtimeMs <= maxAgeMs)
    .sort((a, b) => b.mtimeMs - a.mtimeMs);
  const overCap = fresh.slice(MAX_COUNT);
  const toRemove = [...expired, ...overCap];

  const removed: string[] = [];
  for (const d of toRemove) {
    try {
      if (!DRY_RUN) rmSync(d.path, { recursive: true, force: true });
      removed.push(d.path);
    } catch (error) {
      failures.push({ path: d.path, error: errorMessage(error) });
    }
  }
  console.error(
    `[PRUNE] ${label}: ${dirs.length} found, ${removed.length} ${DRY_RUN ? 'would remove' : 'removed'}, ${dirs.length - removed.length} kept`
  );
  return removed;
}

const directRunDirs = listDirs(BASE).filter(d => TIMESTAMP_RE.test(d.name));
const sessionContainers = listDirs(join(BASE, 'sessions')).filter(d =>
  SESSION_TMP_DIR_RE.test(d.name)
);
const sessionRunDirs = sessionContainers.flatMap(sessionDir =>
  listDirs(sessionDir.path).filter(d => TIMESTAMP_RE.test(d.name))
);
const runDirs = [...directRunDirs, ...sessionRunDirs];
const removedRuns = prune(runDirs, 'run directories');

function listEntries(dir: string): RunDir[] {
  if (!existsSync(dir)) return [];
  let entries;
  try {
    entries = readdirSync(dir, { withFileTypes: true });
  } catch {
    return [];
  }
  return entries.flatMap(d => {
    const path = join(dir, d.name);
    const info = statSync(path, { throwIfNoEntry: false });
    return info ? [{ name: d.name, path, mtimeMs: info.mtimeMs }] : [];
  });
}

const sessionAuxEntries = sessionContainers.flatMap(sessionDir =>
  ['screencasts', 'logpoints', 'scratch'].flatMap(sub =>
    listEntries(join(sessionDir.path, sub))
  )
);
const removedSessionAux = prune(sessionAuxEntries, 'session aux entries');

if (!DRY_RUN) {
  const maxAgeMs = MAX_AGE_DAYS * 24 * 60 * 60 * 1000;
  const now = Date.now();
  for (const sessionDir of sessionContainers) {
    for (const sub of ['screencasts', 'logpoints', 'scratch']) {
      const subPath = join(sessionDir.path, sub);
      try {
        if (existsSync(subPath) && listEntries(subPath).length === 0) {
          rmSync(subPath, { recursive: true, force: true });
        }
      } catch {
        // Best effort on empty session aux folders.
      }
    }
    try {
      if (
        now - sessionDir.mtimeMs > maxAgeMs &&
        listEntries(sessionDir.path).length === 0
      ) {
        rmSync(sessionDir.path, { recursive: true, force: true });
      }
    } catch {
      // Best effort on empty session containers.
    }
  }
}

const sessionMetaBase = join(BASE, 'session-meta');
const metaDirs = listDirs(sessionMetaBase).filter(d =>
  PORT_DIR_RE.test(d.name)
);
const removedMeta = prune(metaDirs, 'session-meta directories');

const cacheEntries = PRUNABLE_CACHE_DIRS.flatMap(sub =>
  listEntries(join(BASE, sub))
);
const removedCache = prune(cacheEntries, 'cache entries');

console.log(
  JSON.stringify(
    {
      status: failures.length ? 'PRUNE_PARTIAL' : 'PRUNE_COMPLETE',
      failures,
      dryRun: DRY_RUN,
      maxAgeDays: MAX_AGE_DAYS,
      maxCount: MAX_COUNT,
      base: BASE,
      runDirs: {
        found: runDirs.length,
        removed: removedRuns.length,
        paths: removedRuns,
      },
      sessionAuxEntries: {
        found: sessionAuxEntries.length,
        removed: removedSessionAux.length,
        paths: removedSessionAux,
      },
      sessionMetaDirs: {
        found: metaDirs.length,
        removed: removedMeta.length,
        paths: removedMeta,
      },
      cacheDirs: {
        found: cacheEntries.length,
        removed: removedCache.length,
        paths: removedCache,
      },
    },
    null,
    2
  )
);

if (failures.length) process.exitCode = 1;
