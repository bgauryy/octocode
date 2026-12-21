import { afterAll, beforeAll, describe, it, expect, vi } from 'vitest';
import * as esbuild from 'esbuild';
import { spawn } from 'node:child_process';
import {
  chmodSync,
  mkdirSync,
  mkdtempSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { allowLocalExecutables } from '../../../../test-utils/external-effects-guard.js';
import {
  resolveNativeBin,
  delegateToNative,
  execOrDelegateToNative,
  NativeLaunchError,
} from '../../src/cli/native-delegate.js';

const tempDirs: string[] = [];
const cleanups: Array<() => void> = [];

afterAll(() => {
  for (const cleanup of cleanups) cleanup();
  for (const dir of tempDirs) rmSync(dir, { recursive: true, force: true });
});

function makeFakeBin(body: string, shebang = '#!/usr/bin/env node'): string {
  const dir = mkdtempSync(join(tmpdir(), 'native-bin-'));
  tempDirs.push(dir);
  const bin = join(dir, 'octocode-mcp');
  writeFileSync(bin, `${shebang}\n${body}\n`);
  chmodSync(bin, 0o755);
  cleanups.push(allowLocalExecutables(bin));
  return bin;
}

describe('resolveNativeBin', () => {
  it('names the missing path when OCTOCODE_NATIVE_BIN points nowhere', async () => {
    const resolved = await resolveNativeBin({
      OCTOCODE_NATIVE_BIN: '/no/such/octocode-mcp',
    });
    expect(resolved).toEqual({
      error: expect.stringContaining('OCTOCODE_NATIVE_BIN'),
    });
    expect('error' in resolved && resolved.error).toContain(
      '/no/such/octocode-mcp'
    );
  });

  it('keeps the resolver error, with its install fix, instead of a generic line', async () => {
    const platform = Object.getOwnPropertyDescriptor(process, 'platform')!;
    Object.defineProperty(process, 'platform', { value: 'plan9' });
    try {
      const resolved = await resolveNativeBin({});
      expect(resolved).toEqual({
        error: expect.stringContaining("unsupported platform 'plan9-"),
      });
    } finally {
      Object.defineProperty(process, 'platform', platform);
    }
  });

  it('rejects OCTOCODE_NATIVE_BIN when it points at a directory', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'native-bin-dir-'));
    tempDirs.push(dir);
    const resolved = await resolveNativeBin({ OCTOCODE_NATIVE_BIN: dir });
    expect(resolved).toEqual({
      error: expect.stringContaining('does not point at a regular file'),
    });
  });

  it('returns the explicit path when it exists', async () => {
    const bin = makeFakeBin('process.exit(0)');
    await expect(
      resolveNativeBin({ OCTOCODE_NATIVE_BIN: bin })
    ).resolves.toEqual({ bin });
  });

  it('ignores OCTOCODE_NATIVE_BIN in production and says so on stderr', async () => {
    const bin = makeFakeBin('process.exit(0)');
    const fallback = await resolveNativeBin({});
    const stderr = vi
      .spyOn(process.stderr, 'write')
      .mockImplementation(() => true);
    try {
      await expect(
        resolveNativeBin({ OCTOCODE_NATIVE_BIN: bin, NODE_ENV: 'production' })
      ).resolves.toEqual(fallback);
      expect(stderr).toHaveBeenCalledWith(
        expect.stringContaining(
          `OCTOCODE_NATIVE_BIN is ignored with NODE_ENV=production; set NODE_ENV=development to run ${bin}`
        )
      );
    } finally {
      stderr.mockRestore();
    }
    await expect(
      resolveNativeBin({
        OCTOCODE_NATIVE_BIN: '/no/such/octocode-mcp',
        NODE_ENV: 'production',
      })
    ).resolves.toEqual(fallback);
  });
});

