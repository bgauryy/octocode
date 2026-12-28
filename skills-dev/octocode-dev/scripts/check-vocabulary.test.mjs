import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { checkVocabulary, installFindings, loadVocabulary, nativeHintFiles, readExceptions } from './check-vocabulary.mjs';
import { contractVocabulary, proseFindings, rustFindings, rustStringLiterals } from './lib/contract-vocabulary.mjs';

const vocabulary = loadVocabulary();
const findingsIn = (text, extensions) => proseFindings(text, vocabulary, extensions).map(finding => finding.token);

test('a retired continuation name is flagged against the live contract', () => {
  // The research checker passed 9/9 while shared docs said `next.page`; the contract emits `next.nextPage`.
  assert.deepEqual(findingsIn('Follow `next.page` to the last page.'), ['next.page']);
});

test('output fields, continuation channels and config keys are valid vocabulary', () => {
  const text = [
    'Read `rows`, `pagination.total`, `pagination.offset` and `expiresAt`.',
    'Then `next.nextPage`, `next.restart`, `related[]` and `lsp.autoInstall`.',
  ].join('\n');
  assert.deepEqual(findingsIn(text), []);
});

test('error-row continuation channels are valid next children', () => {
  const own = contractVocabulary({ tools: [], continuationChannels: {}, errorContinuationChannels: { retry: 'branch' } }, { sections: {} });
  assert.deepEqual(proseFindings('Run `next.retry`.', own), []);
  assert.deepEqual(findingsIn('A rateLimited row offers `next.retry`.'), []);
});

test('schema fields behind IR-root shared definitions remain valid vocabulary', () => {
  const shared = {
    $defs: { Coverage: { type: 'object', properties: { importerScan: { type: 'object' } } } },
    tools: [{ name: 'lspSearch', querySchema: { properties: { coverage: { $ref: '#/$defs/Coverage' } } } }],
  };
  const own = contractVocabulary(shared, { sections: {} });
  assert.deepEqual([...own.children.get('coverage')], ['importerScan']);
  assert.deepEqual(proseFindings('Read `coverage.importerScan`.', own), []);
});

test('file names, method calls, fenced code and unknown parents are not field claims', () => {
  const text = [
    'Writes `data.json` and `graph.rs`; calls `error.format()`; `process.env.HOME` is the shell.',
    '```js',
    'const page = response.next.page;',
    '```',
  ].join('\n');
  assert.deepEqual(findingsIn(text, new Set(['json', 'rs'])), []);
});

test('a finding names the undeclared child and its parent, with its line', () => {
  const own = contractVocabulary({ tools: [], continuationChannels: { t: { row: { nextPage: 'linear' } } } }, { sections: {} });
  assert.deepEqual(proseFindings('ok\n`next.page`', own), [
    { line: 2, token: 'next.page', message: '`page` is not a field of `next` in the tool or config contract' },
  ]);
});

