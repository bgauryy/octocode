#!/usr/bin/env node
/**
 * Local-iterate bridge: regex or trusted script over scrape corpus and/or CDP artifact dirs.
 * Best of scrape (corpus roots) + octocode-browser-tools (search disk before re-browser).
 *
 * Usage:
 *   corpus-run.mjs --session-dir <scrapeSession> --regex 'offerId|productId' [--roots raw,text,extracts,cdp]
 *   corpus-run.mjs --artifact-dir <.octocode/octocode-browser-tools/tmp/...> --regex 'items'
 *   corpus-run.mjs --session-dir <dir> --concat-parts --write-full-clean --regex 'headline'
 *   corpus-run.mjs --session-dir <dir> --script ./my-check.mjs [--script-arg k=v]
 *
 * Script contract: export async function run(ctx) where
 *   ctx = { root, roots, files, read, write, sessionDir, artifactDir, args, matches }
 *   return { ok, findings?, matches? } (optional)
 */
import { readFile, writeFile, stat, mkdir } from 'node:fs/promises';
import { createHash } from 'node:crypto';
import { existsSync } from 'node:fs';
import { dirname, isAbsolute, join, relative, resolve } from 'node:path';
import { paginate } from './lib/pagination.mjs';
import { pathToFileURL, fileURLToPath } from 'node:url';
import {
  takeArg,
  hasFlag,
  listFilesRecursive,
  defaultCorpusInclude,
  defaultCdpArtifactInclude,
  concatCleanParts,
  safeScriptPath,
  readJsonFile,
} from './lib/bridge.mjs';
import { fail } from './lib/fail.mjs';

function usage(code = 2) {
  console.error(`Usage:
  corpus-run.mjs --session-dir <scrapeSession> --regex <pattern> [--flags <gimsu>] [--roots text,extracts,cdp,snippets,reports,indexes,graph,sources] [--limit 50] [--concat-parts] [--write-full-clean]
  corpus-run.mjs --artifact-dir <octocode-browser-tools-run> --regex <pattern> [...]
  corpus-run.mjs --session-dir <dir> --script <file.mjs> [--script-arg key=value]

--script runs a trusted module that exports async function run(ctx); ctx = { root, roots, files [{rel, abs, root}],
async read(relOrAbs) -> Promise<text>, async write(rel, text) -> Promise<abs path> (creates folders under the
session; await both: const text = await ctx.read(rel)), sessionDir, artifactDir, args (from --script-arg), matches }.
Its return value is saved under indexes/script-results/ and printed as script.result (inline when at most 4000
bytes; otherwise follow script.result.next.continue); {ok:false} exits 1.

Default roots follow the documented search order; add raw to audit extraction. The sources root covers the top-level files
(sources.jsonl, AGENT_INDEX.json, manifest.json, page-map.json, MAP.md).
Stdout is compact JSON (paths + match samples), never full file dumps.`);
  process.exit(code);
}

const args = process.argv.slice(2);
if (hasFlag(args, '--help') || hasFlag(args, '-h')) usage(0);

const sessionDirArg = takeArg(args, '--session-dir');
const artifactDirArg = takeArg(args, '--artifact-dir');
const regexStr = takeArg(args, '--regex');
const flags = takeArg(args, '--flags', 'gi');
const DEFAULT_ROOTS = 'text,extracts,cdp,snippets,reports,indexes,graph,sources';
const rootsCsv = takeArg(args, '--roots', DEFAULT_ROOTS);
const limit = Number(takeArg(args, '--limit', '50'));
if (!Number.isSafeInteger(limit) || limit < 1 || limit > 300) fail('invalidArguments', '--limit must be an integer from 1 to 300', 2);
const concatParts = hasFlag(args, '--concat-parts');
const writeFullClean = hasFlag(args, '--write-full-clean');
const scriptArg = takeArg(args, '--script');
const maxFileBytes = Math.max(1000, Number(takeArg(args, '--max-file-bytes', '2000000')) || 2_000_000);

if (!sessionDirArg && !artifactDirArg) usage();
if (!regexStr && !scriptArg) usage();

const sessionDir = sessionDirArg ? resolve(sessionDirArg) : null;
const artifactDir = artifactDirArg ? resolve(artifactDirArg) : null;
const roots = rootsCsv.split(',').map((s) => s.trim()).filter(Boolean);

