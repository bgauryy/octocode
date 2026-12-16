import test from 'node:test';
import assert from 'node:assert/strict';
import { build } from 'esbuild';
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { connectStdio } from '../fixtures/mcp-client.mjs';

const root = resolve(import.meta.dirname, '../..');

for (const [args, preserves] of [
  [[], false],
  [['--browser-lifetime=server'], false],
  [['--browser-lifetime=host'], true],
]) {
  test(`MCP shutdown ${preserves ? 'preserves host-owned Chrome' : 'cleans server-owned Chrome'} (${args.join(' ') || 'default'})`, async () => {
    const work = mkdtempSync(join(tmpdir(), 'chrome-lifetime-'));
    let client;
    try {
      await build({
        stdin: {
          contents: `import {main} from ${JSON.stringify(join(root, 'src/adapter.ts'))}; await main(['--mcp', ...process.argv.slice(2)]);`,
          resolveDir: root,
          sourcefile: 'lifetime-entry.ts',
        },
        outfile: join(work, 'server.mjs'),
        bundle: true,
        platform: 'node',
        format: 'esm',
        target: 'node24',
        alias: {
          '@octocodeai/mcp-to-cli': resolve(root, '../mcp-to-cli/src/index.ts'),
        },
        banner: {
          js: "import {createRequire as bundleRequire} from 'node:module';const require=bundleRequire(import.meta.url);",
        },
      });
      mkdirSync(join(work, 'engine'));
      writeFileSync(
        join(work, 'engine/cli.mjs'),
        `
        import {writeFileSync,rmSync} from 'node:fs';
        if(process.argv[2]==='open') {
          writeFileSync('browser-alive','yes');
          console.log(JSON.stringify({isolated:true,reused:false,port:19222}));
        } else if(process.argv[2]==='cleanup') {
          rmSync('browser-alive',{force:true});
          console.log(JSON.stringify({ok:true}));
        }
      `
      );
      writeFileSync(
        join(work, 'engine/open-browser.mjs'),
        `import {rmSync} from 'node:fs';rmSync('browser-alive',{force:true});`
      );
      client = await connectStdio({
        command: process.execPath,
        args: [join(work, 'server.mjs'), ...args],
        cwd: work,
      });
      const opened = await client.callTool({
        name: 'open',
        arguments: { port: 19222, url: 'about:blank' },
      });
      assert.notEqual(opened.isError, true);
      assert.equal(existsSync(join(work, 'browser-alive')), true);
      await client.close();
      client = undefined;
      assert.equal(existsSync(join(work, 'browser-alive')), preserves);
      if (preserves) {
        // A new host client can explicitly end the retained browser through the normal tool.
        client = await connectStdio({
          command: process.execPath,
          args: [join(work, 'server.mjs'), ...args],
          cwd: work,
        });
        const cleaned = await client.callTool({
          name: 'cleanup',
          arguments: { port: 19222 },
        });
        assert.notEqual(cleaned.isError, true);
        assert.equal(existsSync(join(work, 'browser-alive')), false);
      }
    } finally {
      await client?.close();
      rmSync(work, { recursive: true, force: true });
    }
  });
}