test('the check reports each finding once, at the shared source rather than its copies', () => {
  const root = mkdtempSync(join(tmpdir(), 'vocabulary-'));
  try {
    const shared = 'Follow `next.page`.\n';
    for (const dir of ['skills/common/references', 'skills/example/references', 'docs']) mkdirSync(join(root, dir), { recursive: true });
    writeFileSync(join(root, 'skills/common/references/usage.md'), shared);
    writeFileSync(join(root, 'skills/example/references/usage.md'), shared);
    writeFileSync(join(root, 'skills/example/SKILL.md'), '# Example\n');
    writeFileSync(join(root, 'docs/TOOLS.md'), 'Read `next.nextPage`.\n');
    const report = checkVocabulary({ root, vocabulary, exceptions: [] });
    assert.equal(report.pass, false);
    assert.deepEqual(report.findings.map(finding => `${finding.file}:${finding.line} ${finding.token}`), ['skills/common/references/usage.md:1 next.page']);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('an install command without the package scope is flagged, in fenced code too', () => {
  // Three skill READMEs ran `npx -y octocode-mcp`, which installs the v19 package.
  const text = [
    'Run `npx octocode-mcp auth login`.',
    '```sh',
    'npx -y octocode-mcp skill install octocode-engineer',
    'npx -y @octocodeai/octocode-mcp skill install octocode-engineer',
    'npx -y octocode-mcp@19.1.0',
    'octocode-mcp auth status',
    '```',
  ].join('\n');
  assert.deepEqual(installFindings(text).map(finding => finding.line), [1, 3]);
});

test('an install command that asks for latest by the old name is flagged; a pinned version is deliberate', () => {
  const text = 'npx -y octocode-mcp@latest\nnpx octocode-mcp@19.1.0\nnpx -y @octocodeai/octocode-mcp@latest';
  assert.deepEqual(installFindings(text).map(finding => finding.line), [1]);
});

test('an install link whose encoded settings name the old package is flagged', () => {
  // The README's Cursor (base64), Goose (URL parameters) and LM Studio (base64) buttons installed v19.
  const old = [
    '[Cursor](https://cursor.com/en/install-mcp?name=octocode&config=eyJjb21tYW5kIjoibnB4IiwidHlwZSI6InN0ZGlvIiwiYXJncyI6WyIteSIsIm9jdG9jb2RlLW1jcEBsYXRlc3QiXSwiZW52Ijp7Ik9DVE9DT0RFX0VOQUJMRV9MT0NBTCI6InRydWUifX0=)',
    '[Goose](https://goose-docs.ai/extension?cmd=npx&arg=-y&arg=octocode-mcp%40latest&id=octocode&name=octocode&description=Evidence-first%20code%20research%20for%20AI%20agents)',
    '[LM Studio](https://lmstudio.ai/install-mcp?name=octocode&config=eyJjb21tYW5kIjoibnB4IiwidHlwZSI6InN0ZGlvIiwiYXJncyI6WyIteSIsIm9jdG9jb2RlLW1jcEBsYXRlc3QiXX0=)',
  ];
  const findings = installFindings(old.join('\n'));
  assert.deepEqual(findings.map(finding => finding.line), [1, 2, 3]);
  for (const finding of findings) assert.equal(finding.token, 'npx -y octocode-mcp@latest');
});

test('a link with the published name, another server or settings that do not decode is no finding', () => {
  const text = [
    '[VS Code](https://insiders.vscode.dev/redirect/mcp/install?name=octocode&config=%7B%22command%22%3A%22npx%22%2C%22type%22%3A%22stdio%22%2C%22args%22%3A%5B%22-y%22%2C%22%40octocodeai%2Foctocode-mcp%40latest%22%5D%2C%22env%22%3A%7B%22OCTOCODE_ENABLE_LOCAL%22%3A%22true%22%7D%7D)',
    '[name only](https://example.test/install?name=octocode-mcp&cmd=npx&arg=-y&arg=other)',
    '[not settings](https://example.test/install?config=%7Bnot-json&other=%E0%A4%A)',
    '[no query](https://example.test/octocode-mcp)',
  ].join('\n');
  assert.deepEqual(installFindings(text), []);
});

test('the repository README is checked: its install buttons are the first thing users click', () => {
  const root = mkdtempSync(join(tmpdir(), 'vocabulary-'));
  try {
    writeFileSync(join(root, 'README.md'), '[Goose](https://goose-docs.ai/extension?cmd=npx&arg=-y&arg=octocode-mcp%40latest)\n');
    const { findings } = checkVocabulary({ root, vocabulary, exceptions: [] });
    assert.deepEqual(findings.map(({ file, line }) => ({ file, line })), [{ file: 'README.md', line: 1 }]);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('the vocabulary check runs inside docs:verify', () => {
  const gate = readFileSync(new URL('./docs-verify.mjs', import.meta.url), 'utf8');
  assert.match(gate, /^import \{ checkVocabulary \} from '\.\/check-vocabulary\.mjs';$/m);
  assert.match(gate, /function main\(\) \{[^}]*\.\.\.checkVocabulary\(\)\.findings/s);
});

test('an exception that matches no finding fails as stale', () => {
  const root = mkdtempSync(join(tmpdir(), 'vocabulary-'));
  try {
    mkdirSync(join(root, 'docs'));
    writeFileSync(join(root, 'docs/TOOLS.md'), 'Read `next.nextPage`.\n');
    const report = checkVocabulary({ root, vocabulary, exceptions: [{ file: 'docs/TOOLS.md', token: 'next.page', reason: 'fixed since' }] });
    assert.equal(report.pass, false);
    assert.match(report.findings[0].message, /stale exception/);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('every listed exception still matches a finding in the repository', () => {
  const stale = checkVocabulary().findings.filter(finding => finding.message.startsWith('stale exception'));
  assert.deepEqual(stale, []);
});

test('saved-graph vocabulary exceptions remain scoped to the exact documented field and file', () => {
  const file = 'docs/OCTOCODE_GRAPH.md';
  const entry = readExceptions().find(entry => entry.file === file && entry.token === 'next.query');
  assert.ok(entry, 'saved-graph continuation belongs to its own documented API');
  const scratch = new URL('../../../.octocode/tmp/graph-docs/', import.meta.url);
  mkdirSync(scratch, { recursive: true });
  const root = mkdtempSync(new URL('vocabulary-', scratch));
  try {
    mkdirSync(join(root, 'docs'));
    writeFileSync(join(root, file), 'Follow `next.query`, never `next.qurey`.\n');
    writeFileSync(join(root, 'docs/OCTOCODE_TOOLS.md'), 'Follow `next.query`.\n');
    const report = checkVocabulary({ root, vocabulary, exceptions: [entry] });
    assert.equal(report.pass, false);
    assert.deepEqual(report.findings.map(finding => [finding.file, finding.token]), [
      [file, 'next.qurey'],
      ['docs/OCTOCODE_TOOLS.md', 'next.query'],
    ]);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('reads Rust string literals, plain and raw, past comments and char literals', () => {
  const source = [
    'let a = "next.nextPage";',
    "let quote = '\"'; // \"in.comment\"",
    '/* "in.block" */ let raw = r#"say "hi" to data.files"#;',
    "fn f<'a>(x: &'a str) -> &'a str { \"tail\\\" quoted\" }",
  ].join('\n');
  assert.deepEqual(rustStringLiterals(source), [
    { line: 1, value: 'next.nextPage' },
    { line: 3, value: 'say "hi" to data.files' },
    { line: 4, value: 'tail\\" quoted' },
  ]);
});

test('a native hint naming an undeclared child of a contract field is a finding', () => {
  const vocabulary = loadVocabulary();
  const source = 'fn hint() -> String { format!("run next.nextPage, then next.nextPgae; see Cargo.toml and osv.dev") }';
  assert.deepEqual(rustFindings(source, vocabulary, new Set(['toml'])), [
    { line: 1, token: 'next.nextPgae', message: '`nextPgae` is not a field of `next` in the tool or config contract' },
  ]);
});

test('the native scan covers lead, hint, warning and notice modules, never tests', () => {
  const files = nativeHintFiles();
  assert.ok(files.includes('packages/octocode-native/crates/tools-shared/src/leads/skipped.rs'), files.join('\n'));
  assert.ok(files.includes('packages/octocode-native/crates/runtime-base/src/response/notices.rs'));
  assert.ok(files.every(file => !/(^|\/|_)tests?(\/|\.rs$)/.test(file)), files.join('\n'));
});
