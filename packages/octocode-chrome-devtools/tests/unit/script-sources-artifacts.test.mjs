import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdtempSync, readFileSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const recipe = resolve(
  import.meta.dirname,
  '../../dist/engine/cdp-checks/script-sources.mjs'
);

test('script capture preserves native WebAssembly bytes and JavaScript text with exact integrity', () => {
  const dir = mkdtempSync(join(tmpdir(), 'script-sources-artifacts-'));
  const wasm = Buffer.from([0, 97, 115, 109, 1, 0, 0, 0]);
  const javascript = 'export const text = "Unicode 𐐀";\n';
  try {
    const result = spawnSync(
      process.execPath,
      [
        '--input-type=module',
        '-e',
        `
      import { EventEmitter } from 'node:events';
      import { writeFileSync } from 'node:fs';
      import { join } from 'node:path';
      import { run } from ${JSON.stringify(recipe)};
      const cdp = new EventEmitter();
      cdp.outputDir = process.env.OUT;
      cdp.send = async (method, params) => {
        if (method === 'Debugger.enable') {
          cdp.emit('Debugger.scriptParsed', { scriptId: 'wasm', url: 'https://fixture.test/module.wasm', scriptLanguage: 'WebAssembly' });
          cdp.emit('Debugger.scriptParsed', { scriptId: 'javascript', url: 'https://fixture.test/app.js', scriptLanguage: 'JavaScript' });
        }
        if (method === 'Debugger.getScriptSource') return params.scriptId === 'wasm'
          ? { scriptSource: '', bytecode: process.env.WASM }
          : { scriptSource: process.env.JAVASCRIPT };
        return {};
      };
      cdp.saveArtifact = (name, value) => {
        const file = join(cdp.outputDir, name);
        writeFileSync(file, JSON.stringify(value));
        return { file };
      };
      await run(cdp);
    `,
      ],
      {
        encoding: 'utf8',
        env: {
          ...process.env,
          OUT: dir,
          WASM: wasm.toString('base64'),
          JAVASCRIPT: javascript,
          SCRIPTS_URL: '',
          SCRIPTS_RELOAD: '',
          SCRIPTS_MATCH: '',
          SCRIPTS_INLINE: '',
        },
        timeout: 10000,
      }
    );
    assert.equal(result.status, 0, result.stdout + result.stderr);
    const rows = JSON.parse(readFileSync(join(dir, 'scripts.json'), 'utf8'));
    assert.equal(rows.length, 2);
    for (const [scriptId, scriptLanguage, extension, bytes] of [
      ['wasm', 'WebAssembly', '.wasm', wasm],
      ['javascript', 'JavaScript', '.js', Buffer.from(javascript)],
    ]) {
      const row = rows.find(value => value.scriptId === scriptId);
      assert.equal(row.error, undefined);
      assert.equal(row.scriptLanguage, scriptLanguage);
      assert.ok(row.file.endsWith(extension), row.file);
      assert.deepEqual(readFileSync(join(dir, row.file)), bytes);
      assert.equal(row.bytes, bytes.length);
      assert.equal(
        row.sha256,
        createHash('sha256').update(bytes).digest('hex')
      );
      assert.equal(statSync(join(dir, row.file)).mode & 0o777, 0o600);
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
