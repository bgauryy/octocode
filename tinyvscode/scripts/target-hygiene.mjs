#!/usr/bin/env node
// Keeps tinyvscode/target from growing without bound (it reached 123 GB). Stable Cargo has no target GC, and
// every package/feature/profile selection leaves its own `<name>-<hash>` copy of the workspace crates in
// deps/, .fingerprint/ and build/. This workspace has no build wrapper that records which units a run used
// (packages/octocode-native has one), so staleness is judged by age and by count per crate name:
//
//   prune: in each profile dir, delete `incremental/`; for each crate name keep the KEEP_HASHES newest hashes
//          and delete older ones past --days (default 7); delete whole profile dirs (cross targets, release,
//          doc, flycheck*) whose newest unit is older than --days. A deleted unit only costs a rebuild.
//   size:  print target/ size per top-level dir; exit 1 when over --max-gb (default 20), for a guard.
//
//   node scripts/target-hygiene.mjs prune [--dry-run] [--days N] [--max-gb N]
//   node scripts/target-hygiene.mjs size [--max-gb N]
//
// Prune refuses while a cargo/rustc process is alive. Nothing outside target/ is touched.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

export const KEEP_DAYS = 7;
export const MAX_GB = 20;
/** Hashes kept per crate name: lib, test and bin variants of one selection, plus one spare selection. */
export const KEEP_HASHES = 4;
const DAY_MS = 24 * 60 * 60 * 1000;
const GIB = 1024 ** 3;
const UNIT_DIRS = ['deps', '.fingerprint', 'build'];
const STEM = /^(.+?)-([0-9a-f]{16})(?=\.|$)/;
const CARGO_PROCESS = /^(?:cargo|rustc|rustdoc|clippy-driver|cargo-.+)$/;
const TARGET = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'target');

export function diskBytes(file) {
  let stat;
  try {
    stat = fs.lstatSync(file);
  } catch {
    return 0;
  }
  let bytes = stat.blocks === undefined ? stat.size : stat.blocks * 512;
  if (stat.isDirectory()) for (const name of fs.readdirSync(file)) bytes += diskBytes(path.join(file, name));
  return bytes;
}