describe('delegateToNative', () => {
  it('passes through the child exit code (success)', async () => {
    await expect(
      delegateToNative(process.execPath, ['-e', 'process.exit(0)'])
    ).resolves.toBe(0);
  });

  it('passes through a non-zero exit code', async () => {
    await expect(
      delegateToNative(process.execPath, ['-e', 'process.exit(7)'])
    ).resolves.toBe(7);
  });

  it('fails with the bin and the cause when the binary cannot be spawned', async () => {
    const failure = await delegateToNative(
      '/no/such/octocode-binary',
      []
    ).catch((error: unknown) => error);
    // Not exit 1 ("empty result") and not silent: a typed launch error.
    expect(failure).toBeInstanceOf(NativeLaunchError);
    const { message } = failure as NativeLaunchError;
    expect(message).toContain('/no/such/octocode-binary');
    expect(message).toMatch(/ENOENT/);
  });

  it.skipIf(process.platform === 'win32')(
    'reports a binary that is not executable',
    async () => {
      const bin = makeFakeBin('process.exit(0)');
      chmodSync(bin, 0o644);
      await expect(delegateToNative(bin, [])).rejects.toThrow(/EACCES/);
    }
  );

  it('preserves argument boundaries, environment, and working directory', async () => {
    const args = ['value with spaces', '--literal=equals=value', 'Unicode: λ'];
    const script = `
      const expected = JSON.parse(process.env.OCTOCODE_TEST_EXPECTED);
      const valid = JSON.stringify(process.argv.slice(1)) === JSON.stringify(expected.args)
        && process.cwd() === expected.cwd;
      process.exit(valid ? 0 : 9);
    `;
    await expect(
      delegateToNative(process.execPath, ['-e', script, '--', ...args], {
        ...process.env,
        OCTOCODE_TEST_EXPECTED: JSON.stringify({ args, cwd: process.cwd() }),
      })
    ).resolves.toBe(0);
  });

  it('wraps synchronous execOrDelegateToNative startup failures in NativeLaunchError in-process', async () => {
    const missing = join(tmpdir(), 'missing-octocode-execve-bin');
    await expect(
      execOrDelegateToNative(missing, ['--version'], {
        ...process.env,
        OCTOCODE_UNSET: undefined,
      })
    ).rejects.toThrow(NativeLaunchError);
  });
});

describe('@octocodeai/octocode-mcp/native re-exports', () => {
  it('re-exports resolveNativeBin, resolveInstalledNativeBin, and delegateToNative', async () => {
    const nativeEntry = await import('../../src/native.js');
    expect(nativeEntry.resolveNativeBin).toBe(resolveNativeBin);
    expect(nativeEntry.delegateToNative).toBe(delegateToNative);
    const installed = nativeEntry.resolveInstalledNativeBin();
    expect(installed === undefined || typeof installed === 'string').toBe(true);
  });
});

