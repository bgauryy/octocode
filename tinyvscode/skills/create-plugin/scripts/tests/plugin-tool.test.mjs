import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync, readFileSync, symlinkSync } from 'node:fs';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const TOOL = fileURLToPath(new URL('../plugin-tool.mjs', import.meta.url));
const TMP_BASE = fileURLToPath(new URL('../../../../../.octocode/tmp/create-plugin/tests/', import.meta.url));

function makeTmp(prefix) {
  mkdirSync(TMP_BASE, { recursive: true });
  return mkdtempSync(join(TMP_BASE, prefix));
}

function section(id, payload) {
  return Buffer.concat([Buffer.from([id, payload.length]), payload]);
}

function exportEntry(name, kind, index) {
  const bytes = Buffer.from(name, 'utf8');
  return Buffer.concat([Buffer.from([bytes.length]), bytes, Buffer.from([kind, index])]);
}

/// Minimal valid Manifest-v1 Wasm module exporting `memory`, `tiny_alloc`, `tiny_view`, and `tiny_event`.
function buildValidV1Wasm() {
  const header = Buffer.from([0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00]);
  const types = section(
    1,
    Buffer.from([
      3,
      0x60, 1, 0x7f, 1, 0x7f,                   // (i32) -> i32
      0x60, 2, 0x7f, 0x7f, 1, 0x7e,             // (i32, i32) -> i64
      0x60, 4, 0x7f, 0x7f, 0x7f, 0x7f, 1, 0x7e, // (i32, i32, i32, i32) -> i64
    ]),
  );
  const funcs = section(3, Buffer.from([3, 0, 1, 2]));
  const mem = section(5, Buffer.from([1, 0, 1]));
  const exportsPayload = Buffer.concat([
    Buffer.from([4]),
    exportEntry('memory', 2, 0),
    exportEntry('tiny_alloc', 0, 0),
    exportEntry('tiny_view', 0, 1),
    exportEntry('tiny_event', 0, 2),
  ]);
  const exportsSec = section(7, exportsPayload);
  const code = section(
    10,
    Buffer.from([
      3,
      4, 0, 0x41, 0x00, 0x0b,
      4, 0, 0x42, 0x00, 0x0b,
      4, 0, 0x42, 0x00, 0x0b,
    ]),
  );
  return Buffer.concat([header, types, funcs, mem, exportsSec, code]);
}

function run(args) {
  const res = spawnSync(process.execPath, [TOOL, ...args], { encoding: 'utf8' });
  const json = res.stdout.trim().startsWith('{') ? JSON.parse(res.stdout.trim()) : null;
  return { status: res.status, stdout: res.stdout, stderr: res.stderr, json };
}