if (sessionDir && !existsSync(sessionDir)) {
  fail('sessionNotFound', `session-dir not found: ${sessionDir}`, 1);
}
if (artifactDir && !existsSync(artifactDir)) {
  fail('notFound', `artifact-dir not found: ${artifactDir}`, 1);
}

const fullCleanWritten = [];
if (sessionDir && (concatParts || writeFullClean)) {
  const agent = await readJsonFile(join(sessionDir, 'AGENT_INDEX.json'), { pages: [] });
  const pageIds = (agent.pages || []).map((p) => p.pageId).filter(Boolean);
  // Also discover from text/ dir
  const textFiles = existsSync(join(sessionDir, 'text'))
    ? (await listFilesRecursive(join(sessionDir, 'text'), { include: (rel) => /\.clean\.part-/.test(rel) }))
    : [];
  for (const f of textFiles) {
    const m = f.rel.match(/^(page-\d+)\.clean\.part-/);
    if (m && !pageIds.includes(m[1])) pageIds.push(m[1]);
  }
  for (const pageId of new Set(pageIds)) {
    const result = await concatCleanParts(sessionDir, pageId, { writeFull: writeFullClean || concatParts });
    if (result.fullRel) fullCleanWritten.push(result.fullRel);
  }
}

async function collectFiles() {
  const files = [];
  if (sessionDir) {
    const allow = new Set(roots);
    const listed = await listFilesRecursive(sessionDir, {
      include: (rel) => {
        if (!defaultCorpusInclude(rel) && !rel.startsWith('cdp/')) return false;
        // Top-level session files belong to the `sources` root; every other file to its folder.
        if (!rel.includes('/')) return allow.has('sources');
        return allow.has(rel.split('/')[0]);
      },
    });
    for (const f of listed) {
      // Prefer full clean over parts when both exist and concat was requested
      if ((concatParts || writeFullClean) && /\.clean\.part-/.test(f.rel) && fullCleanWritten.length) {
        const pageId = f.rel.match(/^(?:text\/)?(page-\d+)\./)?.[1];
        if (pageId && fullCleanWritten.includes(`text/${pageId}.clean.md`)) continue;
      }
      files.push({ root: 'session', abs: f.abs, rel: f.rel, base: sessionDir });
    }
  }
  if (artifactDir) {
    const listed = await listFilesRecursive(artifactDir, { include: (rel) => defaultCdpArtifactInclude(rel) });
    for (const f of listed) files.push({ root: 'artifact', abs: f.abs, rel: f.rel, base: artifactDir });
  }
  return files;
}

const files = await collectFiles();

function lineCol(text, index) {
  const before = text.slice(0, index);
  const line = before.split(/\n/).length;
  const col = index - before.lastIndexOf('\n');
  return { line, column: col };
}

async function runRegex() {
  let re;
  try {
    re = new RegExp(regexStr, flags.includes('g') ? flags : `${flags}g`);
  } catch (error) {
    fail('invalidArguments', `invalid regex: ${error.message}`, 2);
  }
  const matches = [];
  const scanned = [];
  for (const file of files) {
    let text, sourceSnapshot;
    try {
      const size = (await stat(file.abs)).size;
      if (size > maxFileBytes) {
        scanned.push({ rel: file.rel, skipped: 'max-file-bytes', bytes: size });
        continue;
      }
      const raw = await readFile(file.abs); text = raw.toString('utf8'); sourceSnapshot = createHash('sha256').update(raw).digest('hex');
    } catch (error) {
      scanned.push({rel:file.rel,error:error.message}); continue;
    }
    scanned.push({ rel: file.rel, bytes: Buffer.byteLength(text) });
    re.lastIndex = 0;
    let m;
    let perFile = 0;
    while ((m = re.exec(text)) !== null) {
      const { line, column } = lineCol(text, m.index);
      const start = Math.max(0, m.index - 80);
      const end = Math.min(text.length, m.index + (m[0]?.length || 0) + 80);
      matches.push({
        file: file.rel,
        root: file.root,
        abs: file.abs,
        line,
        column,
        match: m[0],
        groups: m.slice(1),
        next: { continue: { command: process.execPath, args: [fileURLToPath(new URL('./source-query.mjs', import.meta.url)), '--file', file.abs, '--snapshot', sourceSnapshot] } },
        snippet: text.slice(start, end).replace(/\s+/g, ' ').trim().slice(0, 240),
      });
      perFile += 1;
      if (m[0].length === 0) re.lastIndex += re.unicode && text.codePointAt(re.lastIndex) > 0xffff ? 2 : 1;
      if (!re.global) break;
    }

  }
  return { matches, scanned };
}

