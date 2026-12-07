import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, rmSync, writeFileSync, readFileSync, symlinkSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const TOOL = fileURLToPath(new URL('../plugin-tool.mjs', import.meta.url));

function run(args) {
  const res = spawnSync(process.execPath, [TOOL, ...args], { encoding: 'utf8' });
  const json = res.stdout.trim().startsWith('{') ? JSON.parse(res.stdout.trim()) : null;
  return { status: res.status, stdout: res.stdout, stderr: res.stderr, json };
}

test('init + Zod validate + keygen + sign + tamper detection + pack round-trip', () => {
  const root = mkdtempSync(join(tmpdir(), 'tiny-create-plugin-'));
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

    writeFileSync(join(dir, 'plugin.wasm'), Buffer.from([0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00]));

    const valRes = run(['validate', '--dir', dir]);
    assert.equal(valRes.status, 0);
    assert.equal(valRes.json.validator, 'zod');

    const keyRes = run(['keygen', '--out-dir', keys, '--key-id', 'official']);
    assert.equal(keyRes.status, 0);
    assert.ok(!keyRes.stdout.includes(readFileSync(join(keys, 'official.key'), 'utf8').trim()));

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

test('Zod rejects unknown keys, missing host_permissions, SSRF IPs, unreferenced commands, and symlinks', () => {
  const root = mkdtempSync(join(tmpdir(), 'tiny-create-plugin-zod-'));
  try {
    const dir = join(root, 'bad-manifest');
    run(['init', '--dir', dir, '--id', 'bad-manifest', '--template', 'data']);

    // Unknown top-level key rejected by z.strictObject
    writeFileSync(
      join(dir, 'plugin.toml'),
      `manifest_version = 1\nid = "bad-manifest"\nname = "Bad"\nversion = "0.1.0"\ndescription = "Test"\nextra_typo = true\n`,
    );
    const unknownKey = run(['validate', '--dir', dir]);
    assert.equal(unknownKey.status, 2);
    assert.equal(unknownKey.json.validator, 'zod');
    assert.ok(unknownKey.json.errors.some((e) => /unrecognized|extra_typo/i.test(e)));

    // SSRF IP + unreferenced keybinding command rejected by Zod superRefine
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

test('validates ViewNode JSON, Registry index TOML, JSON Schema export, and legacy-v4', () => {
  const root = mkdtempSync(join(tmpdir(), 'tiny-create-plugin-extras-'));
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

    const v4Dir = join(root, 'legacy-demo');
    assert.equal(run(['init', '--dir', v4Dir, '--id', 'legacy-demo', '--template', 'legacy-v4']).status, 0);
    assert.equal(run(['validate', '--dir', v4Dir]).status, 0);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('scaffolded Rust reuses one reply buffer and frees host input buffers', () => {
  const root = mkdtempSync(join(tmpdir(), 'tiny-create-plugin-abi-'));
  try {
    for (const template of ['full', 'legacy-v4']) {
      const dir = join(root, template);
      assert.equal(run(['init', '--dir', dir, '--id', 'abi-demo', '--template', template]).status, 0);
      const lib = readFileSync(join(dir, 'src', 'lib.rs'), 'utf8');
      // A leaked reply per export call grows guest memory for as long as the instance lives.
      assert.doesNotMatch(lib, /\.leak\(\)/, `${template}: no buffer may be leaked`);
      assert.match(lib, /static REPLY: std::cell::RefCell<Vec<u8>>/, `${template}: one reusable reply buffer`);
      assert.match(lib, /\*reply = text\.into_bytes\(\);/, `${template}: give replaces the previous reply`);
      // `tiny_alloc` hands out an exact boxed slice that `take` turns back into a Box and drops.
      assert.match(lib, /Box::into_raw\(vec!\[0u8; len\.max\(0\) as usize\]\.into_boxed_slice\(\)\)/);
      assert.match(lib, /Box::from_raw\(raw\)/, `${template}: take frees the input buffer`);
      // An export that ignores an input pointer never frees that buffer.
      assert.doesNotMatch(lib, /extern "C" fn \w+\([^)]*\b_\w+: i32/, `${template}: every input is taken`);
    }
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