test('init + Zod/Wasm validate + keygen protection + sign + tamper detection + pack round-trip', () => {
  const root = makeTmp('roundtrip-');
  try {
    const dir = join(root, 'gh-issues');
    const keys = join(root, 'keys');
    const archive = join(root, 'gh-issues.tinyplugin');

    const initRes = run([
      'init',
      '--dir', dir,
      '--id', 'gh-issues',
      '--name', 'GitHub Issues',
      '--template', 'full',
      '--hosts', 'https://api.github.com/*',
    ]);
    assert.equal(initRes.status, 0);
    assert.equal(initRes.json.ok, true);
    assert.equal(initRes.json.validator, 'zod');

    assert.match(readFileSync(join(dir, 'skills', 'SKILL.md'), 'utf8'),
      /plugin__gh-issues__inspect/, 'MCP wire names preserve plugin-ID hyphens');

    // Empty 8-byte `(module)` must be rejected because runtime contributions require ABI exports
    writeFileSync(join(dir, 'plugin.wasm'), Buffer.from([0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00]));
    const emptyWasmRes = run(['validate', '--dir', dir]);
    assert.equal(emptyWasmRes.status, 2);
    assert.ok(emptyWasmRes.json.errors.some((e) => e.includes('memory')));
    assert.ok(emptyWasmRes.json.errors.some((e) => e.includes('tiny_alloc')));

    // Valid ABI-compliant Wasm passes validation
    writeFileSync(join(dir, 'plugin.wasm'), buildValidV1Wasm());
    const valRes = run(['validate', '--dir', dir]);
    assert.equal(valRes.status, 0, JSON.stringify(valRes.json));
    assert.equal(valRes.json.validator, 'zod');

    const keyRes = run(['keygen', '--out-dir', keys, '--key-id', 'official']);
    assert.equal(keyRes.status, 0);
    const originalPub = readFileSync(join(keys, 'official.pub'), 'utf8');
    const originalSecret = readFileSync(join(keys, 'official.key'), 'utf8');
    assert.ok(!keyRes.stdout.includes(originalSecret.trim()));

    // Running keygen twice without --force must refuse to overwrite publisher identity
    const dupKeyRes = run(['keygen', '--out-dir', keys, '--key-id', 'official']);
    assert.equal(dupKeyRes.status, 2);
    assert.equal(readFileSync(join(keys, 'official.pub'), 'utf8'), originalPub);
    assert.equal(readFileSync(join(keys, 'official.key'), 'utf8'), originalSecret);

    // Passing --force rotates the keypair intentionally
    const forceKeyRes = run(['keygen', '--out-dir', keys, '--key-id', 'official', '--force']);
    assert.equal(forceKeyRes.status, 0);

    const signRes = run(['sign', '--dir', dir, '--key', join(keys, 'official.key'), '--key-id', 'official']);
    assert.equal(signRes.status, 0);

    const strictRes = run(['validate', '--dir', dir, '--strict']);
    assert.equal(strictRes.status, 0);
    assert.equal(strictRes.json.signature.ok, true);

    const packRes = run(['pack', '--dir', dir, '--out', archive]);
    assert.equal(packRes.status, 0);
    assert.equal(packRes.json.signed, true);

    writeFileSync(join(dir, 'plugin.toml'), `${readFileSync(join(dir, 'plugin.toml'), 'utf8')}\n# tampered\n`);
    const tampered = run(['validate', '--dir', dir, '--strict']);
    assert.equal(tampered.status, 2);
    assert.equal(tampered.json.ok, false);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('Zod rejects unknown keys, duplicate agent tools, SSRF IPs, unreferenced commands, and symlinks', () => {
  const root = makeTmp('zod-');
  try {
    const dir = join(root, 'bad-manifest');
    run(['init', '--dir', dir, '--id', 'bad-manifest', '--template', 'data']);

    writeFileSync(
      join(dir, 'plugin.toml'),
      `manifest_version = 1\nid = "bad-manifest"\nname = "Bad"\nversion = "0.1.0"\ndescription = "Test"\nextra_typo = true\n`,
    );
    const unknownKey = run(['validate', '--dir', dir]);
    assert.equal(unknownKey.status, 2);
    assert.equal(unknownKey.json.validator, 'zod');
    assert.ok(unknownKey.json.errors.some((e) => /unrecognized|extra_typo/i.test(e)));

    writeFileSync(
      join(dir, 'plugin.toml'),
      `manifest_version = 1\nid = "bad-manifest"\nname = "Bad"\nversion = "0.1.0"\ndescription = "Test"\npermissions = ["agent"]\n\n[[agent.tool]]\nname = "scan"\ndescription = "First"\ninput_schema = { type = "object" }\n\n[[agent.tool]]\nname = "scan"\ndescription = "Duplicate"\ninput_schema = { type = "object" }\n`,
    );
    const dupTool = run(['validate', '--dir', dir]);
    assert.equal(dupTool.status, 2);
    assert.ok(dupTool.json.errors.some((e) => e.includes('duplicate [[agent.tool]] name "scan"')));

    writeFileSync(
      join(dir, 'plugin.toml'),
      `manifest_version = 1\nid = "bad-manifest"\nname = "Bad"\nversion = "0.1.0"\ndescription = "Test"\npermissions = ["net:http"]\nhost_permissions = ["http://169.254.169.254/*"]\n\n[[keybinding]]\ncommand = "missing_cmd"\nkey = "Cmd/Ctrl+K"\n`,
    );
    const ssrf = run(['validate', '--dir', dir]);
    assert.equal(ssrf.status, 2);
    assert.ok(ssrf.json.errors.some((e) => e.includes('plain http') || e.includes('SSRF')));
    assert.ok(ssrf.json.errors.some((e) => e.includes('missing_cmd')));

    symlinkSync('/etc/hosts', join(dir, 'leak.txt'));
    const symRes = run(['validate', '--dir', dir]);
    assert.equal(symRes.status, 2);
    assert.ok(symRes.json.errors.some((e) => e.includes('symlinks')));
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('validates ViewNode JSON, Registry index TOML, JSON Schema export, and all 6 scaffold templates', () => {
  const root = makeTmp('extras-');
  try {
    const viewFile = join(root, 'view.json');
    writeFileSync(
      viewFile,
      JSON.stringify([
        { kind: 'heading', text: 'Checks' },
        { kind: 'toggle', id: 'auto', label: 'Auto run', value: true },
        { kind: 'button', id: 'sync', label: 'Sync', primary: true },
      ]),
    );
    assert.equal(run(['validate-view', '--file', viewFile]).status, 0);

    writeFileSync(viewFile, JSON.stringify([{ kind: 'unknown_widget' }]));
    assert.equal(run(['validate-view', '--file', viewFile]).status, 2);

    const indexFile = join(root, 'index.toml');
    writeFileSync(
      indexFile,
      `registry_version = 1\n\n[[plugin]]\nid = "gh-issues"\nname = "GitHub Issues"\nversion = "0.1.0"\ndescription = "Sync issues"\ndownload_url = "https://github.com/bgauryy/tiny-editor/releases/download/v0.1.0/gh-issues.tinyplugin"\narchive_sha256 = "${'a'.repeat(64)}"\npackage_sha256 = "${'b'.repeat(64)}"\npublic_key = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="\npermissions = ["net:http"]\nhost_permissions = ["https://api.github.com/*"]\n`,
    );
    assert.equal(run(['validate-index', '--file', indexFile]).status, 0);

    const schemaOut = join(root, 'manifest.schema.json');
    const schemaRes = run(['schema', '--out', schemaOut]);
    assert.equal(schemaRes.status, 0);
    const schemaJson = JSON.parse(readFileSync(schemaOut, 'utf8'));
    assert.equal(schemaJson.type, 'object');
    assert.ok(schemaJson.properties.manifest_version);

    for (const template of ['panel', 'net', 'agent', 'full', 'data', 'legacy-v4']) {
      const tDir = join(root, `tpl-${template}`);
      assert.equal(run(['init', '--dir', tDir, '--id', `tpl-${template}`, '--template', template]).status, 0);
      assert.equal(run(['validate', '--dir', tDir]).status, 0);
    }
    const agentToml = readFileSync(join(root, 'tpl-agent', 'plugin.toml'), 'utf8');
    assert.match(agentToml, /"ui"/, 'agent template must grant "ui" for its scaffolded view/status/ui.notify');

    const snipDir = join(root, 'snip-pack');
    mkdirSync(snipDir, { recursive: true });
    writeFileSync(
      join(snipDir, 'plugin.toml'),
      'manifest_version = 1\nid = "snip-pack"\nname = "Snippets"\nversion = "1.0.0"\ndescription = "Zero-Wasm snippet pack"\n\n[[snippet]]\nextensions = ["rs", "*"]\nprefix = "tmod"\nbody = "mod ${1:tests} { $0 }"\ndescription = "Test module"\n',
    );
    assert.equal(run(['validate', '--dir', snipDir]).status, 0);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('scaffolded Rust reuses one reply buffer and frees host input buffers', () => {
  const root = makeTmp('abi-');
  try {
    for (const template of ['full', 'legacy-v4']) {
      const dir = join(root, template);
      assert.equal(run(['init', '--dir', dir, '--id', 'abi-demo', '--template', template]).status, 0);
      const lib = readFileSync(join(dir, 'src', 'lib.rs'), 'utf8');
      assert.doesNotMatch(lib, /\.leak\(\)/, `${template}: no buffer may be leaked`);
      assert.match(lib, /static REPLY: std::cell::RefCell<Vec<u8>>/, `${template}: one reusable reply buffer`);
      assert.match(lib, /\*reply = text\.into_bytes\(\);/, `${template}: give replaces the previous reply`);
      assert.match(lib, /Box::into_raw\(vec!\[0u8; len\.max\(0\) as usize\]\.into_boxed_slice\(\)\)/);
      assert.match(lib, /Box::from_raw\(raw\)/, `${template}: take frees the input buffer`);
      assert.doesNotMatch(lib, /extern "C" fn \w+\([^)]*\b_\w+: i32/, `${template}: every input is taken`);
    }
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('data-only adapters and Unicode bracket pairs validate through the shipped CLI', () => {
  const dir = makeTmp('adapter-');
  try {
    const manifest = `manifest_version = 1\nid = "adapter-test"\nname = "Adapter"\nversion = "1.0.0"\ndescription = "Data only"\n
[[adapter]]
name = "debugpy"
languages = ["py"]
command = "python3 -m debugpy.adapter"
[[language]]
extensions = ["x"]
brackets = [["«", "»"]]
`;
    writeFileSync(join(dir, 'plugin.toml'), manifest);
    const valid = spawnSync(process.execPath, [TOOL, 'validate', '--dir', dir], { encoding: 'utf8' });
    assert.equal(valid.status, 0, valid.stdout + valid.stderr);
    writeFileSync(join(dir, 'plugin.toml'), manifest.replace('["«", "»"]', '["«", "«"]'));
    const invalid = spawnSync(process.execPath, [TOOL, 'validate', '--dir', dir], { encoding: 'utf8' });
    assert.notEqual(invalid.status, 0);
    writeFileSync(join(dir, 'plugin.toml'), manifest + '\n[[adapter]]\nname = "debugpy"\nlanguages = ["py"]\ncommand = "other"\n');
    assert.notEqual(run(['validate', '--dir', dir]).status, 0, 'duplicate adapter names are ambiguous');
  } finally { rmSync(dir, { recursive: true, force: true }); }
});
