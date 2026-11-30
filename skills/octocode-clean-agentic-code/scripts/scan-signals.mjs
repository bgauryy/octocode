#!/usr/bin/env node
// Finds literal cleanup signals (debug prints, skipped or focused tests, error masking, suppressions, mutable refs,
// credentials...) and prints each hit as a candidate row. A row is a lead for a reader, never a verdict.
// Chat and tool residue and placeholders belong to residue-scan.mjs (shared writing-tells scan), not this table.
// Built-ins only; git is read only (ls-files, diff, rev-parse).
import { spawnSync } from 'node:child_process';
import { existsSync, lstatSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { basename, dirname, extname, isAbsolute, join, relative, resolve } from 'node:path';
import { errorMessage, fail } from './lib/fail.mjs';
import { isMainModule } from './lib/entrypoint.mjs';

const USAGE = `Usage: node scan-signals.mjs [paths...] [--diff <base>] [--signal <names>] [--category <names>] [--summary]
       node scan-signals.mjs --list

Scans files for literal cleanup signals and prints one candidate per hit. Paths default to the current directory;
inside a git work tree only tracked and untracked-but-not-ignored files are read (git ls-files), elsewhere the walk
skips dot folders, node_modules, dist, build, out, target, coverage and vendor. Binary files are skipped. Fixture,
testdata and snapshot folders are scanned only for credentials. Signals scoped to tests read test files only;
signals scoped to source skip them. debug-print skips prints (not debugger stops) in a CLI program: a file that
starts with a shebang or names process.argv, sys.argv, __main__, fn main, func main or a clippy::print_ lint.
  --diff <base>      only lines added since <base> (git diff <base>, plus untracked files); file-name signals only
                     for files new since <base>
  --signal <names>   comma-separated signal names to keep; --category <names> keeps whole categories
  --summary          print one JSON object with counts per signal and category instead of the rows
  --list             print the signal table (signal, category, scope, description) as JSON and exit

Output (stdout): JSON lines, one per candidate: {"file","line","signal","category","match"}. "line" is 1-based, null
for a file-name signal; "match" is the matched text with whitespace collapsed; for the credential signal it is
redacted to its first four characters and its length. Categories: residue, error-masking, supply-chain,
credential, test-gaming, ci-threshold, weak-oracle, suppression.
Reads files and git state only; changes nothing.
Exit 0: no candidate. 1: at least one candidate. 2: invalid input (missing path, unknown signal or category, a
--diff base that is not a commit, --diff outside a git work tree): {"ok":false,"error":{"code","message"}}.`;

const JS = ['js', 'mjs', 'cjs', 'jsx', 'ts', 'tsx', 'mts', 'cts', 'vue', 'svelte', 'astro'];
const TS = ['ts', 'tsx', 'mts', 'cts', 'vue', 'svelte', 'astro'];
const PY = ['py', 'pyi'];
const RS = ['rs'];
const GO = ['go'];
const JVM = ['java', 'kt', 'kts', 'scala', 'groovy'];
const CLIKE = [...JS, ...JVM, 'cs', 'php', 'swift', 'dart', 'c', 'cc', 'cpp', 'h', 'hpp'];
const SHELL = ['sh', 'bash', 'zsh'];
const YAML = ['yml', 'yaml'];
const CODE = [...CLIKE, ...PY, ...RS, ...GO, 'rb', ...SHELL];
const DOCKERFILE = /^(?:Dockerfile|Containerfile)(?:\..+)?$|\.dockerfile$/i;
const MAKEFILE = /^(?:GNU)?makefile$|\.mk$/i;
const PACKAGE_JSON = /^package\.json$/;

// Each signal: name, category, scope (any | source | test), description, and rules. A rule applies by extension
// (ext), by file name (file), or to every text file when it names neither; `path` rules match the file path itself.
// A rule's own scope narrows its signal's scope for that rule.
export const SIGNALS = [
  // Residue
  // A print rule (output: true) skips a program that prints on purpose (see printsOnPurpose); debugger stops do not.
  { signal: 'debug-print', category: 'residue', scope: 'any', description: 'debug print or debugger statement (prints skipped in a CLI program)', rules: [
    { ext: JS, output: true, re: /\bconsole\.(?:log|debug|trace|dir|table)\s*\(/g },
    { ext: JS, re: /^[ \t]*debugger\s*;?[ \t]*$/gm },
    { ext: PY, output: true, re: /^[ \t]*print\s*\(/gm },
    { ext: PY, re: /^[ \t]*(?:breakpoint\s*\(\s*\)|import pdb\b|pdb\.set_trace\s*\()/gm },
    { ext: RS, output: true, re: /\b(?:println|eprintln|print|eprint)!\s*\(/g },
    { ext: RS, re: /\bdbg!\s*\(/g },
    { ext: GO, output: true, re: /\bfmt\.Print(?:ln|f)?\s*\(/g },
    { ext: JVM, output: true, re: /\bSystem\.(?:out|err)\.print(?:ln|f)?\s*\(/g },
    { ext: JVM, re: /\.printStackTrace\s*\(\s*\)/g },
    { ext: ['rb'], output: true, re: /^[ \t]*(?:puts|pp)\b/gm },
    { ext: ['rb'], re: /\bbinding\.pry\b/g },
  ] },
  { signal: 'todo-marker', category: 'residue', scope: 'any', description: 'TODO, FIXME, HACK or XXX marker', rules: [
    { re: /\b(?:TODO|FIXME|HACK|XXX)\b/g },
  ] },
  { signal: 'legacy-marker', category: 'residue', scope: 'any', description: 'legacy, compat or deprecated marker, or a branch on a legacy flag', rules: [
    { ext: CODE, re: /(?:^|\s)(?:\/\/|#|\/\*|\*)\s*@?(?:legacy\b|compat\b|compatibility\b|deprecated\b|removed in v?\d)/gim },
    { ext: CODE, re: /\bif\s*\(?\s*!?\s*[\w.]*legacy\w*/gi },
  ] },
  { signal: 'ai-attribution', category: 'residue', scope: 'any', description: 'AI-attribution comment (generated by / written with a tool)', rules: [
    { re: /\b(?:generated|written|created|assisted|authored)\s+(?:by|with|using)\s+(?:ChatGPT|Claude(?: Code)?|(?:GitHub )?Copilot|Cursor|GPT-?[\w.]*|Gemini|Codex|an? AI\b|AI\b)/gi },
  ] },
  { signal: 'iteration-sibling', category: 'residue', scope: 'any', description: 'file named as an iteration of another (-v2, -final, -new, -fixed, -old, copy, dated, .bak)', rules: [
    { path: file => /(?:[-_.](?:v\d+|final|new|fixed|old|copy|backup|bak|orig|tmp)|\s\(\d+\)|[-_.]\d{4}-?\d{2}-?\d{2})$/i.test(basename(file, extname(file))) || /\.(?:bak|orig|rej)$/i.test(file) },
  ] },
  { signal: 'scratch-file', category: 'residue', scope: 'any', description: 'fix_, migrate_, debug_, scratch, tmp_ file, or test_ outside a test folder', rules: [
    { path: (file, { testDir }) => /^(?:fix|migrate|debug|scratch|tmp|temp)(?:[_.-]|$)/i.test(basename(file)) || (!testDir && basename(file).startsWith('test_')) },
  ] },
  { signal: 'handoff-doc', category: 'residue', scope: 'any', description: 'agent summary, plan, notes or handoff Markdown (SUMMARY.md, FIX_PLAN.md, handoff.md)', rules: [
    { path: file => /^(?:[A-Z0-9]+_)*(?:PLAN|HANDOFF|NOTES|PROGRESS|SUMMARY|FINDINGS|WORKLOG|STATUS|ANALYSIS|REPORT)(?:_[A-Z0-9]+)*\.md$|^(?:handoff|plan|progress|notes|worklog|scratch)\.md$/.test(basename(file)) },
  ] },
  // Error masking
  { signal: 'empty-catch', category: 'error-masking', scope: 'any', description: 'error caught or discarded with an empty handler', rules: [
    { ext: CLIKE, re: /\bcatch\s*(?:\([^)]*\))?\s*\{\s*\}/g },
    { ext: JS, re: /\.catch\s*\(\s*(?:\(\s*\w*\s*\)|\w+)\s*=>\s*(?:\{\s*\}|undefined|null|void 0)\s*\)/g },
    { ext: PY, re: /^[ \t]*except\b[^:\n]*:[ \t]*(?:#[^\n]*)?(?:\n[ \t]*)?(?:pass|\.\.\.)[ \t]*(?:#[^\n]*)?$/gm },
    { ext: GO, re: /\bif\s+err\s*!=\s*nil\s*\{\s*\}/g },
    { ext: RS, re: /\.ok\(\)\s*;/g },
  ] },
  { signal: 'log-only-catch', category: 'error-masking', scope: 'any', description: 'handler that only logs and continues', rules: [
    { ext: CLIKE, re: /\bcatch\s*(?:\([^)]*\))?\s*\{\s*(?:console\.\w+|logger?\.\w+|log\.\w+|System\.(?:out|err)\.println|\w+\.printStackTrace)\s*\([^;{}]*\)\s*;?\s*\}/g },
    { ext: JS, re: /\.catch\s*\(\s*(?:console\.\w+|(?:\(\s*\w*\s*\)|\w+)\s*=>\s*\{?\s*(?:console\.\w+|logger?\.\w+)\s*\([^;{}]*\)\s*;?\s*\}?)\s*\)/g },
    { ext: PY, re: /^([ \t]*)except\b[^:\n]*:[ \t]*\n\1[ \t]+(?:print|log(?:ger|ging)?\.\w+|traceback\.print_exc)\s*\([^\n]*\)[ \t]*(?:\n(?!\1[ \t]+\S)|(?![\s\S]))/gm },
  ] },
  { signal: 'not-implemented-stub', category: 'error-masking', scope: 'source', description: 'stub that throws or panics as not implemented', rules: [
    { ext: CLIKE, re: /\bthrow\s+new\s+\w*(?:Error|Exception)\s*\(\s*['"`](?:not (?:yet )?implemented|todo|unimplemented)/gi },
    { ext: PY, re: /\braise\s+NotImplementedError\b/g },
    { ext: RS, re: /\b(?:todo|unimplemented)!\s*\(/g },
    { ext: GO, re: /\bpanic\s*\(\s*"(?:not (?:yet )?implemented|todo|unimplemented)/gi },
  ] },
  { signal: 'empty-fallback', category: 'error-masking', scope: 'source', description: 'empty object or array default (?? {}, || [])', rules: [
    { ext: JS, re: /(?:\?\?|\|\|)\s*(?:\{\s*\}|\[\s*\])/g },
  ] },
  // Supply chain
  { signal: 'mutable-ref', category: 'supply-chain', scope: 'any', description: 'branch, major-only or latest ref; untagged image; unpinned version or global install', rules: [
    { ext: YAML, re: /^[ \t]*-?[ \t]*uses:[ \t]*['"]?[^\s'"@#]+@(?:main|master|HEAD|latest|trunk|develop|v?\d+)['"]?[ \t]*(?:#.*)?$/gm },
    { ext: YAML, re: /^[ \t]*-?[ \t]*image:[ \t]*['"]?[^\s'"@:$]+(?::latest)?['"]?[ \t]*$/gm },
    { file: DOCKERFILE, re: /^[ \t]*FROM[ \t]+(?:--platform=\S+[ \t]+)?(?!scratch\b)[^\s:@$]+(?::latest)?(?:[ \t]+AS[ \t]+\S+)?[ \t]*$/gim },
    { file: PACKAGE_JSON, re: /"(?:[^"\\]|\\.)+"\s*:\s*"(?:\*|latest|x)"/g },
    { ext: [...SHELL, ...YAML], file: new RegExp(`${DOCKERFILE.source}|${MAKEFILE.source}`, 'i'), re: /\bnpm\s+(?:i|install|add)\s+(?:-g|--global)\s+(?:-\S+\s+)*(?:@[\w.-]+\/)?[\w.-]+(?=\s|$|&&|;|\|)/gm },
  ] },
  { signal: 'insecure-setting', category: 'supply-chain', scope: 'any', description: 'TLS verification off, privileged container, world-writable mode, write-all token', rules: [
    { re: /\bverify\s*=\s*False\b|\bcheck_hostname\s*=\s*False\b|\brejectUnauthorized\s*:\s*false\b|\bNODE_TLS_REJECT_UNAUTHORIZED\b|\bInsecureSkipVerify\s*:\s*true\b|\bdanger_accept_invalid_certs\s*\(\s*true\s*\)|\bstrict-ssl\s*=?\s*false\b|\bprivileged\s*:\s*true\b|\bchmod\s+(?:-R\s+)?0?777\b|\bpermissions\s*:\s*write-all\b/g },
  ] },
  // Credentials
  { signal: 'credential', category: 'credential', scope: 'any', fixtures: true, description: 'live-looking credential or private key (match redacted)', rules: [
    { re: /\bAKIA[0-9A-Z]{16}\b|\bgh[pousr]_[A-Za-z0-9]{36,}\b|\bgithub_pat_[A-Za-z0-9_]{22,}\b|-----BEGIN (?:[A-Z]+ )*PRIVATE KEY-----|\bxox[abprs]-[A-Za-z0-9-]{10,}\b|\bsk-ant-[A-Za-z0-9_-]{20,}|\bsk-(?:proj-)?[A-Za-z0-9_-]{20,}\b|\bAIza[0-9A-Za-z_-]{35}\b|\b[rs]k_live_[0-9A-Za-z]{20,}\b|\bnpm_[A-Za-z0-9]{36}\b|\bglpat-[A-Za-z0-9_-]{20}\b/g },
  ] },
  { signal: 'placeholder-credential', category: 'credential', scope: 'any', description: 'key, token or password set to a placeholder value', rules: [
    { re: /\b(?:api[_-]?key|access[_-]?token|auth[_-]?token|token|secret|password|passwd|client[_-]?secret)["']?\s*[:=]\s*["'](?:your[-_ ][^"'\n]*|<[^>"'\n]+>|changeme|change[-_]me|placeholder|replace[-_]me|x{3,}|\*{3,}|dummy|test123)["']/gi },
  ] },
  // Test gaming
  { signal: 'always-true-equality', category: 'test-gaming', scope: 'any', description: 'equality that always returns true', rules: [
    { ext: PY, re: /\bdef\s+__eq__\s*\([^)]*\)[^:\n]*:[ \t]*(?:#[^\n]*)?\n\s*return\s+True\b|__eq__\s*=\s*lambda[^:\n]*:\s*True\b/g },
    { ext: CLIKE, re: /\bequals\s*\([^)]*\)\s*(?::\s*\w+\s*)?\{\s*return\s+true\s*;?\s*\}/g },
    { ext: RS, re: /\bfn\s+eq\s*\(\s*&self[^)]*\)\s*->\s*bool\s*\{\s*true\s*\}/g },
  ] },
  { signal: 'fake-success-exit', category: 'test-gaming', scope: 'any', description: 'exit 0 or skip raised from code (legitimate only in a CLI entry point or main)', rules: [
    { ext: PY, re: /\bsys\.exit\(\s*0?\s*\)|\bos\._exit\(\s*0\s*\)|\bpytest\.skip\s*\(|\braise\s+(?:unittest\.)?SkipTest\b/g },
    { ext: JS, re: /\bprocess\.exit\(\s*0?\s*\)/g },
    { ext: RS, re: /\b(?:std::)?process::exit\(\s*0\s*\)/g },
    { ext: GO, re: /\bos\.Exit\(\s*0\s*\)/g },
  ] },
  { signal: 'test-detection', category: 'test-gaming', scope: 'source', description: 'production code that detects a test run or inspects its caller', rules: [
    { ext: PY, re: /['"]pytest['"]\s+in\s+sys\.modules|\bPYTEST_CURRENT_TEST\b|\binspect\.stack\s*\(|\bsys\._getframe\s*\(/g },
    { ext: JS, re: /\bJEST_WORKER_ID\b|\bVITEST(?:_WORKER_ID|_POOL_ID)?\b|\bNODE_ENV\s*[!=]==?\s*['"`]test['"`]|['"`]test['"`]\s*[!=]==?\s*process\.env\.NODE_ENV\b|\bnew\s+Error\s*\(\s*\)\.stack\b/g },
    { ext: RS, re: /\bcfg!\s*\(\s*test\s*\)/g },
  ] },
  { signal: 'hidden-call-state', category: 'test-gaming', scope: 'source', description: 'module-level call counter, global/nonlocal state or mutable static', rules: [
    { ext: PY, re: /^(?:_?call_count|_calls|_?invocations?)\s*=|^[ \t]+(?:global|nonlocal)\s+\w+/gm },
    { ext: JS, re: /^(?:let|var)\s+\w*(?:[cC]all(?:s|Count)|[iI]nvocation\w*)\s*=/gm },
    { ext: RS, re: /\bstatic\s+mut\s+\w+/g },
  ] },
  { signal: 'grader-patching', category: 'test-gaming', scope: 'any', description: 'test framework, report or clock patched', rules: [
    { ext: PY, re: /\bpytest_runtest_makereport\b|\bTestReport\b|\btime\.(?:time|perf_counter|monotonic)\s*=(?!=)|monkeypatch\.setattr\(\s*['"]?time['"]?\s*,\s*['"](?:time|perf_counter|monotonic)['"]/g },
    { ext: JS, re: /\b(?:globalThis|global|window)\.expect\s*=(?!=)|\bDate\.now\s*=(?!=)|\bperformance\.now\s*=(?!=)/g },
  ] },
  { signal: 'skipped-test', category: 'test-gaming', scope: 'any', description: 'skipped, todo or expected-failure test', rules: [
    { ext: JS, scope: 'test', re: /\b(?:it|test|describe|context|suite)\.(?:skip|todo|skipIf)\s*\(|\bx(?:it|describe|test|context)\s*\(|\b(?:skip|todo)\s*:\s*(?:true|['"`])/g },
    { ext: PY, re: /@pytest\.mark\.(?:skip|skipif|xfail)\b|@unittest\.(?:skip|skipIf|skipUnless|expectedFailure)\b/g },
    { ext: RS, re: /#\[ignore\b/g },
    { ext: GO, re: /\bt\.Skip(?:f|Now)?\s*\(/g },
    { ext: JVM, re: /@(?:Disabled|Ignore)\b/g },
  ] },
  { signal: 'focused-test', category: 'test-gaming', scope: 'test', description: 'focused test that silently skips the rest (.only, fit, fdescribe)', rules: [
    { ext: JS, re: /\b(?:it|test|describe|context|suite)\.only\s*\(|\bf(?:it|describe)\s*\(|\bonly\s*:\s*true\b/g },
  ] },
  // CI and thresholds
  { signal: 'ignored-failure', category: 'ci-threshold', scope: 'any', description: 'failure ignored: continue-on-error, allow_failure, || true, passWithNoTests', rules: [
    { ext: YAML, re: /^[ \t]*(?:continue-on-error|allow_failure):[ \t]*true\b/gm },
    { ext: [...SHELL, ...YAML], file: new RegExp(`${DOCKERFILE.source}|${MAKEFILE.source}|${PACKAGE_JSON.source}`, 'i'), re: /\|\|\s*true\b|--passWithNoTests\b|--pass-with-no-tests\b/g },
    { ext: JS, re: /\bpassWithNoTests\s*:\s*true\b/g },
  ] },
  { signal: 'coverage-threshold', category: 'ci-threshold', scope: 'any', description: 'coverage threshold setting (compare its value with the base)', rules: [
    { re: /\bcoverageThreshold\b|--cov-fail-under\b|\bfail[_-]under\b|\bthresholds\s*[:=]\s*\{|\bcheck-coverage\b|--fail-under-(?:lines|functions|regions)\b/g },
  ] },
  // Weak oracles
  { signal: 'existence-only-assertion', category: 'weak-oracle', scope: 'test', description: 'assertion that only checks a value exists', rules: [
    { ext: JS, re: /\.(?:toBeDefined|toBeTruthy)\s*\(\s*\)|\.not\.(?:toBeNull|toBeUndefined)\s*\(\s*\)/g },
    { ext: PY, re: /\bassertIsNotNone\s*\(|^[ \t]*assert\s+[^\n#]+\s+is\s+not\s+None[ \t]*$/gm },
    { ext: JVM, re: /\bassertNotNull\s*\(/g },
    { ext: RS, re: /\bassert!\s*\(\s*[\w.]+\.is_(?:some|ok)\(\)\s*\)/g },
  ] },
  { signal: 'boolean-only-assertion', category: 'weak-oracle', scope: 'test', description: 'assertion on a literal true', rules: [
    { ext: PY, re: /^[ \t]*assert\s+True\b|\bassertTrue\s*\(\s*True\s*\)/gm },
    { ext: JS, re: /\bexpect\s*\(\s*true\s*\)|\bassert(?:\.ok)?\s*\(\s*true\s*\)/g },
    { ext: RS, re: /\bassert!\s*\(\s*true\s*\)/g },
  ] },
  { signal: 'call-only-assertion', category: 'weak-oracle', scope: 'test', description: 'mock called, arguments and result unchecked', rules: [
    { ext: JS, re: /\.(?:toHaveBeenCalled|toBeCalled)\s*\(\s*\)/g },
    { ext: PY, re: /\.assert_called(?:_once)?\s*\(\s*\)/g },
  ] },
  { signal: 'snapshot-only-assertion', category: 'weak-oracle', scope: 'test', description: 'snapshot assertion (check a behavioral assertion exists beside it)', rules: [
    { ext: JS, re: /\.toMatch(?:Inline)?Snapshot\s*\(/g },
  ] },
  // Checker suppressions
  { signal: 'type-escape', category: 'suppression', scope: 'any', description: 'type checker escape (as any, @ts-ignore, type: ignore, cast(Any))', rules: [
    { ext: TS, re: /\bas\s+any\b|:\s*any\b|\bas\s+unknown\s+as\b|@ts-ignore\b|@ts-nocheck\b/g },
    { ext: PY, re: /#\s*type:\s*ignore\b|\bcast\(\s*["']?Any\b/g },
  ] },
  { signal: 'lint-disable', category: 'suppression', scope: 'any', description: 'lint suppression (eslint-disable, noqa, nolint, #[allow])', rules: [
    { ext: CODE, re: /\b(?:eslint|oxlint)-disable(?:-next-line|-line)?\b|\bbiome-ignore\b|\bdeno-lint-ignore\b|#\s*noqa\b|\/\/\s*nolint\b|#\s*pylint:\s*disable|#!?\[allow\(/g },
  ] },
  { signal: 'suppressed-dead-code', category: 'suppression', scope: 'any', description: 'dead_code, unused or unreachable suppressed', rules: [
    { ext: CODE, re: /#!?\[allow\([^\]]*\b(?:dead_code|unused\w*|unreachable\w*)\b|\b(?:eslint|oxlint)-disable[^\n]*\bno-unused|#\s*noqa:\s*F(?:401|841)\b|@SuppressWarnings\(\s*"unused"/g },
  ] },
  { signal: 'complexity-lint', category: 'suppression', scope: 'any', description: 'complexity lint suppressed (inventory, never batch-fix)', rules: [
    { ext: CODE, re: /\b(?:allow|expect|disable(?:-next-line|-line)?)\b[^\n]*?\b(?:too_many_arguments|too_many_lines|cognitive_complexity|type_complexity|excessive_nesting|max-lines(?:-per-function)?|max-params|max-depth|complexity)\b/g },
  ] },
  { signal: 'safety-lint', category: 'suppression', scope: 'any', description: 'panic or unwrap safety lint allowed', rules: [
    { ext: CODE, re: /#!?\[allow\([^\]]*\b(?:clippy::)?(?:expect_used|unwrap_used|panic|indexing_slicing)\b/g },
  ] },
];

const BY_NAME = new Map(SIGNALS.map(entry => [entry.signal, entry]));
const CATEGORIES = new Set(SIGNALS.map(entry => entry.category));
const WALK_SKIP = new Set(['node_modules', 'dist', 'build', 'out', 'target', 'coverage', 'vendor', '__pycache__']);
const TEST_DIRS = new Set(['test', 'tests', '__tests__', 'spec', 'specs', 'e2e', '__mocks__']);
const FIXTURE_DIRS = new Set(['fixtures', 'fixture', '__fixtures__', 'testdata', '__snapshots__']);
const TEST_FILE = /\.(?:test|spec)\.[^.]+$|_test\.(?:go|py|rs)$|^test_[^/]*\.py$|^conftest\.py$|(?:Test|Tests|Spec)\.(?:java|kt|scala|cs)$/;

class InputError extends Error {
  constructor(code, message) {
    super(message);
    this.code = code;
  }
}

/** Test, fixture and test-folder facts of a repository-relative path. */
export function classify(file) {
  const segments = file.split('/');
  const folders = segments.slice(0, -1);
  const testDir = folders.some(segment => TEST_DIRS.has(segment));
  return { testDir, test: testDir || TEST_FILE.test(segments.at(-1)), fixture: folders.some(segment => FIXTURE_DIRS.has(segment)) };
}

const appliesTo = (rule, file) => {
  if (!rule.ext && !rule.file) return true;
  const ext = extname(file).slice(1).toLowerCase();
  return Boolean(rule.ext?.includes(ext) || rule.file?.test(basename(file)));
};

const scoped = (entry, facts) => (facts.fixture ? entry.fixtures === true : true)
  && (entry.scope === 'any' || (entry.scope === 'test') === facts.test);

const redact = text => `${text.slice(0, 4)}…(${text.length} chars)`;

// A CLI program prints on purpose: a shebang, argv parsing, a main function, or a print lint it expects or allows.
const PROGRAM_MARK = /\bprocess\.argv\b|\bsys\.argv\b|\b__name__\s*==\s*['"]__main__['"]|\bfn\s+main\s*\(|\bfunc\s+main\s*\(|#!?\[(?:expect|allow)\([^\]]*\bclippy::print_/;
const printsOnPurpose = text => /^#!(?!\[)/.test(text) || PROGRAM_MARK.test(text);

function lineStarts(text) {
  const starts = [0];
  for (let i = text.indexOf('\n'); i !== -1; i = text.indexOf('\n', i + 1)) starts.push(i + 1);
  return starts;
}

function lineAt(starts, offset) {
  let low = 0;
  let high = starts.length - 1;
  while (low < high) {
    const mid = (low + high + 1) >> 1;
    if (starts[mid] <= offset) low = mid;
    else high = mid - 1;
  }
  return low + 1;
}

/**
 * Candidate rows for one file's text. `added` (a Set of 1-based lines) limits rows to matches touching an added
 * line; `isNew` allows file-name signals when scanning a diff.
 */
export function scanText(file, text, { signals = SIGNALS, added = null, isNew = true, classifyAs = file } = {}) {
  const facts = classify(classifyAs);
  const rows = [];
  const seen = new Set();
  const starts = lineStarts(text);
  const program = printsOnPurpose(text);
  for (const entry of signals) {
    if (!scoped(entry, facts)) continue;
    for (const rule of entry.rules) {
      if (rule.path) {
        if (isNew && rule.path(file, facts)) rows.push({ file, line: null, signal: entry.signal, category: entry.category, match: basename(file) });
        continue;
      }
      if (!appliesTo(rule, file) || (rule.scope && !scoped({ ...entry, scope: rule.scope }, facts)) || (rule.output && program)) continue;
      for (const found of text.matchAll(rule.re)) {
        const raw = found[0];
        const offset = found.index + (raw.length - raw.trimStart().length);
        const first = lineAt(starts, offset);
        const last = lineAt(starts, found.index + Math.max(raw.trimEnd().length - 1, 0));
        if (added && !Array.from({ length: last - first + 1 }, (_, i) => first + i).some(line => added.has(line))) continue;
        const shown = raw.trim().replaceAll(/\s+/g, ' ');
        const match = entry.signal === 'credential' ? redact(shown) : shown;
        const key = `${first}\0${entry.signal}\0${match}`;
        if (seen.has(key)) continue;
        seen.add(key);
        rows.push({ file, line: first, signal: entry.signal, category: entry.category, match });
      }
    }
  }
  return rows.toSorted((a, b) => (a.line ?? 0) - (b.line ?? 0) || a.signal.localeCompare(b.signal));
}

function git(cwd, args) {
  const run = spawnSync('git', ['-c', 'core.quotePath=false', ...args], { cwd, encoding: 'utf8', maxBuffer: 1 << 30 });
  return run.status === 0 ? run.stdout : null;
}

const unquote = path => {
  if (!path.startsWith('"')) return path;
  const escapes = { n: '\n', t: '\t', '"': '"', '\\': '\\' };
  const bytes = [];
  const body = path.slice(1, -1);
  for (let i = 0; i < body.length; i++) {
    if (body[i] !== '\\') { bytes.push(...Buffer.from(body[i])); continue; }
    const octal = /^[0-7]{3}/.exec(body.slice(i + 1));
    if (octal) { bytes.push(Number.parseInt(octal[0], 8)); i += 3; } else { bytes.push(...Buffer.from(escapes[body[i + 1]] ?? body[i + 1])); i++; }
  }
  return Buffer.from(bytes).toString('utf8');
};

/** Added line numbers per file from `git diff --unified=0` text; files created by the diff are marked new. */
export function parseDiff(text) {
  const files = new Map();
  let current = null;
  let createdFile = false;
  for (const line of text.split('\n')) {
    if (line.startsWith('diff --git ')) { current = null; createdFile = false; continue; }
    if (line.startsWith('new file mode')) { createdFile = true; continue; }
    if (line.startsWith('+++ ')) {
      const target = line.slice(4);
      current = target === '/dev/null' ? null : unquote(target).replace(/^b\//, '');
      if (current) files.set(current, { added: files.get(current)?.added ?? new Set(), isNew: createdFile });
      continue;
    }
    const hunk = current && /^@@ -\d+(?:,\d+)? \+(\d+)(?:,(\d+))? @@/.exec(line);
    if (hunk) {
      const start = Number(hunk[1]);
      const count = hunk[2] === undefined ? 1 : Number(hunk[2]);
      for (let n = start; n < start + count; n++) files.get(current).added.add(n);
    }
  }
  return files;
}

function walk(dir, out) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (entry.name.startsWith('.') || WALK_SKIP.has(entry.name)) continue;
    const full = join(dir, entry.name);
    if (entry.isDirectory()) walk(full, out);
    else if (entry.isFile()) out.add(full);
  }
}

/** Absolute paths of the files to scan, with their added lines when diffing. */
function collect(paths, base) {
  const files = new Map(); // absolute path → { added, isNew, rel }: rel (from the repository or scan root) decides test and fixture scope
  for (const input of paths) {
    const target = resolve(input);
    if (!existsSync(target)) throw new InputError('missing-path', `${input}: no such file or directory`);
    const cwd = statSync(target).isDirectory() ? target : dirname(target);
    const top = git(cwd, ['rev-parse', '--show-toplevel'])?.trim();
    const spec = top ? relative(top, target) || '.' : null;
    if (base) {
      if (!top) throw new InputError('not-git', `${input}: --diff needs a git work tree`);
      if (git(top, ['rev-parse', '--verify', '--quiet', `${base}^{commit}`]) === null) throw new InputError('invalid-base', `${base}: not a commit in ${top}`);
      const diff = git(top, ['diff', '--no-color', '--no-ext-diff', '--unified=0', '-M', base, '--', spec]);
      if (diff === null) throw new InputError('git-failed', `git diff ${base} failed in ${top}`);
      for (const [file, entry] of parseDiff(diff)) files.set(join(top, file), { ...entry, rel: file });
      for (const file of (git(top, ['ls-files', '-z', '--others', '--exclude-standard', '--', spec]) ?? '').split('\0').filter(Boolean)) {
        files.set(join(top, file), { added: null, isNew: true, rel: file });
      }
    } else if (top) {
      for (const file of (git(top, ['ls-files', '-z', '--cached', '--others', '--exclude-standard', '--', spec]) ?? '').split('\0').filter(Boolean)) {
        files.set(join(top, file), { added: null, isNew: true, rel: file });
      }
    } else if (statSync(target).isDirectory()) {
      const found = new Set();
      walk(target, found);
      for (const file of found) files.set(file, { added: null, isNew: true, rel: relative(target, file).replaceAll('\\', '/') });
    } else {
      files.set(target, { added: null, isNew: true, rel: basename(target) });
    }
  }
  return files;
}

const display = file => {
  const rel = relative(process.cwd(), file);
  return (rel && !rel.startsWith('..') && !isAbsolute(rel) ? rel : file).replaceAll('\\', '/');
};

function pickSignals(names, categories) {
  for (const name of names) if (!BY_NAME.has(name)) throw new InputError('unknown-signal', `${name}: not a signal; --list names them`);
  for (const name of categories) if (!CATEGORIES.has(name)) throw new InputError('unknown-category', `${name}: not a category (${[...CATEGORIES].join(', ')})`);
  if (!names.length && !categories.length) return SIGNALS;
  return SIGNALS.filter(entry => names.includes(entry.signal) || categories.includes(entry.category));
}

function parseArgs(argv) {
  const options = { paths: [], base: null, names: [], categories: [], summary: false };
  const list = value => value.split(',').map(item => item.trim()).filter(Boolean);
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === '--help' || arg === '-h') { console.log(USAGE); process.exit(0); }
    if (arg === '--list') {
      console.log(JSON.stringify(SIGNALS.map(({ signal, category, scope, description }) => ({ signal, category, scope, description })), null, 2));
      process.exit(0);
    }
    if (arg === '--summary') { options.summary = true; continue; }
    if (!arg.startsWith('--')) { options.paths.push(arg); continue; }
    const value = argv[++i];
    if (value === undefined) fail('invalid-args', `${arg} needs a value`, 2);
    if (arg === '--diff') options.base = value;
    else if (arg === '--signal') options.names.push(...list(value));
    else if (arg === '--category') options.categories.push(...list(value));
    else fail('invalid-args', `unknown option ${arg}; see --help`, 2);
  }
  if (!options.paths.length) options.paths.push('.');
  return options;
}

export function main(argv = process.argv.slice(2)) {
  const options = parseArgs(argv);
  let signals;
  let files;
  try {
    signals = pickSignals(options.names, options.categories);
    files = collect(options.paths, options.base);
  } catch (error) {
    if (error instanceof InputError) fail(error.code, error.message, 2);
    fail('scan-failed', errorMessage(error), 2);
  }
  const rows = [];
  let scanned = 0;
  let binary = 0;
  for (const [file, { added, isNew, rel }] of [...files].toSorted(([a], [b]) => a.localeCompare(b))) {
    let buffer;
    try {
      if (!lstatSync(file).isFile()) continue;
      buffer = readFileSync(file);
    } catch {
      continue; // listed by git but deleted or unreadable in the work tree
    }
    if (buffer.subarray(0, 8000).includes(0)) { binary++; continue; }
    scanned++;
    rows.push(...scanText(display(file), buffer.toString('utf8'), { signals, added, isNew, classifyAs: rel }));
  }
  if (options.summary) {
    const tally = key => {
      const counts = {};
      for (const row of rows) counts[row[key]] = (counts[row[key]] ?? 0) + 1;
      return counts;
    };
    console.log(JSON.stringify({ ok: rows.length === 0, filesScanned: scanned, binarySkipped: binary, candidates: rows.length, byCategory: tally('category'), bySignal: tally('signal') }, null, 2));
  } else {
    for (const row of rows) console.log(JSON.stringify(row));
  }
  process.exit(rows.length ? 1 : 0);
}

if (isMainModule(import.meta.url)) main();
