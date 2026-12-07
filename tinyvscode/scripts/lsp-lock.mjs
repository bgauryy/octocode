#!/usr/bin/env node
// Fills the release pins of crates/tiny-lsp/catalog.toml from the GitHub release API: an empty `tag`
// (or every tag with --bump) becomes the latest release's tag, and each `[[server.install.asset]]` gets
// the `size` and `sha256` GitHub records for it (the asset's `digest`). An asset without a digest is
// downloaded and hashed. Hashes are never typed by hand: a release recipe with an empty sha256 is
// refused at install time.
//
//   node scripts/lsp-lock.mjs [--bump] [--only <server>] [--check]
//
// One API request per release recipe (unauthenticated: 60 an hour; GITHUB_TOKEN raises it). --check
// makes no request and fails when any asset still has no sha256. No dependencies.

import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const catalogPath = join(dirname(fileURLToPath(import.meta.url)), '..', 'crates', 'tiny-lsp', 'catalog.toml');
const args = process.argv.slice(2);
const bump = args.includes('--bump');
const check = args.includes('--check');
const only = args.includes('--only') ? args[args.indexOf('--only') + 1] : null;

const lines = readFileSync(catalogPath, 'utf8').split('\n');
const value = (line) => {
  const match = /^\s*\w+\s*=\s*(.*)$/.exec(line);
  if (!match) return null;
  const raw = match[1].trim();
  return raw.startsWith('"') ? JSON.parse(raw) : raw;
};
const key = (line) => /^\s*(\w+)\s*=/.exec(line)?.[1] ?? null;

// One pass over the file: each release recipe with the line numbers of what this script may rewrite.
const recipes = [];
let server = null;
let recipe = null;
let asset = null;
for (let i = 0; i < lines.length; i++) {
  const line = lines[i];
  if (/^\[\[server\]\]/.test(line)) {
    server = { name: null };
    recipe = null;
    asset = null;
  } else if (/^\[\[server\.install\]\]/.test(line)) {
    recipe = { server: server.name, kind: null, repo: null, tag: null, tagLine: -1, tagPrefix: '', assets: [] };
    asset = null;
    recipes.push(recipe);
  } else if (/^\[\[server\.install\.asset\]\]/.test(line)) {
    asset = { name: null, sizeLine: -1, shaLine: -1 };
    recipe.assets.push(asset);
  } else if (/^\[/.test(line)) {
    server = recipe = asset = null;
  } else if (asset) {
    if (key(line) === 'name') asset.name = value(line);
    if (key(line) === 'size') asset.sizeLine = i;
    if (key(line) === 'sha256') asset.shaLine = i;
  } else if (recipe) {
    if (key(line) === 'kind') recipe.kind = value(line);
    if (key(line) === 'repo') recipe.repo = value(line);
    if (key(line) === 'tag_prefix') recipe.tagPrefix = value(line);
    if (key(line) === 'tag') {
      recipe.tag = value(line);
      recipe.tagLine = i;
    }
  } else if (server && key(line) === 'name' && server.name === null) {
    server.name = value(line);
  }
}
const releases = recipes.filter((r) => r.kind === 'release' && (!only || r.server === only));

if (check) {
  const missing = releases.flatMap((r) =>
    r.assets.filter((a) => a.shaLine < 0 || !value(lines[a.shaLine])).map((a) => `${r.server}: ${a.name}`),
  );
  for (const name of missing) console.error(`no sha256: ${name}`);
  process.exit(missing.length ? 1 : 0);
}

const headers = { Accept: 'application/vnd.github+json', 'User-Agent': 'tinyeditor-lsp-lock' };
if (process.env.GITHUB_TOKEN) headers.Authorization = `Bearer ${process.env.GITHUB_TOKEN}`;
const api = async (path) => {
  const response = await fetch(`https://api.github.com${path}`, { headers });
  if (!response.ok) throw new Error(`${path}: HTTP ${response.status} ${await response.text()}`);
  return response.json();
};

async function release(recipe) {
  if (recipe.tag && !bump) return api(`/repos/${recipe.repo}/releases/tags/${encodeURIComponent(recipe.tag)}`);
  if (!recipe.tagPrefix) return api(`/repos/${recipe.repo}/releases/latest`);
  // A monorepo (biome) cuts releases of several packages: the newest stable one with the prefix.
  const list = await api(`/repos/${recipe.repo}/releases?per_page=50`);
  const found = list.find((r) => !r.prerelease && !r.draft && r.tag_name.startsWith(recipe.tagPrefix));
  if (!found) throw new Error(`${recipe.repo}: no release tagged ${recipe.tagPrefix}*`);
  return found;
}

async function hashOf(url) {
  const response = await fetch(url, { headers: { 'User-Agent': headers['User-Agent'] } });
  if (!response.ok) throw new Error(`${url}: HTTP ${response.status}`);
  const hash = createHash('sha256');
  let size = 0;
  for await (const chunk of response.body) {
    hash.update(chunk);
    size += chunk.length;
  }
  return { sha256: hash.digest('hex'), size };
}

const report = [];
let failed = false;
for (const recipe of releases) {
  try {
    const found = await release(recipe);
    const tag = found.tag_name;
    // Edits apply only once every asset of the recipe is pinned: never a new tag with old hashes.
    const edits = [[recipe.tagLine, `= ${JSON.stringify(tag)}`]];
    const rows = [];
    const version = tag.replace(/^v/, '');
    for (const asset of recipe.assets) {
      const name = asset.name.replaceAll('{tag}', tag).replaceAll('{version}', version);
      const published = found.assets.find((a) => a.name === name);
      if (!published) throw new Error(`${recipe.repo}@${tag} has no asset ${name}`);
      let pin = { sha256: published.digest?.replace(/^sha256:/, '') ?? '', size: published.size };
      let how = 'digest';
      if (!published.digest?.startsWith('sha256:')) {
        pin = await hashOf(published.browser_download_url);
        how = 'downloaded';
      }
      edits.push([asset.sizeLine, `= ${pin.size}`], [asset.shaLine, `= ${JSON.stringify(pin.sha256)}`]);
      rows.push(`${recipe.server}\t${tag}\t${name}\t${pin.size}\t${how}`);
    }
    for (const [line, text] of edits) lines[line] = lines[line].replace(/=.*$/, text);
    report.push(...rows);
  } catch (error) {
    failed = true;
    report.push(`${recipe.server}\tFAILED\t${error.message.split('\n')[0]}`);
  }
}
writeFileSync(catalogPath, lines.join('\n'));
console.log(report.join('\n'));
process.exit(failed ? 1 : 0);
