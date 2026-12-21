#!/usr/bin/env node
/** Offline gate: dotted field paths in skill and doc prose, and in native hint, warning and lead strings, against the generated tool contract and the config contract; and the package name in `npx` commands and install links. */
import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { extname, join } from 'node:path';
import { isMainModule } from './lib/entrypoint.mjs';
import { contractVocabulary, proseFindings, rustFindings } from './lib/contract-vocabulary.mjs';
import { guidanceFiles } from './lib/guidance-files.mjs';
import { ROOT } from './lib/workspaces.mjs';

const TOOL_CONTRACT = 'packages/octocode-config/contract/tool-contract.json';
const CONFIG_CONTRACT = 'packages/octocode-config/config-contract.json';
/** The launcher's published name; its command name alone is the v19 package on npm. */
const LAUNCHER = JSON.parse(readFileSync(join(ROOT, 'packages/octocode-mcp/package.json'), 'utf8')).name;
/** `npx [flags] octocode-mcp[@latest]`, unless a version pins the old package on purpose. */
const UNSCOPED_INSTALL = /\bnpx\s+(?:-\S+\s+)*octocode-mcp(?:@latest\b|(?![\w@-]))/g;
/** A link with a query, where install buttons carry an MCP client's settings. */
const QUERY_LINK = /\b[a-z][\w+.-]*:[^\s)"'<>]*\?[^\s)"'<>]+/gi;
const EXCEPTIONS = new URL('./vocabulary-exceptions.json', import.meta.url);
const NATIVE_HINTS = 'packages/octocode-native/crates/*/src: files or folders named for leads, hints, warnings or notices, tests excluded';
/** A native source file whose path names a hint, warning, lead or notice producer, outside test code. */
const NATIVE_HINT_FILE = /^packages\/octocode-native\/crates\/[^/]+\/src\/(?:.*\/)?[^/]*(?:lead|hint|warning|notice)[^/]*(?:\/.*)?\.rs$/i;
const TEST_FILE = /(?:^|\/|_)tests?(?:\/|\.rs$)/;