const ctxBase = {
  root: sessionDir || artifactDir,
  sessionDir,
  artifactDir,
  roots,
  files: files.map((f) => ({ rel: f.rel, abs: f.abs, root: f.root })),
  args: Object.fromEntries(
    args.flatMap((a, i) => {
      if (a === '--script-arg' && args[i + 1]) {
        const [k, ...rest] = args[i + 1].split('=');
        return [[k, rest.join('=')]];
      }
      return [];
    }),
  ),
  async read(relOrAbs) {
    const abs = relOrAbs.startsWith('/') ? relOrAbs : join(sessionDir || artifactDir, relOrAbs);
    return readFile(abs, 'utf8');
  },
  async write(rel, content) {
    const base = sessionDir || artifactDir;
    const abs = join(base, rel);
    const inside = relative(base, abs);
    if (!inside || inside.startsWith('..') || isAbsolute(inside)) throw new Error(`ctx.write path must stay inside ${base}: ${rel}`);
    await mkdir(dirname(abs), { recursive: true });
    await writeFile(abs, content);
    return abs;
  },
  matches: [],
};

let scriptResult = null;
let scriptEvidence = null;
let inlineScriptResult = null;
if (scriptArg) {
  const absScript = safeScriptPath(scriptArg, process.cwd());
  const mod = await import(pathToFileURL(absScript).href);
  if (typeof mod.run !== 'function') {
    fail('invalidScript', 'script must export async function run(ctx)', 2);
  }
  try { scriptResult = await mod.run(ctxBase); }
  catch (error) { fail('scriptFailed', error instanceof Error ? error.message : String(error), 1, { script: absScript }); }
  const value = JSON.stringify(scriptResult ?? null);
  inlineScriptResult = Buffer.byteLength(value) <= 4000 ? scriptResult : null;
  const digest = createHash('sha256').update(value).digest('hex');
  const directory = resolve(sessionDir || artifactDir, 'indexes', 'script-results');
  await mkdir(directory, { recursive: true });
  const file = resolve(directory, `${digest}.json`);
  await writeFile(file, value);
  scriptEvidence = { file, sha256: digest, next: { continue: { command: process.execPath, args: [fileURLToPath(new URL('./source-query.mjs', import.meta.url)), '--file', file, '--snapshot', digest] } } };
}

let regexResult = { matches: [], scanned: [] };
if (regexStr) regexResult = await runRegex();

// Continuations must run unchanged from any cwd, so directory values are absolute.
const pagingArgs = args.filter((_,i)=>!['--script','--script-arg','--write-full-clean','--concat-parts'].includes(args[i])&&!['--script','--script-arg'].includes(args[i-1]))
  .map((value,i,list)=>(['--session-dir','--artifact-dir'].includes(list[i-1]) ? resolve(value) : value));
const skippedFiles = regexResult.scanned.filter(row => row.skipped || row.error).map(row=>({...row,next:{continue:{command:process.execPath,args:[fileURLToPath(new URL('./source-query.mjs',import.meta.url)),'--file',files.find(file=>file.rel===row.rel).abs]}}}));
const paging = await paginate({lists:{matches:regexResult.matches,scanned:regexResult.scanned,skippedFiles},files:files.map(file=>file.abs),dir:sessionDir||artifactDir,args:pagingArgs,script:fileURLToPath(import.meta.url),defaultLimit:limit});
const ok = scriptResult?.ok !== false;
console.log(JSON.stringify({
  ok,
  flow: 'local-iterate',
  sessionDir,
  artifactDir,
  roots,
  filesScanned: regexResult.scanned.length || files.length,
  fullCleanWritten,
  matchCount: regexResult.matches.length,
  matches: regexResult.matches,
  script: scriptArg
    ? {
        path: resolve(scriptArg),
        result: { ...(inlineScriptResult && typeof inlineScriptResult === 'object' ? inlineScriptResult : { detail: inlineScriptResult }), ok: scriptResult?.ok !== false, ...scriptEvidence },
      }
    : null,
  ...paging,
  coverage: { complete: regexResult.scanned.every(row => !row.skipped && !row.error), maxFileBytes },
}, null, 2));
process.exit(ok ? 0 : 1);
