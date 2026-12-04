// Shared fixtures for the scraping script tests.
import { spawnSync } from 'node:child_process';
import { mkdtempSync, realpathSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

export const scripts = fileURLToPath(new URL('../', import.meta.url));
/**
 * `--out` for a fetch run in `dir`: its sessions stay under `dir`. Without it the default output climbs above
 * the first `.octocode` segment, so a test folder inside another workspace's `.octocode` (TMPDIR under
 * scripts/test-tmp.mjs) would write to, and collide in, that workspace's own sessions.
 */
export const outIn = dir => ['--out', join(realpathSync(dir), '.octocode', 'octocode-scraping', 'tmp')];
/** Runs one scraping script synchronously; a fetch run with a `cwd` writes its sessions under that folder. */
export const node = (script, args, opts = {}) => {
  const out = script === 'fetch.mjs' && opts.cwd && !args.includes('--out') ? outIn(opts.cwd) : [];
  return spawnSync(process.execPath, [join(scripts, script), ...args, ...out], { encoding: 'utf8', ...opts });
};
/** Runs fn in a fresh temp directory that is always removed. */
export const withDir = async (fn) => { const dir = mkdtempSync(join(tmpdir(), 'scrape-test-')); try { return await fn(dir); } finally { rmSync(dir, { recursive: true, force: true }); } };
/** Runs a source-query continuation and every later page; returns the joined bytes and each page's encoding. */
export const readSource = ({ command, args }) => {
  const parts = [], encodings = [];
  for (let next = { command, args }; next;) {
    const res = spawnSync(next.command, next.args, { encoding: 'utf8' });
    if (res.status !== 0) throw new Error(res.stdout + res.stderr);
    const page = JSON.parse(res.stdout);
    encodings.push(page.encoding);
    parts.push(Buffer.from(page.content, page.encoding === 'utf8' ? 'utf8' : 'base64'));
    next = page.next?.continue;
  }
  return { bytes: Buffer.concat(parts), encodings };
};