describe.skipIf(process.platform === 'win32')(
  'execOrDelegateToNative (POSIX)',
  () => {
    let delegateBundleUrl = '';

    beforeAll(async () => {
      const dir = mkdtempSync(join(tmpdir(), 'native-delegate-bundle-'));
      tempDirs.push(dir);
      const outfile = join(dir, 'native-delegate.mjs');
      await esbuild.build({
        entryPoints: [
          resolve(import.meta.dirname, '../../src/cli/native-delegate.ts'),
        ],
        outfile,
        bundle: true,
        platform: 'node',
        format: 'esm',
        banner: {
          js: "import { createRequire as __octocodeRequire } from 'node:module';\nconst require = __octocodeRequire(import.meta.url);",
        },
      });
      delegateBundleUrl = pathToFileURL(outfile).href;
    });

    async function runRunner(body: string): Promise<{
      pid: number;
      status: number | null;
      stdout: string;
      stderr: string;
    }> {
      const dir = mkdtempSync(join(tmpdir(), 'native-execve-runner-'));
      tempDirs.push(dir);
      const runner = join(dir, 'runner.mjs');
      writeFileSync(
        runner,
        `import { execOrDelegateToNative, NativeLaunchError } from ${JSON.stringify(delegateBundleUrl)};\n${body}\n`
      );
      return new Promise((resolvePromise, rejectPromise) => {
        const child = spawn(process.execPath, [runner], {
          stdio: ['pipe', 'pipe', 'pipe'],
        });
        const pid = child.pid!;
        let stdout = '';
        let stderr = '';
        child.stdout.setEncoding('utf8');
        child.stderr.setEncoding('utf8');
        child.stdout.on('data', chunk => {
          stdout += chunk;
        });
        child.stderr.on('data', chunk => {
          stderr += chunk;
        });
        child.on('error', rejectPromise);
        child.on('close', status => {
          resolvePromise({ pid, status, stdout, stderr });
        });
      });
    }

    it('replaces the process image in-place and exits with the target exit code', async () => {
      const target = makeFakeBin(
        'process.stdout.write(String(process.pid)); process.exit(7);'
      );
      const result = await runRunner(
        `await execOrDelegateToNative(${JSON.stringify(target)}, []);`
      );
      expect(result.status, result.stderr).toBe(7);
      expect(result.stdout.trim()).toBe(String(result.pid));
      expect(result.stderr).toBe('');
    });

    it('clears O_NONBLOCK on piped stdio even after touching stdin.isTTY and stderr.write', async () => {
      const target = makeFakeBin(
        [
          'import fcntl, json, os, sys',
          'flags = [bool(fcntl.fcntl(fd, fcntl.F_GETFL) & os.O_NONBLOCK) for fd in (0, 1, 2)]',
          'sys.stdout.write(json.dumps(flags))',
          'sys.exit(0 if not any(flags) else 1)',
        ].join('\n'),
        '#!/usr/bin/env python3'
      );
      const result = await runRunner(
        [
          'void process.stdin.isTTY;',
          "process.stdout.write('');",
          "process.stderr.write('pre-exec\\n');",
          `await execOrDelegateToNative(${JSON.stringify(target)}, []);`,
        ].join('\n')
      );
      expect(result.status, result.stderr).toBe(0);
      expect(JSON.parse(result.stdout)).toEqual([false, false, false]);
      expect(result.stderr).toBe('pre-exec\n');
    });

    it('throws NativeLaunchError for a non-executable file without ExperimentalWarning on stderr', async () => {
      const target = makeFakeBin('process.exit(0);');
      chmodSync(target, 0o644);
      const result = await runRunner(
        [
          'try {',
          `  await execOrDelegateToNative(${JSON.stringify(target)}, []);`,
          '  process.exit(1);',
          '} catch (error) {',
          '  process.stdout.write(JSON.stringify({',
          '    isNativeLaunchError: error instanceof NativeLaunchError,',
          '    message: error instanceof Error ? error.message : String(error),',
          '  }));',
          '  process.exit(0);',
          '}',
        ].join('\n')
      );
      expect(result.status, result.stderr).toBe(0);
      expect(result.stderr).toBe('');
      const parsed = JSON.parse(result.stdout) as {
        isNativeLaunchError: boolean;
        message: string;
      };
      expect(parsed.isNativeLaunchError).toBe(true);
      expect(parsed.message).toMatch(/EACCES/);
    });

    it('restores non-blocking mode on piped stdio when process.execve throws so async stdin listeners do not stall the event loop', async () => {
      const target = makeFakeBin('process.exit(0);');
      chmodSync(target, 0o644);
      const dir = mkdtempSync(join(tmpdir(), 'native-execve-nonblock-'));
      tempDirs.push(dir);
      const runner = join(dir, 'runner.mjs');
      writeFileSync(
        runner,
        [
          `import { execOrDelegateToNative } from ${JSON.stringify(delegateBundleUrl)};`,
          'void process.stdin.isTTY;',
          "process.stdout.write('');",
          'try {',
          `  await execOrDelegateToNative(${JSON.stringify(target)}, []);`,
          '} catch {',
          '  const events = [];',
          "  process.stdin.setEncoding('utf8');",
          "  process.stdin.on('data', chunk => {",
          '    events.push(`data:${chunk.trim()}`);',
          '    process.stdout.write(JSON.stringify(events));',
          '    process.exit(0);',
          '  });',
          '  setTimeout(() => {',
          "    events.push('timer');",
          "    process.stderr.write('ready\\n');",
          '  }, 10);',
          '}',
        ].join('\n')
      );
      const output = await new Promise<{
        status: number | null;
        stdout: string;
      }>((resolvePromise, rejectPromise) => {
        const child = spawn(process.execPath, [runner], {
          stdio: ['pipe', 'pipe', 'pipe'],
        });
        let stdout = '';
        let sent = false;
        child.stdout.setEncoding('utf8');
        child.stderr.setEncoding('utf8');
        child.stdout.on('data', chunk => {
          stdout += chunk;
        });
        child.stderr.on('data', chunk => {
          if (!sent && chunk.includes('ready')) {
            sent = true;
            child.stdin.end('ping\n');
          }
        });
        child.on('error', rejectPromise);
        child.on('close', status => resolvePromise({ status, stdout }));
      });
      expect(output.status).toBe(0);
      expect(JSON.parse(output.stdout)).toEqual(['timer', 'data:ping']);
    });

    it('omits undefined env entries for execve and never leaks env secrets on error', async () => {
      const target = makeFakeBin(
        [
          'process.stdout.write(JSON.stringify({',
          '  hasUnset: Object.prototype.hasOwnProperty.call(process.env, "OCTOCODE_UNSET_VAR"),',
          '  secret: process.env.OCTOCODE_SECRET_TOKEN ?? null,',
          '}));',
          'process.exit(0);',
        ].join('\n')
      );
      const ok = await runRunner(
        `await execOrDelegateToNative(${JSON.stringify(target)}, [], { ...process.env, OCTOCODE_UNSET_VAR: undefined, OCTOCODE_SECRET_TOKEN: 'top-secret-token-value' });`
      );
      expect(ok.status, ok.stderr).toBe(0);
      expect(JSON.parse(ok.stdout)).toEqual({
        hasUnset: false,
        secret: 'top-secret-token-value',
      });

      const nonExec = makeFakeBin('process.exit(0);');
      chmodSync(nonExec, 0o644);
      const failed = await runRunner(
        [
          'try {',
          `  await execOrDelegateToNative(${JSON.stringify(nonExec)}, ['arg\\0bad'], { ...process.env, OCTOCODE_UNSET_VAR: undefined, OCTOCODE_SECRET_TOKEN: 'top-secret-token-value' });`,
          '  process.exit(1);',
          '} catch (error) {',
          '  process.stdout.write(error instanceof Error ? error.message : String(error));',
          '  process.exit(0);',
          '}',
        ].join('\n')
      );
      expect(failed.status, failed.stderr).toBe(0);
      expect(failed.stdout).not.toContain('top-secret-token-value');
      expect(failed.stderr).not.toContain('top-secret-token-value');
    });

    it('exports fetchNativeBinary as a named export from built dist/fetch-binary.js and loads it from symlinked out/octocode-mcp', async () => {
      const { buildLauncherBundles } = (await import('../../build.mjs')) as {
        buildLauncherBundles: (options?: {
          packageRoot?: string;
          logLevel?: string;
        }) => Promise<{
          outputs: Array<{ relPath: string; contents: Uint8Array }>;
        }>;
      };
      const { outputs } = await buildLauncherBundles({ logLevel: 'silent' });

      const root = mkdtempSync(join(tmpdir(), 'mcp-symlink-fallback-'));
      tempDirs.push(root);
      const pkgDir = join(root, 'node_modules', '@octocodeai', 'octocode-mcp');
      const binDir = join(root, 'node_modules', '.bin');
      mkdirSync(join(pkgDir, 'dist'), { recursive: true });
      mkdirSync(join(pkgDir, 'out'), { recursive: true });
      mkdirSync(binDir, { recursive: true });
      writeFileSync(
        join(pkgDir, 'package.json'),
        JSON.stringify({ name: '@octocodeai/octocode-mcp', type: 'module' })
      );
      for (const file of outputs) {
        writeFileSync(join(pkgDir, file.relPath), file.contents);
      }
      chmodSync(join(pkgDir, 'out/octocode-mcp'), 0o755);

      const chunkUrl = pathToFileURL(join(pkgDir, 'dist/fetch-binary.js')).href;
      const chunk = (await import(chunkUrl)) as {
        fetchNativeBinary?: unknown;
      };
      expect(typeof chunk.fetchNativeBinary).toBe('function');
      const symlinkBin = join(binDir, 'octocode-mcp');
      symlinkSync('../@octocodeai/octocode-mcp/out/octocode-mcp', symlinkBin);
      const hideHook = join(root, 'hide-platform-pkg.cjs');
      writeFileSync(
        hideHook,
        [
          "const Module = require('node:module');",
          'const orig = Module._resolveFilename;',
          'Module._resolveFilename = function (request, ...rest) {',
          "  if (typeof request === 'string' && request.startsWith('@octocodeai/octocode-native-')) {",
          '    const err = new Error(`Cannot find module ${request}`);',
          "    err.code = 'MODULE_NOT_FOUND';",
          '    throw err;',
          '  }',
          '  return orig.call(this, request, ...rest);',
          '};',
        ].join('\n')
      );

      const child = await new Promise<{
        status: number | null;
        stderr: string;
      }>((resolvePromise, rejectPromise) => {
        const proc = spawn(
          process.execPath,
          ['-r', hideHook, symlinkBin, '--version'],
          {
            cwd: root,
            env: {
              ...process.env,
              OCTOCODE_NATIVE_BIN: '',
              OCTOCODE_HOME: join(root, 'home'),
              npm_config_registry: 'http://127.0.0.1:1',
            },
            stdio: ['ignore', 'ignore', 'pipe'],
          }
        );
        let stderr = '';
        proc.stderr.setEncoding('utf8');
        proc.stderr.on('data', data => {
          stderr += data;
        });
        proc.on('error', rejectPromise);
        proc.on('close', status => resolvePromise({ status, stderr }));
      });
      expect(child.status).toBe(5);
      expect(child.stderr).not.toContain('is not a function');
      expect(child.stderr).toContain('Downloading it from the registry failed');
    });
  }
);