/** Tracked native hint, warning and lead modules (see {@link NATIVE_HINTS}). */
export function nativeHintFiles(root = ROOT) {
  const listed = spawnSync('git', ['ls-files', '-z', '--', 'packages/octocode-native/crates'], { cwd: root, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
  if (listed.status !== 0) return [];
  return listed.stdout.split('\0').filter(path => NATIVE_HINT_FILE.test(path) && !TEST_FILE.test(path)).sort();
}
const HELP = `Usage: node skills-dev/octocode-dev/scripts/check-vocabulary.mjs [--json]

Checks every \`parent.child\` field path in inline code across skills, docs and package docs, and in the string
literals of native hint, warning and lead modules (${NATIVE_HINTS}): when the tool contract
(${TOOL_CONTRACT}) or config contract (${CONFIG_CONTRACT}) declares \`parent\` but no such child,
the prose names a retired or invented field. An \`npx\` command, in fenced code and install links too, names ${LAUNCHER}. Other fenced code, file names and unknown parents are not checked.
A path that is right in another vocabulary is listed with its reason in vocabulary-exceptions.json; an entry
that matches nothing fails, so the list only shrinks. Example JSON calls are validated against live schemas by
check-research-guidance.mjs.`;

export function loadVocabulary(root = ROOT) {
  const read = path => JSON.parse(readFileSync(join(root, path), 'utf8'));
  return contractVocabulary(read(TOOL_CONTRACT), read(CONFIG_CONTRACT));
}

/** Extensions of tracked files, so `data.json` reads as a file name rather than a field path. */
function trackedExtensions(root) {
  const listed = spawnSync('git', ['ls-files', '-z'], { cwd: root, encoding: 'utf8', maxBuffer: 256 * 1024 * 1024 });
  if (listed.status !== 0) return new Set();
  return new Set(listed.stdout.split('\0').map(path => extname(path).slice(1)).filter(Boolean));
}

export function readExceptions() {
  return JSON.parse(readFileSync(EXCEPTIONS, 'utf8')).exceptions;
}

/** Findings without a listed exception, plus each exception that no finding matched. */
function applyExceptions(findings, exceptions) {
  const used = new Set();
  const kept = findings.filter(finding => {
    const index = exceptions.findIndex(entry => entry.file === finding.file && entry.token === finding.token);
    if (index < 0) return true;
    used.add(index);
    return false;
  });
  const stale = exceptions.filter((_, index) => !used.has(index))
    .map(entry => ({ file: entry.file, line: 0, token: entry.token, message: 'stale exception in vocabulary-exceptions.json: remove it' }));
  return [...kept, ...stale];
}

/** Every `command args…` in MCP client settings, however deep. */
function settingsCommands(value) {
  if (typeof value !== 'object' || value === null) return [];
  const own = typeof value.command === 'string' && Array.isArray(value.args) ? [[value.command, ...value.args].join(' ')] : [];
  return [...own, ...Object.values(value).flatMap(settingsCommands)];
}

/** The commands an install link runs: `cmd` and `arg` parameters, or JSON settings, plain or base64. */
function linkCommands(link) {
  if (!URL.canParse(link)) return [];
  const { searchParams } = new URL(link.replaceAll('&amp;', '&'));
  const settings = [...searchParams.values()].flatMap(value => {
    // A query reads `+` as a space, which base64 never holds.
    const decoded = Buffer.from(value.replaceAll(' ', '+'), 'base64').toString('utf8');
    for (const json of [value, decoded]) {
      try { return settingsCommands(JSON.parse(json)); } catch { /* Not settings in this encoding. */ }
    }
    return [];
  });
  return searchParams.has('cmd') ? [[searchParams.get('cmd'), ...searchParams.getAll('arg')].join(' '), ...settings] : settings;
}

/** Each `npx` command, in the text or inside an install link, that names the launcher without its scope, so it would install the v19 package. */
export function installFindings(text) {
  return text.split('\n').flatMap((line, index) => [line, ...[...line.matchAll(QUERY_LINK)].flatMap(([link]) => linkCommands(link))]
    .flatMap(command => [...command.matchAll(UNSCOPED_INSTALL)])
    .map(([token]) => ({ line: index + 1, token, message: `installs the v19 package; the published name is ${LAUNCHER}` })));
}

export function checkVocabulary({ root = ROOT, vocabulary = loadVocabulary(root), exceptions = readExceptions() } = {}) {
  const extensions = trackedExtensions(root);
  const files = guidanceFiles(root);
  const hints = nativeHintFiles(root);
  const raw = [
    ...files.flatMap(file => {
      const text = readFileSync(join(root, file), 'utf8');
      return [...proseFindings(text, vocabulary, extensions), ...installFindings(text)].map(finding => ({ file, ...finding }));
    }),
    ...hints.flatMap(file => rustFindings(readFileSync(join(root, file), 'utf8'), vocabulary, extensions)
      .map(finding => ({ file, ...finding }))),
  ];
  const findings = applyExceptions(raw, exceptions);
  return { pass: findings.length === 0, files: files.length + hints.length, findings };
}

if (isMainModule(import.meta.url)) {
  const args = process.argv.slice(2);
  if (args.includes('--help')) {
    console.log(HELP);
  } else if (args.some(arg => arg !== '--json')) {
    console.error('Unknown option; use --help.');
    process.exitCode = 2;
  } else {
    const report = checkVocabulary();
    if (args.includes('--json')) console.log(JSON.stringify(report, null, 2));
    else {
      console.log(`${report.pass ? 'PASS' : 'FAIL'} contract-vocabulary: ${report.files} files, ${report.findings.length} findings`);
      for (const finding of report.findings) console.log(`  ${finding.file}:${finding.line} \`${finding.token}\`: ${finding.message}`);
    }
    process.exitCode = report.pass ? 0 : 1;
  }
}