export function formatBytes(bytes) {
  const units = ['B', 'KiB', 'MiB', 'GiB', 'TiB'];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${unit ? value.toFixed(1) : value} ${units[unit]}`;
}

/** Profile dirs under target/: `debug`, `release`, `<triple>/debug|release`: any dir holding a `deps/`. */
export function profileDirs(targetRoot) {
  const found = [];
  const visit = (dir, depth) => {
    if (fs.existsSync(path.join(dir, 'deps'))) found.push(dir);
    if (depth === 0) return;
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      if (entry.isDirectory() && !entry.name.startsWith('.') && !UNIT_DIRS.includes(entry.name) && entry.name !== 'incremental') {
        visit(path.join(dir, entry.name), depth - 1);
      }
    }
  };
  try {
    visit(targetRoot, 2);
  } catch {
    // no target dir yet
  }
  return found;
}

function mtime(file) {
  try {
    return fs.lstatSync(file).mtimeMs;
  } catch {
    return 0;
  }
}

/** The newest unit mtime in a profile dir (shallow: deps/ entries and the dir itself). */
export function newestUse(profileDir) {
  let newest = 0; // not the dir's own mtime: it changes whenever a file is added or removed, not when a unit is used
  for (const name of fs.existsSync(path.join(profileDir, 'deps')) ? fs.readdirSync(path.join(profileDir, 'deps')) : []) {
    newest = Math.max(newest, mtime(path.join(profileDir, 'deps', name)));
  }
  return newest;
}

/**
 * What prune would delete: [{ file, why }]. Pure over the filesystem state and `now`.
 */
export function plan(targetRoot, { now = Date.now(), days = KEEP_DAYS } = {}) {
  const cutoff = now - days * DAY_MS;
  const out = [];
  const dirs = profileDirs(targetRoot);
  for (const dir of dirs) {
    if (newestUse(dir) < cutoff) {
      out.push({ file: dir, why: `unused for ${days}+ days` });
      continue;
    }
    if (fs.existsSync(path.join(dir, 'incremental'))) out.push({ file: path.join(dir, 'incremental'), why: 'incremental cache (builds are non-incremental)' });
    for (const sub of UNIT_DIRS) {
      const unitDir = path.join(dir, sub);
      let names;
      try {
        names = fs.readdirSync(unitDir);
      } catch {
        continue;
      }
      const hashes = new Map(); // crate name → Map(hash → { newest, files })
      for (const name of names) {
        const match = STEM.exec(name);
        if (!match) continue;
        const [, crate, hash] = match;
        if (!hashes.has(crate)) hashes.set(crate, new Map());
        const group = hashes.get(crate);
        const entry = group.get(hash) ?? { newest: 0, files: [] };
        entry.newest = Math.max(entry.newest, mtime(path.join(unitDir, name)));
        entry.files.push(path.join(unitDir, name));
        group.set(hash, entry);
      }
      for (const [crate, group] of hashes) {
        const ordered = [...group.values()].sort((a, b) => b.newest - a.newest);
        for (const entry of ordered.slice(KEEP_HASHES)) {
          if (entry.newest >= cutoff) continue;
          for (const file of entry.files) out.push({ file, why: `old build of ${crate} (beyond the ${KEEP_HASHES} newest)` });
        }
      }
    }
  }
  // A removed profile dir swallows entries inside it.
  const whole = out.filter(item => item.why.startsWith('unused')).map(item => item.file);
  return out.filter(item => item.why.startsWith('unused') || !whole.some(dir => item.file.startsWith(dir + path.sep)));
}

export function cargoProcesses(psOutput) {
  const found = [];
  for (const line of psOutput.split('\n')) {
    const match = /^\s*(\d+)\s+(.+?)\s*$/.exec(line);
    if (match && CARGO_PROCESS.test(path.basename(match[2]))) found.push({ pid: Number(match[1]), name: path.basename(match[2]) });
  }
  return found;
}

function liveCargoProcesses() {
  const ps = spawnSync('ps', ['-axo', 'pid=,comm='], { encoding: 'utf8', maxBuffer: 2 ** 28 });
  if (ps.error || ps.status !== 0) throw new Error(`cannot list processes: ${ps.error?.message ?? ps.stderr}`);
  return cargoProcesses(ps.stdout);
}

export function prune({ targetRoot = TARGET, now = Date.now(), days = KEEP_DAYS, dryRun = false, processes = liveCargoProcesses } = {}) {
  const live = processes();
  if (live.length) return { refused: live };
  const items = plan(targetRoot, { now, days });
  let bytes = 0;
  for (const { file } of items) {
    bytes += diskBytes(file);
    if (!dryRun) fs.rmSync(file, { recursive: true, force: true });
  }
  return { items, bytes };
}

export function sizeReport(targetRoot = TARGET) {
  let names = [];
  try {
    names = fs.readdirSync(targetRoot);
  } catch {
    // no target dir
  }
  const rows = names.map(name => ({ name, bytes: diskBytes(path.join(targetRoot, name)) })).sort((a, b) => b.bytes - a.bytes);
  return { rows, total: rows.reduce((sum, row) => sum + row.bytes, 0) };
}

function main(argv) {
  let parsed;
  try {
    parsed = parseArgs({ args: argv, allowPositionals: true, options: { 'dry-run': { type: 'boolean', default: false }, days: { type: 'string' }, 'max-gb': { type: 'string' } } });
  } catch (error) {
    parsed = { error };
  }
  const days = parsed.values?.days === undefined ? KEEP_DAYS : Number(parsed.values.days);
  const maxGb = parsed.values?.['max-gb'] === undefined ? MAX_GB : Number(parsed.values['max-gb']);
  const [command] = parsed.positionals ?? [];
  if (parsed.error || !['prune', 'size'].includes(command) || !(days > 0) || !(maxGb > 0)) {
    console.error(`${parsed.error ? `${parsed.error.message}\n` : ''}Usage: target-hygiene.mjs prune [--dry-run] [--days N] [--max-gb N] | size [--max-gb N]`);
    return 2;
  }
  const report = () => {
    const { rows, total } = sizeReport();
    for (const row of rows.filter(r => r.bytes >= 50 * 1024 ** 2)) console.log(`  ${formatBytes(row.bytes).padStart(10)}  target/${row.name}`);
    console.log(`target/: ${formatBytes(total)} (limit ${maxGb} GiB)`);
    return total;
  };
  if (command === 'size') return report() > maxGb * GIB ? 1 : 0;
  const result = prune({ dryRun: parsed.values['dry-run'], days });
  if (result.refused) {
    console.error(`prune:tiny: refused, cargo-family processes are running: ${result.refused.map(p => `${p.pid} ${p.name}`).join(', ')}`);
    return 1;
  }
  const verb = parsed.values['dry-run'] ? 'would remove' : 'removed';
  const rel = file => path.relative(process.cwd(), file) || '.';
  for (const { file, why } of result.items.slice(0, 40)) console.log(`${verb} ${rel(file)} (${why})`);
  if (result.items.length > 40) console.log(`... and ${result.items.length - 40} more`);
  console.log(`prune:tiny: ${verb} ${result.items.length} entries, ${formatBytes(result.bytes)}`);
  const total = report();
  if (total > maxGb * GIB) console.log(`prune:tiny: target/ is still over ${maxGb} GiB; lower --days or delete target/ with no cargo running`);
  return 0;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) process.exit(main(process.argv.slice(2)));
